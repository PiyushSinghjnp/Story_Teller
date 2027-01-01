//! Continuous mode keeps rendering and listening on different clocks.
//! Only device reports can advance the saved listening position.
use super::*;

impl Story {
    // A ready manuscript may have holes after a crash or a voice change.
    // Check the complete ordered set, including byte counts, before playback.
    async fn missing_audio(&self, db: &SqlitePool) -> anyhow::Result<Option<i64>> {
        let minutes: i64 = sqlx::query_scalar("SELECT minutes FROM jobs WHERE id=?")
            .bind(&self.id)
            .fetch_one(db)
            .await?;
        let ready: Vec<i64> = sqlx::query_scalar(
            "SELECT n FROM parts WHERE job=? AND voice=? AND verified=1 AND samples>0
             AND length(pcm)=2*samples AND n>=0 AND n<? ORDER BY n",
        )
        .bind(&self.id)
        .bind(&self.model)
        .bind(minutes)
        .fetch_all(db)
        .await?;
        let next = ready
            .iter()
            .enumerate()
            .take_while(|(i, n)| **n == *i as i64)
            .count() as i64;
        Ok((next < minutes).then_some(next))
    }

    pub(super) async fn advance_render(
        &mut self,
        db: &SqlitePool,
        out: &Out,
    ) -> anyhow::Result<()> {
        if let Some(next) = self.missing_audio(db).await? {
            self.n = next;
            return Ok(());
        }
        self.render_complete(db, out).await
    }

    pub(super) async fn resume_continuous(
        &mut self,
        db: &SqlitePool,
        out: &Out,
        section: i64,
        offset: i64,
        seek: bool,
    ) -> anyhow::Result<()> {
        if let Some(next) = self.missing_audio(db).await? {
            if !seek
                && offset > 0
                && !sqlx::query_scalar::<_, bool>(
                    "SELECT EXISTS(SELECT 1 FROM parts WHERE job=? AND n=? AND voice=?
                AND verified=1 AND samples>0 AND length(pcm)=2*samples)",
                )
                .bind(&self.id)
                .bind(section)
                .bind(&self.model)
                .fetch_one(db)
                .await?
            {
                self.interrupted = true;
                self.parked = self.waiting.take();
                send(
                    out,
                    json!({"state":"Paused","boundary":true,"notice":"The saved position belongs to another recording. Select the original voice or request a chapter."}),
                )?;
                return Ok(());
            }
            self.n = next;
            self.render_start = Some((section, offset));
            self.direct_reading = self.waiting.is_none();
            send(
                out,
                json!({"flush":true,"gen":self.generation,"working":false,"preparing":true,"continuous":true,"job":self.id,"notice":"Preparing the remaining audio before playback…"}),
            )?;
        } else {
            self.replay(db, out, section, offset, false).await?;
        }
        Ok(())
    }
}

impl Story {
    pub(super) fn continuous_playback(&self) -> bool {
        self.replay.as_ref().is_some_and(|r| r.through.is_some())
    }

    // A held recording can be resumed using just the local socket.
    pub(super) fn cache_active(&self) -> bool {
        self.cache_paused || self.continuous_playback()
    }

    pub(super) fn playback_ack(&mut self, v: &Value, out: &Out) -> anyhow::Result<()> {
        if let Some(seq) = v["drained"].as_u64()
            && v["job"] == self.id
            && let Some(r) = self.replay.as_ref()
            && r.end_seq == Some(seq)
            && let Some(end) = r.through
        {
            self.n = end;
            self.replay = None;
            send(
                out,
                json!({"turnEnd":true,"preparing":false,"storyEnded":true,"notice":""}),
            )?;
        }
        Ok(())
    }
}

/// Only complete, unambiguous commands bypass model tool selection.
/// In particular "don't stop" and "रुको मत" leave playback running.
pub(super) fn pause_request(text: &str) -> bool {
    let normalized = text.to_lowercase().replace(['.', ',', '!', '।', '…'], " ");
    let words = normalized.split_whitespace().collect::<Vec<_>>().join(" ");
    let phrase = words
        .trim_start_matches("katha ")
        .trim_start_matches("कथा ")
        .trim_start_matches("please ")
        .trim_start_matches("ज़रा ")
        .trim_start_matches("थोड़ा ")
        .trim_end_matches(" please")
        .trim_end_matches(" now");
    matches!(
        phrase,
        "pause"
            | "stop"
            | "hold on"
            | "pause the story"
            | "pause story"
            | "pause the narration"
            | "stop the story"
            | "stop storytelling"
            | "pause narration"
            | "stop narration"
            | "ruko"
            | "ruk jao"
            | "pause karo"
            | "रुको"
            | "रुक जाओ"
            | "एक मिनट रुको"
            | "एक सेकंड रुको"
            | "रुकिए"
            | "रुकिये"
            | "बस करो"
            | "रोक दो"
            | "रोकिए"
            | "कहानी रोक दो"
            | "कहानी रोकिए"
            | "कहानी रोको"
            | "कहानी बंद करो"
            | "पॉज़ करो"
            | "पॉज करो"
    )
}

impl Story {
    pub(super) async fn pause_continuous(
        &mut self,
        db: &SqlitePool,
        out: &Out,
        priority: &mpsc::Sender<Message>,
    ) -> anyhow::Result<()> {
        let hold = self.cache_active();
        self.take_floor(priority)?;
        // A still-running recording belongs to the interrupted script.
        // Never let the remaining packets escape as a conversational reply.
        self.discard |= !self.script.is_empty();
        self.invalidate();
        self.cache_paused = hold;
        sqlx::query("UPDATE jobs SET paused=1 WHERE id=?")
            .bind(&self.id)
            .execute(db)
            .await?;
        send(
            out,
            json!({"state":"Paused","notice":"","flush":true,"gen":self.generation,"working":false,"preparing":false}),
        )
    }
}

impl Story {
    // Playback can run without an upstream socket. Keep serving device
    // controls and cursor reports during DNS, connect and retry backoff.
    pub(super) async fn keep_playing(
        &mut self,
        db: &SqlitePool,
        token: &str,
        out: &Out,
        ctrl: &mut mpsc::Receiver<Value>,
        incoming: &mut mpsc::Receiver<Value>,
    ) -> anyhow::Result<()> {
        let mut tick = tokio::time::interval(Duration::from_millis(75));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut check = tokio::time::interval(Duration::from_secs(1));
        while self.cache_active() {
            let frame = tokio::select! {
                biased;
                v=ctrl.recv()=>v,
                _=check.tick()=>{
                    anyhow::ensure!(valid(db,token).await,"Session ended");
                    let playable=sqlx::query_scalar::<_,bool>(
                        "SELECT EXISTS(SELECT 1 FROM jobs WHERE id=? AND status='ready' AND (paused=0 OR ?))"
                    ).bind(&self.id).bind(self.cache_paused).fetch_one(db).await?;
                    if !playable {
                        self.interrupted=true;
                        self.invalidate();
                        send(out,json!({"flush":true,"gen":self.generation,"state":"Paused"}))?;
                    }
                    continue
                }
                _=tick.tick()=>{self.pump(db,out).await?;continue}
                v=incoming.recv()=>v,
            };
            let Some(v) = frame else {
                anyhow::bail!("Session ended")
            };
            if let Some(m) = v["mute"].as_bool() {
                self.muted = m;
            }
            let cursor = if v["cursor"].is_object() {
                &v["cursor"]
            } else {
                &v
            };
            if cursor["job"] == self.id
                && self.accept_cursor(cursor)
                && let (Some(n), Some(pos)) =
                    (cursor["section"].as_i64(), cursor["played"].as_i64())
            {
                self.record_played(db, n, pos, cursor).await?;
            }
            if self.cache_paused {
                if v["resume"] == self.id || v["text"].as_str().is_some_and(resume_request) {
                    self.resume_saved_continuous(db, out).await?;
                }
                continue;
            }
            if v["cut"] == true
                || v["pause"] == true
                || v["text"].as_str().is_some_and(pause_request)
            {
                self.interrupted = true;
                self.invalidate();
                self.cache_paused = true;
                sqlx::query("UPDATE jobs SET paused=1 WHERE id=?")
                    .bind(&self.id)
                    .execute(db)
                    .await?;
                send(
                    out,
                    json!({"flush":true,"gen":self.generation,"state":"Paused","notice":"Voice controls offline. Use Resume to continue."}),
                )?;
                continue;
            }
            self.playback_ack(&v, out)?;
        }
        Ok(())
    }
}

impl Story {
    // On a browser socket reconnect the device can already hold the next
    // several seconds. Continue precisely after that queue. Its far end is
    // not evidence that the listener heard any of those samples.
    pub(super) async fn reattach(
        &mut self,
        db: &SqlitePool,
        out: &Out,
        q: &Value,
        cursor: &Value,
    ) -> anyhow::Result<bool> {
        let (Some(job), Some(section), Some(offset), Some(gen_id), Some(seq)) = (
            q["job"].as_str(),
            q["section"].as_i64(),
            q["offset"].as_u64(),
            q["gen"].as_u64(),
            q["seq"].as_u64(),
        ) else {
            return Ok(false);
        };
        if !self.id.is_empty()
            || job.is_empty()
            || q["voice"] != self.model
            || seq > u32::MAX as u64
            || gen_id > u32::MAX as u64
        {
            return Ok(false);
        }
        let row = sqlx::query_as::<_, (i64, f64, i64)>(
            "SELECT minutes,ratio,samples FROM jobs JOIN parts ON job=id
            WHERE id=? AND status='ready' AND paused=0 AND continuous=1 AND n=? AND voice=?
            AND verified=1 AND samples>0 AND length(pcm)=2*samples",
        )
        .bind(job)
        .bind(section)
        .bind(&self.model)
        .fetch_optional(db)
        .await?;
        let Some((minutes, ratio, samples)) = row else {
            return Ok(false);
        };
        if !(0..minutes).contains(&section)
            || q["ratio"].as_f64().is_none_or(|v| (v - ratio).abs() > 1e-9)
            || offset > timing::fitted_samples(samples as usize, ratio) as u64
        {
            return Ok(false);
        }
        self.id = job.to_owned();
        if self.missing_audio(db).await?.is_some() {
            self.id.clear();
            return Ok(false);
        }
        self.continuous = true;
        self.generation = gen_id;
        self.seq = seq;
        self.n = section;
        self.interrupted = false;
        if cursor["job"] == job
            && self.accept_cursor(cursor)
            && let (Some(n), Some(pos)) = (cursor["section"].as_i64(), cursor["played"].as_i64())
            && (n < section || n == section && pos <= offset as i64)
        {
            self.record_played(db, n, pos, cursor).await?
        }
        let lead = q["queued"].as_u64().unwrap_or(0).min(480000);
        self.replay = Some(Replay {
            section,
            offset: offset as usize,
            ratio,
            through: Some(minutes),
            due: Some(Instant::now() - Duration::from_secs_f64((480000 - lead) as f64 / 24000.)),
            ..Default::default()
        });
        send(
            out,
            json!({"job":job,"attached":true,"voiceOffline":false,"state":"Narrating","notice":""}),
        )?;
        Ok(true)
    }
}

pub(super) fn keep_request(text: &str) -> bool {
    let normalized = text.to_lowercase().replace(['.', ',', '!', '।', '…'], " ");
    let words = normalized.split_whitespace().collect::<Vec<_>>().join(" ");
    let words = words.replace('’', "'");
    let phrase = words
        .trim_start_matches("please ")
        .trim_start_matches("कथा ");
    resume_request(&words)
        || [
            "don't stop",
            "dont stop",
            "don't pause",
            "do not stop",
            "do not pause",
            "रुको मत",
            "मत रुको",
            "रुकना मत",
            "कहानी मत रोकना",
            "कहानी मत रोको",
            "रुकिए मत",
        ]
        .iter()
        .any(|p| {
            phrase == *p
                || phrase
                    .strip_prefix(p)
                    .is_some_and(|rest| rest.starts_with(' '))
        })
        || matches!(
            words.as_str(),
            "हम्म"
                | "हाँ"
                | "हां"
                | "अच्छा"
                | "हाँ अच्छा"
                | "ठीक है"
                | "वाह"
                | "सुनते रहो"
                | "हां आगे सुनाओ"
                | "hmm"
                | "haan"
                | "okay"
                | "ok"
                | "go on"
                | "keep going"
                | "yes"
                | "nice"
                | "keep reading"
        )
}

impl Story {
    // A history replay or a fresh provider connection can have no open
    // tool. Explicit control commands must still work in that state.
    pub(super) async fn resume_saved_continuous(
        &mut self,
        db: &SqlitePool,
        out: &Out,
    ) -> anyhow::Result<()> {
        let Some((n,offset))=sqlx::query_as::<_,(i64,i64)>(
            "UPDATE jobs SET paused=0 WHERE id=? AND continuous=1 AND status!='cancelled' RETURNING section,offset"
        ).bind(&self.id).fetch_optional(db).await? else{return Ok(())};
        self.attachment = None;
        self.invalidate();
        self.interrupted = false;
        self.reconnect_tried = false;
        self.cursor_floor = self.generation;
        self.waiting = self.parked.take();
        self.reposition = false;
        self.n = n;
        self.resume_continuous(db, out, n, offset, false).await
    }
}
