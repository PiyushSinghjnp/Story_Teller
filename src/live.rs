use crate::lookup::Lookup;
use crate::protocol::*;
use crate::*;
use axum::extract::ws::{Message as B, WebSocket};
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use futures_util::{SinkExt, StreamExt};
use tokio::{
    sync::mpsc,
    time::{Instant, timeout},
};
use tokio_tungstenite::tungstenite::Message;
#[path = "checkpoint.rs"]
mod checkpoint;
#[path = "continuous.rs"]
mod continuous;
#[path = "delivery.rs"]
mod delivery;
type Out = mpsc::Sender<B>;
fn send(tx: &Out, v: Value) -> anyhow::Result<()> {
    tx.try_send(B::Text(v.to_string().into()))
        .map_err(|_| anyhow::anyhow!("Client too slow"))
}
pub async fn run(a: App, t: String, socket: WebSocket) {
    let (mut sink, mut stream) = socket.split();
    let (out, mut rx) = mpsc::channel::<B>(128);
    let (hi, mut ctrl) = mpsc::channel(16);
    let (mic, mut audio) = mpsc::channel(20);
    let (input, mut incoming) = mpsc::channel(32);
    let sender = tokio::spawn(async move {
        while let Some(m) = rx.recv().await {
            if !matches!(
                timeout(Duration::from_secs(4), sink.send(m)).await,
                Ok(Ok(()))
            ) {
                break;
            }
        }
    });
    let listener = tokio::spawn(async move {
        let mut next_drop_notice = Instant::now();
        while let Some(Ok(m)) = stream.next().await {
            match m {
                B::Binary(b) if b.len() <= 3200 => {
                    // A brief stall can deliver many frames together. Do not
                    // turn one overflow into a queue of blocking SQLite writes.
                    if mic.try_send(b).is_err() && Instant::now() >= next_drop_notice {
                        next_drop_notice = Instant::now() + Duration::from_secs(1);
                        let _ = input.try_send(json!({"event":"drop"}));
                    }
                }
                B::Text(s) => {
                    if let Ok(v) = serde_json::from_str::<Value>(&s) {
                        let q = if v["mute"].is_boolean() || v["cut"] == true || v["pause"] == true
                        {
                            &hi
                        } else {
                            &input
                        };
                        if q.send(v).await.is_err() {
                            break;
                        }
                    }
                }
                B::Close(_) => break,
                _ => {}
            }
        }
    });
    let id = uid();
    let model: String = sqlx::query_scalar("SELECT voice FROM prefs")
        .fetch_one(&a.db)
        .await
        .unwrap_or_default();
    let mut handle = String::new();
    let mut story = Story {
        model: model.clone(),
        ..Default::default()
    };
    let mut attempt = 0;
    let _permit = a.call.try_acquire();
    let err = if _permit.is_err() {
        Some("Call already active".to_string())
    } else if !voice(&model) {
        Some("Choose a supported voice model".into())
    } else if let Ok(k) = secret("google", None).await
        && !k.is_empty()
    {
        loop {
            let previous = (story.id.clone(), story.n);
            let result = connect(
                &a,
                &t,
                &out,
                &mut ctrl,
                &mut audio,
                &mut incoming,
                &id,
                &model,
                &k,
                &mut handle,
                &mut story,
            )
            .await;
            match result {
                Ok(()) => break None,
                Err(e) => {
                    // Bound consecutive failures without using up the
                    // reconnect budget of an entire multi-hour story.
                    if story.id == previous.0 && story.n > previous.1 {
                        attempt = 0;
                    }
                    let reason = e.to_string();
                    let recoverable = matches!(
                        reason.as_str(),
                        "Disconnected" | "GoAway" | "Network" | "Setup timeout"
                    );
                    if !recoverable || attempt >= 3 || ctrl.is_closed() {
                        if !ctrl.is_closed() && story.cache_active() && reason != "Client too slow"
                        {
                            let _ = send(
                                &out,
                                json!({"voiceOffline":true,"notice":"Voice controls offline. Use the playback buttons."}),
                            );
                            if story
                                .keep_playing(&a.db, &t, &out, &mut ctrl, &mut incoming)
                                .await
                                .is_ok()
                            {
                                // A recording can finish successfully long after the
                                // last provider connection. Close only on device drain.
                                let _ = send(
                                    &out,
                                    json!({"callEnded":true,"notice":"Voice controls offline. The call has ended."}),
                                );
                                break None;
                            }
                        }
                        break Some(reason);
                    }
                    attempt += 1;
                    event(&a.db, "live", "reconnect", &model, &id).await;
                    if story.cache_active() {
                        let _ = send(
                            &out,
                            json!({"voiceOffline":true,"notice":"Reconnecting voice controls. Playback buttons are available."}),
                        );
                    } else {
                        let _ = send(
                            &out,
                            json!({"state":"Reconnecting","flush":true,"working":false}),
                        );
                    }
                    let _ = story.checkpoint(&a.db).await;
                    if story.reconnect_tried && story.active_reading() && !story.interrupted {
                        handle.clear();
                        event(
                            &a.db,
                            "story",
                            "fresh reading connection",
                            &model,
                            &story.id,
                        )
                        .await;
                    }
                    story.prepare_reconnect(!handle.is_empty());
                    let delay = tokio::time::sleep(Duration::from_millis(
                        (300 << attempt) + u64::from(uuid::Uuid::new_v4().as_bytes()[0]),
                    ));
                    if story.cache_active() {
                        tokio::select! {
                            _=delay=>{},
                            r=story.keep_playing(&a.db,&t,&out,&mut ctrl,&mut incoming)=>if r.is_err(){break None},
                        }
                    } else {
                        delay.await;
                    }
                    while audio.try_recv().is_ok() {}
                }
            }
        }
    } else {
        Some("Save Gemini key in Settings".into())
    };
    if let Some(e) = err {
        let msg = if [
            "Session",
            "Setup timeout",
            "Disconnected",
            "GoAway",
            "Network",
            "Client too slow",
            "Save Gemini",
            "Choose a supported",
            "Call already",
            "Invalid credential",
            "Access denied",
            "Model unavailable",
            "Rate limit",
            "Quota exhausted",
            "Provider error",
            "Live closed WS",
            "Request rejected",
            "Provider unavailable",
        ]
        .iter()
        .any(|p| e.starts_with(p))
        {
            &e
        } else {
            "Session error"
        };
        let _ = send(&out, json!({"error":msg}));
        event(&a.db, "live", msg, &model, &id).await;
    }
    let _ = story.checkpoint(&a.db).await;
    listener.abort();
    drop(out);
    let _ = sender.await;
    event(&a.db, "live", "ended", &model, &id).await;
}
#[derive(Default)]
struct Story {
    model: String,
    attachment: Option<workflow::Attachment>,
    marks: Vec<(usize, usize)>,
    precise: bool,
    continuous: bool,
    cache_paused: bool,
    retry: u8,
    section_retried: bool,
    seek_samples: usize,
    render_start: Option<(i64, i64)>,
    replay: Option<Replay>,
    id: String,
    n: i64,
    waiting: Option<Value>,
    // A new Live connection cannot respond to the previous session's tool.
    // In this mode the app sends only actual approved passages as text.
    direct_reading: bool,
    parked: Option<Value>,
    sent_at: Option<Instant>,
    last_audio: Option<Instant>,
    last_mic_frame: Option<Instant>,
    last_voice: Option<Instant>,
    waiting_since: Option<Instant>,
    cursor_floor: u64,
    last_ack: u64,
    stage: String,
    // A near-complete unverified turn may still be playing on the listener's
    // device. Retain only this call's most recent such section for continuity.
    recent: Option<(String, i64, Vec<u8>)>,
    delivery_retry: bool,
    reading: Option<delivery::Reading>,
    silence_count: u8,
    reconnect_tried: bool,
    can_resume: bool,
    refresh_tool: bool,
    refresh_deadline: Option<Instant>,
    reposition: bool,
    script: String,
    pcm: Vec<u8>,
    words: String,
    suffix: Option<String>,
    generation: u64,
    discard: bool,
    interrupted: bool,
    playing_story: bool,
    muted: bool,
    recover: bool,
    seen: std::collections::HashSet<String>,
    seq: u64,
    wait_notified: bool,
}
fn seek_position(lengths: &[i64], section: i64, offset: i64, delta: i64) -> (i64, i64) {
    let mut at = lengths.iter().take(section.max(0) as usize).sum::<i64>()
        + offset
        + delta.clamp(-7200, 7200) * 24000;
    at = at.max(0);
    for (i, &length) in lengths.iter().enumerate() {
        if at < length || i + 1 == lengths.len() {
            return (i as i64, at.min(length.saturating_sub(1)));
        }
        at -= length;
    }
    (0, 0)
}
#[test]
fn measured_relative_seek() {
    let lengths = [24000 * 65, 24000 * 45, 24000 * 75];
    assert_eq!(seek_position(&lengths, 1, 24000 * 5, -10), (0, 24000 * 60));
    assert_eq!(seek_position(&lengths, 0, 24000 * 55, 15), (1, 24000 * 5));
    assert_eq!(seek_position(&lengths, 1, 0, -120), (0, 0));
}

impl Story {
    fn render_first(&self) -> bool {
        self.precise || self.continuous
    }
    fn active_reading(&self) -> bool {
        self.direct_reading || self.waiting.is_some()
    }
    fn prepare_reconnect(&mut self, resumable: bool) {
        if self.cache_active() {
            if !resumable {
                self.waiting = None;
                self.parked = None;
            }
            return;
        }
        // A saved render must survive a non-resumable provider reconnect.
        let direct = self.direct_reading
            || (!resumable && (self.reconnect_tried || self.continuous) && self.waiting.is_some());
        let render_start = self.render_start;
        // Only the same resumable provider session owns the open tool call.
        let pending = self.waiting.take();
        self.recover = (direct || pending.is_some() || self.replay.is_some()) && !self.interrupted;
        self.invalidate();
        self.render_start = render_start;
        self.direct_reading = direct && self.recover;
        if resumable {
            self.waiting = pending;
        } else {
            self.parked = None;
        }
    }
    async fn recovered(&mut self, d: &SqlitePool, out: &Out) -> anyhow::Result<()> {
        if !std::mem::take(&mut self.recover) || self.id.is_empty() {
            return Ok(());
        }
        let Some((n, off)) = sqlx::query_as::<_, (i64, i64)>(
            "SELECT section,offset FROM jobs WHERE id=? AND paused=0 AND status!='cancelled'",
        )
        .bind(&self.id)
        .fetch_optional(d)
        .await?
        else {
            self.direct_reading = false;
            self.waiting = None;
            return Ok(());
        };
        if self.render_first() && self.active_reading() {
            return Ok(());
        }
        if self.active_reading() && self.reconnect_tried {
            self.refresh_tool = true;
            if self.n==n+1 && off>0 && sqlx::query_scalar::<_,bool>(
                "SELECT EXISTS(SELECT 1 FROM parts WHERE job=? AND n=? AND verified=1 AND voice=? AND samples>0 AND samples=? AND length(pcm)=2*samples)"
            ).bind(&self.id).bind(n).bind(&self.model).bind(off).fetch_one(d).await? {
                return Ok(())
            }
        }
        self.n = n;
        if self.active_reading() && self.restore_prefix(d, out, off).await? {
            return Ok(());
        }
        if self.replay(d, out, n, off, false).await? {
            if self.replay.is_none() {
                self.interrupted = true;
                self.parked = self.waiting.take();
            }
            return Ok(());
        }
        if !self.active_reading() || off > 0 {
            self.interrupted = true;
            self.parked = self.waiting.take();
            send(
                out,
                json!({"state":"Paused","notice":"Connection restored. The exact audio position is unavailable. Ask to resume from the nearest saved boundary."}),
            )?;
        }
        Ok(())
    }
    // Retry a silent or divergent opening only before releasing any of it.
    async fn check_delivery(
        &mut self,
        d: &SqlitePool,
        out: &Out,
        priority: &mpsc::Sender<Message>,
    ) -> anyhow::Result<()> {
        // Prepared audio cannot escape. Retrying mid-turn interrupts Live
        // and lets late packets consume the following attempt.
        if self.active_reading()
            && !self.interrupted
            && !self.render_first()
            && self.wrong_opening()
        {
            self.discard = true;
            return self.reject_reading(d, out).await;
        }
        if self
            .last_audio
            .is_some_and(|at| at.elapsed() >= Duration::from_secs(10))
            && !self.script.is_empty()
            && !self.interrupted
        {
            event(d, "story", "stalled stream", &self.model, &self.id).await;
            // Reconnect through the resumable session so late packets from
            // the stalled turn cannot be mixed with the continuation.
            anyhow::bail!("Disconnected")
        }
        if self.interrupted
            || !self.active_reading()
            || !self.sent_at.is_some_and(|at| {
                at.elapsed() >= Duration::from_millis(if self.delivery_retry { 4000 } else { 2000 })
            })
        {
            return Ok(());
        }
        self.sent_at = None;
        self.rollback_pending();
        self.silence_count += 1;
        if self.silence_count >= 3 {
            if self.can_resume && !self.reconnect_tried {
                self.reconnect_tried = true;
                event(d, "story", "recover silent stream", &self.model, &self.id).await;
                anyhow::bail!("Disconnected")
            }
            self.checkpoint(d).await?;
            self.take_floor(priority)?;
            self.invalidate();
            send(
                out,
                json!({"state":"Paused","notice":"No audio after retry. Ask to resume when ready."}),
            )?;
        } else {
            self.delivery_retry = true;
            self.script.clear();
            event(d, "story", "retry silent delivery", &self.model, &self.id).await;
        }
        Ok(())
    }

    fn observe_mic(&mut self, pcm: &[u8]) {
        if pcm.len() < 2 {
            return;
        }
        let now = Instant::now();
        self.last_mic_frame = Some(now);
        // Only infer silence for a near-zero input. Keep no microphone data.
        if pcm
            .as_chunks::<2>()
            .0
            .iter()
            .any(|p| i16::from_le_bytes([p[0], p[1]]).unsigned_abs() > 32)
        {
            self.last_voice = Some(now);
        }
    }
    fn recovery_boundary(&self, sc: &Value) -> bool {
        self.active_reading()
            && !self.interrupted
            && !sc["inputTranscription"]["text"]
                .as_str()
                .is_some_and(|t| !t.trim().is_empty())
            && self
                .last_voice
                .is_none_or(|t| t.elapsed() > Duration::from_secs(2))
            && (self.muted
                || self
                    .last_mic_frame
                    .is_some_and(|t| t.elapsed() < Duration::from_millis(800))
                || self.refresh_tool
                || self.refresh_deadline.is_some()
                || ((self.retry > 0 || self.delivery_retry) && self.sent_at.is_some()))
    }

    fn awaiting_opening(&self) -> bool {
        self.n == 0
            && self.script.is_empty()
            && self.active_reading()
            && self.replay.is_none()
            && !self.interrupted
            && self.retry == 0
            && self.suffix.is_none()
    }

    // Suspend a nonblocking section wait without requesting a spoken reaction.
    fn take_floor(&mut self, priority: &mpsc::Sender<Message>) -> anyhow::Result<()> {
        self.interrupted = true;
        self.direct_reading = false;
        if let Some(f) = self.waiting.take() {
            let mut ack = response(&f, json!({"paused":true}));
            ack["toolResponse"]["functionResponses"][0]["scheduling"] = json!("SILENT");
            // Keep a real streaming tool available during side conversations.
            ack["toolResponse"]["functionResponses"][0]["willContinue"] = json!(true);
            priority.try_send(wire(ack))?;
            self.parked = Some(f);
        }
        Ok(())
    }
    fn invalidate(&mut self) {
        self.sent_at = None;
        self.last_audio = None;
        self.reading = None;
        self.refresh_tool = false;
        self.refresh_deadline = None;
        self.silence_count = 0;
        self.waiting_since = None;
        self.stage.clear();
        self.delivery_retry = false;
        self.replay = None;
        self.cache_paused = false;
        self.playing_story = false;
        self.retry = 0;
        self.section_retried = false;
        self.seek_samples = 0;
        self.render_start = None;
        self.generation += 1;
        self.script.clear();
        self.pcm.clear();
        self.words.clear();
        self.marks.clear();
        self.suffix = None;
        self.direct_reading = false;
        self.waiting = None;
        self.wait_notified = false
    }
    async fn finish(&mut self, d: &SqlitePool, out: &Out) -> anyhow::Result<()> {
        // A prior acknowledgement can finish after the next script was sent.
        // It doesn't complete that script. Leave its delivery timer running.
        if self.sent_at.is_some() && !self.script.is_empty() {
            return Ok(());
        }
        self.sent_at = None;
        self.last_audio = None;
        self.delivery_retry = false;
        self.silence_count = 0;
        let managed = self.reading.is_some();
        if self.advance_reading(d, out).await? {
            return Ok(());
        }
        if !managed
            && self.active_reading()
            && !self.script.is_empty()
            && !self.discard
            && !self.interrupted
        {
            let count = self.script.split_whitespace().count();
            // Even at 480 wpm this cannot be a full reading. A model can close a
            // turn after a short acknowledgement or return no audio at all.
            if self.pcm.is_empty()
                || (count >= 12
                    && self.pcm.len() / 2 < count * 3000
                    && !timing::matches(&self.script, &self.words)
                    && timing::remaining(&self.script, &self.words).is_none())
            {
                self.script.clear();
                self.words.clear();
                self.pcm.clear();
                self.suffix = None;
                if self.retry == 0 {
                    self.retry = 1;
                    event(d, "audio", "retry short reading", &self.model, &self.id).await;
                    send(
                        out,
                        json!({"notice":"Incomplete reading. Retrying the same passage."}),
                    )?;
                } else {
                    sqlx::query("UPDATE jobs SET paused=1 WHERE id=? AND status!='cancelled'")
                        .bind(&self.id)
                        .execute(d)
                        .await?;
                    self.retry = 0;
                    send(
                        out,
                        json!({"state":"Paused","notice":"Reading incomplete after retry. Resume to try this passage again."}),
                    )?;
                }
                return Ok(());
            }
        }
        if !self.script.is_empty() && !self.pcm.is_empty() {
            let pcm = std::mem::take(&mut self.pcm);
            let script = std::mem::take(&mut self.script);
            let words = std::mem::take(&mut self.words);
            let (ok, tail, words) = tokio::task::spawn_blocking(move || {
                let ok = timing::matches(&script, &words);
                let tail = if !ok {
                    timing::remaining(&script, &words)
                } else {
                    None
                };
                (ok, tail, words)
            })
            .await?;
            if !self.render_first()
                && self.retry == 0
                && self.active_reading()
                && let Some(rest) = tail
            {
                self.retry = 1;
                self.pcm = pcm;
                self.words = words + " ";
                self.suffix = Some(rest);
                event(d, "audio", "repair missing tail", &self.model, &self.id).await;
                return Ok(());
            }

            if !ok && !self.render_first() {
                event(d, "audio", "transcript mismatch", &self.model, &self.id).await;
                send(
                    out,
                    json!({"notice":"Reading could not be verified against the script."}),
                )?;
            }
            self.suffix = None;
            let len = pcm.len() / 2;
            if self.render_first() && !ok && !self.section_retried {
                self.section_retried = true;
                self.retry = 0;
                send(
                    out,
                    json!({"notice":"Transcript mismatch. Retrying this section once."}),
                )?;
                return Ok(());
            }
            if self.continuous && !ok {
                // Never publish an unverified recording as continuous playback.
                return self.pause_recovery(d, out).await;
            }
            self.retry = 0;
            self.section_retried = false;
            self.seek_samples = 0;
            let saved = if ok || self.precise {
                Some(pcm)
            } else {
                self.recent = Some((self.id.clone(), self.n, pcm));
                None
            };
            sqlx::query("UPDATE parts SET samples=?,pcm=?,verified=?,voice=?,alignment=?,prefix_pcm=NULL,prefix_voice=NULL,prefix_words=NULL,prefix_rest=NULL WHERE job=? AND n=?")
                .bind(len as i64)
                .bind(saved)
                .bind(ok)
                .bind(&self.model)
                .bind(if ok {Some(serde_json::to_string(&self.marks)?)}else{None})
                .bind(&self.id)
                .bind(self.n)
                .execute(d)
                .await?;
            send(
                out,
                json!({"verified":ok,"samples":len,"section":self.n,"continuous":self.continuous}),
            )?;
            self.n += 1;
            self.reconnect_tried = false;
            self.wait_notified = false;
            if self.continuous {
                self.advance_render(d, out).await?;
            } else if self.precise {
                let target: i64 = sqlx::query_scalar("SELECT minutes FROM jobs WHERE id=?")
                    .bind(&self.id)
                    .fetch_one(d)
                    .await?;
                if self.n == target {
                    self.render_complete(d, out).await?;
                }
            }
        }
        Ok(())
    }
    async fn tool(
        &mut self,
        f: &Value,
        d: &SqlitePool,
        out: &Out,
        call: &str,
    ) -> anyhow::Result<Option<Value>> {
        let name = f["name"].as_str().unwrap_or("");
        let args = &f["args"];
        if matches!(name, "start_story" | "replace_story") {
            // Clarification can span several provider turns. Only a document
            // request may consume the pending text, never an unrelated story.
            if args["kind"].is_string() && args["kind"] != "document" {
                self.attachment = None;
            }
            if args["minutes"]
                .as_i64()
                .is_none_or(|v| !(1..=120).contains(&v))
            {
                return Ok(Some(
                    json!({"needs_duration":true,"ask":"Ask how many minutes, between 1 and 120, in the listener's language. Keep the topic and wait."}),
                ));
            }
            if self.attachment.is_some() && !args["kind"].is_string() {
                return Ok(Some(
                    json!({"error":"Specify kind. Use document only for the pending attached text."}),
                ));
            }
            let attachment = self.attachment.take();
            let nonce = format!("{}:{}", call, f["id"].as_str().unwrap_or("missing"));
            let result = if attachment.is_some() {
                jobs::enqueue_with_text(d, &nonce, args, attachment.as_ref()).await
            } else {
                jobs::enqueue(d, &nonce, args).await
            };
            match result {
                Ok(id) => {
                    if self.id == id {
                        return Ok(Some(json!({"pending":true})));
                    }
                    self.invalidate();
                    self.interrupted = false;
                    self.id = id;
                    self.recent = None;
                    self.reposition = false;
                    self.reconnect_tried = false;
                    self.cursor_floor = self.generation;
                    self.n = 0;
                    (self.precise, self.continuous) =
                        sqlx::query_as("SELECT precise,continuous FROM jobs WHERE id=?")
                            .bind(&self.id)
                            .fetch_one(d)
                            .await?;
                    event(d, "story", "handoff", "", call).await;
                    send(
                        out,
                        json!({"job":self.id,"continuous":self.continuous,"flush":true,"gen":self.generation,"working":false,"state":"Preparing"}),
                    )?;
                    self.waiting = Some(f.clone());
                    return Ok(Some(
                        json!({"accepted":self.id,"delivery":"Acknowledge briefly now in the listener language. End your turn. Script follows automatically."}),
                    ));
                }
                Err(e) => {
                    self.attachment = attachment;
                    return Ok(Some(json!({"error":e})));
                }
            }
        }
        if self.id.is_empty() {
            self.id = sqlx::query_scalar(
                "SELECT id FROM jobs WHERE status!='cancelled' ORDER BY created DESC,rowid DESC LIMIT 1",
            )
            .fetch_optional(d)
            .await?
            .unwrap_or_default()
        }
        let Some(row) = sqlx::query("SELECT * FROM jobs WHERE id=? AND status!='cancelled'")
            .bind(&self.id)
            .fetch_optional(d)
            .await?
        else {
            return Ok(Some(json!({"error":"No active story"})));
        };
        let section: i64 = row.get("section");
        match name {
            "next_section" | "resume_story" | "seek_story" => {
                if name != "next_section" {
                    self.interrupted = false;
                    self.invalidate();
                    self.cursor_floor = self.generation;
                    self.reposition = name == "seek_story";
                    self.n = section;
                    self.precise = row.get("precise");
                    self.continuous = row.get("continuous");
                    let mut offset: i64 = row.get("offset");
                    if name == "seek_story" {
                        let minutes: i64 = row.get("minutes");
                        if let Some(chapter) = args["chapter"].as_i64() {
                            self.n = chapter.saturating_sub(1).clamp(0, minutes - 1);
                            offset = 0;
                        } else if let Some(delta) = args["seconds"].as_i64() {
                            let mut durations = vec![1440000; minutes as usize];
                            let measured:Vec<(i64,i64)>=sqlx::query_as("SELECT n,CAST(samples*ratio AS INTEGER) FROM parts JOIN jobs ON job=id WHERE job=? AND samples>0").bind(&self.id).fetch_all(d).await?;
                            for (n, len) in measured {
                                if let Some(slot) = durations.get_mut(n as usize) {
                                    *slot = len.max(1)
                                }
                            }
                            (self.n, offset) = seek_position(&durations, section, offset, delta);
                        } else {
                            return Ok(Some(json!({"error":"Specify seconds or a chapter."})));
                        }
                    }
                    sqlx::query("UPDATE jobs SET paused=0 WHERE id=?")
                        .bind(&self.id)
                        .execute(d)
                        .await?;
                    if self.continuous {
                        self.waiting = Some(f.clone());
                        self.resume_continuous(d, out, self.n, offset, name == "seek_story")
                            .await?;
                        return Ok(None);
                    }
                    if name == "resume_story"
                        && offset > 0
                        && let Some((job, n, pcm)) = &self.recent
                        && job == &self.id
                        && *n == self.n
                        && offset as usize <= pcm.len() / 2
                    {
                        self.replay = Some(Replay {
                            section: self.n,
                            offset: offset as usize,
                            chunk: pcm.clone(),
                            ratio: 1.,
                            ..Default::default()
                        });
                        self.waiting = Some(f.clone());
                        send(
                            out,
                            json!({"flush":true,"base":offset,"gen":self.generation,"job":self.id,"working":false,"notice":"Continuing buffered audio. Transcript unverified."}),
                        )?;
                        return Ok(None);
                    }
                    if self.restore_prefix(d, out, offset).await? {
                        self.waiting = Some(f.clone());
                        return Ok(None);
                    }
                    if self.replay(d, out, self.n, offset, false).await? {
                        if self.replay.is_some() {
                            self.waiting = Some(f.clone());
                            return Ok(None);
                        }
                        return Ok(Some(json!({"paused":true,"stay_silent":true})));
                    }
                    if name == "seek_story" && self.precise {
                        // Render any missing earlier sections before measuring the whole story.
                        self.render_start = Some((self.n, offset));
                        let prior:Vec<i64>=sqlx::query_scalar("SELECT n FROM parts WHERE job=? AND voice=? AND pcm IS NOT NULL AND n<? ORDER BY n")
                            .bind(&self.id).bind(&self.model).bind(self.n).fetch_all(d).await?;
                        self.n = prior
                            .iter()
                            .enumerate()
                            .take_while(|(i, n)| **n == *i as i64)
                            .count() as i64;
                    } else if name == "seek_story" && offset > 0 {
                        self.seek_samples = offset as usize;
                        send(
                            out,
                            json!({"notice":"Preparing audio up to the requested position."}),
                        )?;
                    }
                    if offset > 0 && name == "resume_story" {
                        self.interrupted = true;
                        send(
                            out,
                            json!({"state":"Paused","boundary":true,"notice":"Saved audio could not be aligned. Say which chapter to play, or ask to restart this section."}),
                        )?;
                        return Ok(Some(
                            json!({"error":"No aligned audio. Ask before restarting the current chapter.","chapter":self.n+1}),
                        ));
                    }
                    send(
                        out,
                        json!({"flush":true,"working":false,"gen":self.generation,"state":"Preparing","notice":"Preparing narration"}),
                    )?;
                } else if self.interrupted || row.get::<bool, _>("paused") {
                    return Ok(Some(json!({"paused":true})));
                }
                if self.active_reading() {
                    return Ok(Some(json!({"pending":true})));
                }
                self.waiting = Some(f.clone());
                return Ok(None);
            }
            "cancel_story" | "pause_story" => {
                let hold = name == "pause_story" && self.cache_active();
                self.discard |= self.continuous && !self.script.is_empty();
                self.invalidate();
                self.cache_paused = hold;
                self.interrupted = true;
                if name == "cancel_story" {
                    self.recent = None;
                }
                sqlx::query(if name == "pause_story" {
                    "UPDATE jobs SET paused=1 WHERE id=?"
                } else {
                    "UPDATE jobs SET status='cancelled',paused=1 WHERE id=?"
                })
                .bind(&self.id)
                .execute(d)
                .await?;
                send(
                    out,
                    json!({"flush":true,"gen":self.generation,"working":false,"preparing":false,
                    "state":if name=="pause_story"{"Paused"}else{"Listening"},
                    "job":if name=="pause_story"{&self.id}else{""}}),
                )?;
            }
            "source_question" => {
                self.checkpoint(d).await?;
                let heard = checkpoint::heard(d, &self.id, section).await?;
                return Ok(Some(json!({"lastCompleted":heard})));
            }
            "inspect_story" => {
                return Ok(Some(
                    json!({"status":row.get::<String,_>("status"),"section":section+1}),
                ));
            }
            _ => return Ok(Some(json!({"error":"Unknown action"}))),
        }
        Ok(Some(json!({"ok":true})))
    }
}
// WebSocket close reasons can contain private request details. Map only
// known permanent failures, never log or forward provider-supplied text.
fn close_category(reason: &str) -> Option<&'static str> {
    let lower = reason.to_ascii_lowercase();
    if [
        "quota",
        "resource_exhausted",
        "rate limit",
        "too many requests",
    ]
    .iter()
    .any(|p| lower.contains(p))
    {
        Some(
            "Rate limit or quota reached on Gemini Live. Check your provider usage before retrying.",
        )
    } else if lower.contains("api_key_invalid") || lower.contains("api key not valid") {
        Some("Invalid credential for Gemini Live")
    } else if lower.contains("permission denied") {
        Some("Access denied for Gemini Live")
    } else {
        None
    }
}
#[test]
fn closing_reasons_never_echo_private_request_details() {
    assert!(
        close_category("You exceeded your current quota: private data")
            .unwrap()
            .starts_with("Rate limit")
    );
    assert!(
        !close_category("RESOURCE_EXHAUSTED private data")
            .unwrap()
            .contains("private")
    );
    assert_eq!(close_category("internal error"), None);
}

#[allow(clippy::too_many_arguments)]
async fn connect(
    a: &App,
    t: &str,
    out: &Out,
    ctrl: &mut mpsc::Receiver<Value>,
    audio: &mut mpsc::Receiver<axum::body::Bytes>,
    incoming: &mut mpsc::Receiver<Value>,
    id: &str,
    model: &str,
    key: &str,
    handle: &mut String,
    s: &mut Story,
) -> anyhow::Result<()> {
    if !s.cache_active() {
        send(out, json!({"state":"Connecting","model":model}))?;
    }
    let connection = timeout(
        Duration::from_secs(12),
        tokio_tungstenite::connect_async(request(key)?),
    );
    tokio::pin!(connection);
    let (ws, _) = if s.cache_active() {
        tokio::select! {
            res=&mut connection=>res,
            r=s.keep_playing(&a.db,t,out,ctrl,incoming)=>{r?;connection.await}
        }
    } else {
        connection.await
    }
    .map_err(|_| anyhow::anyhow!("Network"))?
    .map_err(|e| match e {
        tokio_tungstenite::tungstenite::Error::Http(r) => {
            anyhow::anyhow!(classify(r.status().as_u16(), ""))
        }
        _ => anyhow::anyhow!("Network"),
    })?;
    session(ws, a, t, out, ctrl, audio, incoming, id, model, handle, s).await
}
#[allow(clippy::too_many_arguments)]
async fn session<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin>(
    ws: tokio_tungstenite::WebSocketStream<T>,
    a: &App,
    t: &str,
    out: &Out,
    ctrl: &mut mpsc::Receiver<Value>,
    audio: &mut mpsc::Receiver<axum::body::Bytes>,
    incoming: &mut mpsc::Receiver<Value>,
    id: &str,
    model: &str,
    handle: &mut String,
    s: &mut Story,
) -> anyhow::Result<()> {
    let d = &a.db;
    let (mut sink, mut source) = ws.split();
    let (priority, mut high) = mpsc::channel(16);
    let (frames, mut low) = mpsc::channel(12);
    let (flush, mut clear) = mpsc::channel::<()>(2);
    let writer = async move {
        loop {
            let m = tokio::select! {biased;Some(())=clear.recv()=>{while low.try_recv().is_ok(){}continue},x=high.recv()=>x,x=low.recv()=>x};
            let Some(m) = m else { break };
            if !matches!(
                timeout(Duration::from_secs(4), sink.send(m)).await,
                Ok(Ok(()))
            ) {
                break;
            }
        }
    };
    tokio::pin!(writer);
    // A diagnostic INSERT can wait on the writer's SQLite transaction for
    // several seconds. Poll it independently of speech and control packets.
    // Only these best-effort metrics may be dropped under backpressure.
    let (reports, mut metrics) = mpsc::channel::<(&'static str, String)>(16);
    // Use a separate task so an in-flight insert can release its connection
    // while this session awaits a cursor write, even on a one-connection pool.
    let (events_db, voice, call_id) = (d.clone(), model.to_owned(), id.to_owned());
    tokio::spawn(async move {
        while let Some((component, code)) = metrics.recv().await {
            let _ = timeout(
                Duration::from_millis(250),
                event(&events_db, component, &code, &voice, &call_id),
            )
            .await;
        }
    });
    priority.try_send(wire(setup(model, handle)))?;
    let mut tick = tokio::time::interval(Duration::from_millis(75));
    let start = Instant::now();
    let mut count = 0;
    let mut ready = false;
    let mut first = true;
    let mut lookup = None;
    let mut captions = false;
    let mut next_frame_notice = Instant::now();
    let mut command = String::new();
    let mut last_request: Option<Instant> = None;
    let mut resume_due = None;
    let mut turn = AnswerTurn::default();

    s.discard = false;
    loop {
        tokio::select! {
        biased;
        v=ctrl.recv()=>{let Some(v)=v else{return Ok(())};
        if let Some(m)=v["mute"].as_bool(){s.muted=m;while audio.try_recv().is_ok(){} if m&&ready{let _=flush.try_send(());priority.try_send(wire(json!({"realtimeInput":{"audioStreamEnd":true}})))?;}}
        if v["pause"]==true && s.continuous && (s.continuous_playback() || s.active_reading()) {
            let cur=&v["cursor"];
            if cur["job"]==s.id && s.accept_cursor(cur) && let (Some(n),Some(pos))=(cur["section"].as_i64(),cur["played"].as_i64()){s.record_played(d,n,pos,cur).await?;}
            s.pause_continuous(d,out,&priority).await?;
            continue
        }
        if v["cut"]==true{
        turn.new_input();
        s.attachment=None;
        if v["suspended"]!=true && s.awaiting_opening(){Lookup::cancel(&mut lookup,&priority)?;continue}
        command.clear();resume_due=None;
        let cur=&v["cursor"];
        if cur["job"]==s.id && s.accept_cursor(cur) && let (Some(n),Some(pos))=(cur["section"].as_i64(),cur["played"].as_i64()){s.record_played(d,n,pos,cur).await?;}
        s.checkpoint(d).await?;
        // Provider interruption or turn completion can win the race with
        // the device. A late cut must never discard a new conversational reply.
        let current=v["gen"].as_u64().is_none_or(|g|g==s.generation);
        let cached=s.replay.is_some();
        if v["suspended"]==true {
            sqlx::query("UPDATE jobs SET paused=1 WHERE id=?").bind(&s.id).execute(d).await?;
        }
        if !current&&!cached&&!s.playing_story{
          Lookup::cancel(&mut lookup,&priority)?;s.take_floor(&priority)?;
          continue
        }
        Lookup::cancel(&mut lookup,&priority)?;s.take_floor(&priority)?;
        s.discard= !cached && (s.playing_story||current&&v["generating"]==true);
        s.playing_story=false;
        s.invalidate();
        send(out,json!({"flush":true,"working":false,"gen":s.generation,"state":"Listening"}))?;
        event(d,"audio","interruption",model,id).await;
        }}
        _=&mut writer=>anyhow::bail!("Disconnected"),
        found=Lookup::poll(&mut lookup)=>{
            if let Some(job)=lookup.take(){
            let (result,view,code)=match found{
                Ok((data,links))=>(data,links,"delegation complete"),
                Err(reason)=>(json!({"error":reason}),Value::Null,"delegation failed")
            };
            let notice=result["error"].as_str().unwrap_or("").to_owned();
            if !notice.is_empty(){event(d,"task",&notice,model,id).await;}
            turn.expect_reply();
            priority.try_send(job.answer(result))?;
            send(out,json!({"discovery":view,"notice":notice,"working":false,"delegated":code=="delegation complete"}))?;
            event(d,"research",code,model,id).await;
            }
        },
        v=incoming.recv()=>{let Some(v)=v else{return Ok(())};
        if v["stopTask"]==true{s.attachment=None;Lookup::cancel(&mut lookup,&priority)?;send(out,json!({"working":false,"notice":""}))?;}
        if let Some(flag)=v["captions"].as_bool(){captions=flag}
        if let Some(text)=v["text"].as_str()&&ready&&!text.trim().is_empty(){
        if v.get("document").is_none() && s.continuous {
            if (s.continuous_playback() || s.active_reading()) && continuous::keep_request(text){continue}
            if (s.continuous_playback() || s.active_reading()) && continuous::pause_request(text) {
                s.pause_continuous(d,out,&priority).await?;
                continue
            }
            if s.interrupted && resume_request(text) {
                command.clear();resume_due=None;
                Lookup::cancel(&mut lookup,&priority)?;
                s.resume_saved_continuous(d,out).await?;
                continue
            }
        }
        turn.new_input();
        if v.get("document").is_some(){
            s.attachment=None;
            match workflow::Attachment::parse(&v){
                Ok(doc)=>s.attachment=Some(doc),
                Err(e)=>{send(out,json!({"notice":e}))?;continue}
            }
        }
        let was_reading=s.last_audio.is_some();
        Lookup::cancel(&mut lookup,&priority)?;s.checkpoint(d).await?;
        if !s.awaiting_opening(){s.take_floor(&priority)?;s.invalidate();}
        command.clear();
        resume_due=if s.parked.is_some()&&resume_request(text){Some(Instant::now()+Duration::from_millis(1400))}else{None};
        send(out,json!({"flush":true,"working":false,"gen":s.generation}))?;
        if s.attachment.is_none() && let Some(job)=s.side_question(text,a,id,&mut turn).await? {
            // Old narration can still be arriving after the writer answers.
            // Wait for its actual provider interruption or end-of-turn fence.
            s.discard=was_reading;
            lookup=Some(job);
            send(out,json!({"working":true,"notice":"Checking the story so far…"}))?;
        }else{priority.try_send(wire(json!({"realtimeInput":{"text":text}})))?;}
        }
        if let Some(queued)=v.get("continueCache") && ready && s.id.is_empty() {
            if !s.reattach(d,out,queued,&v["cursor"]).await? {
                send(out,json!({"detached":true,"state":"Paused","notice":"Saved recording changed. Choose a story in History to resume."}))?;
            }
            continue
        }
        if let Some(job)=v["resume"].as_str(){
        let accepted_start=if v["accepted"]==true && s.id==job {s.render_start.take()} else {None};
        s.attachment=None;s.checkpoint(d).await?;s.take_floor(&priority)?;
        if let Some(old)=s.parked.take(){
            let mut end=response(&old,json!({"closed":true}));
            end["toolResponse"]["functionResponses"][0]["scheduling"]=json!("SILENT");
            priority.try_send(wire(end))?;
        }
        s.invalidate();resume_due=None;command.clear();s.id=job.to_string();
        if let Some((n,off,precise,continuous))=sqlx::query_as::<_,(i64,i64,bool,bool)>("SELECT section,offset,precise,continuous FROM jobs WHERE id=? AND status!='cancelled'").bind(job).fetch_optional(d).await?{
        let restart=continuous && v["restart"]==true;
        let (n,off)=if let Some(start)=accepted_start{start}else if restart{(0,0)}else if v["bookmark"]==true{
        let mark:Option<String>=sqlx::query_scalar("SELECT bookmark FROM jobs WHERE id=?").bind(job).fetch_one(d).await?;
        mark.and_then(|m|{let (n,o)=m.split_once(':')?;Some((n.parse().ok()?,o.parse().ok()?))}).unwrap_or((n,off))
        }else{(n,off)};
        s.n=n;s.precise=precise;s.continuous=continuous;s.interrupted=false;s.cursor_floor=s.generation;s.reposition=restart||v["bookmark"]==true;
        sqlx::query("UPDATE jobs SET paused=0 WHERE id=? AND status!='cancelled'").bind(job).execute(d).await?;
        if s.continuous {
            s.resume_continuous(d,out,n,off,false).await?;
        }else if !s.replay(d,out,n,off,v["accepted"]==true).await?{send(out,json!({"notice":"No verified audio. Ask Katha to resume at the section start.","boundary":true}))?}}
        }
        if let (Some(job),Some(n),Some(pos))=(v["job"].as_str(),v["section"].as_i64(),v["played"].as_i64())&&job==s.id && s.accept_cursor(&v){s.record_played(d,n,pos,&v).await?;}
        s.playback_ack(&v, out)?;
        if let Some(e)=v["event"].as_str()&&matches!(e,"capture"|"echo"|"first played"|"drop"|"underrun"|"overrun"){let _=reports.try_send(("audio",e.to_owned()));}
        }
        _=tick.tick()=>{
        count+=1;
        if resume_due.is_some_and(|deadline| Instant::now()>=deadline) && lookup.is_none(){
            resume_due=None;
            if s.interrupted && s.continuous {
                s.resume_saved_continuous(d,out).await?;
            } else if s.interrupted && let Some(f)=s.parked.take(){
                let mut resume=f.clone();
                resume["name"]=json!("resume_story");
                if let Some(result)=s.tool(&resume,d,out,id).await?{
                    let mut end=response(&f,result);
                    end["toolResponse"]["functionResponses"][0]["scheduling"]=json!("SILENT");
                    priority.try_send(wire(end))?;
                }else{
                    s.waiting=Some(f);
                    event(d,"story","resume from speech",model,id).await;
                }
            }
            command.clear();
        }
        s.can_resume = !handle.is_empty();
        s.check_delivery(d,out,&priority).await?;
        s.pump(d,out).await?;
        if !ready&&start.elapsed()>Duration::from_secs(15){anyhow::bail!("Setup timeout")}
        if count%13==0{
        if !valid(d,t).await{return Ok(())}
        if !s.id.is_empty()&&!sqlx::query_scalar::<_,bool>("SELECT status!='cancelled' FROM jobs WHERE id=?").bind(&s.id).fetch_optional(d).await?.unwrap_or(false){
        s.take_floor(&priority)?;s.discard= !s.script.is_empty();s.invalidate();s.id.clear();send(out,json!({"flush":true,"working":false,"state":"Listening"}))?;}
        }
        if ready && !turn.busy() && !s.interrupted &&s.active_reading()&&s.script.is_empty()&&s.replay.is_none()&&lookup.is_none(){
        if s.refresh_tool {
            s.refresh_tool=false;
            // A streaming tool already owns this passage. Drain any late packets
            // before retrying it. Asking for a second call here can interrupt the
            // retry and return the session to conversation.
            s.refresh_deadline=Some(Instant::now()+Duration::from_millis(225));
        }
        if s.refresh_deadline.is_some_and(|until| Instant::now()<until){continue}
        s.refresh_deadline=None;
        let r=sqlx::query("SELECT status,error,minutes,paused,script,target_wpm,jobs.language,
        CASE WHEN json_extract(jobs.plan,'$.manuscriptVersion')=1 OR (jobs.verbatim=1 AND jobs.continuous=1) THEN
            (SELECT sum(p.target_words) FROM parts p WHERE p.job=jobs.id AND p.n>=parts.n)
        END AS words_left,(SELECT coalesce(sum(CASE WHEN prior.samples>0 THEN prior.samples/24000.0 ELSE 60.0 END),0.0) FROM parts prior WHERE prior.job=jobs.id AND prior.n<parts.n) AS before_seconds FROM jobs LEFT JOIN parts ON job=id AND n=? WHERE id=?").bind(s.n).bind(&s.id).fetch_optional(d).await?;
        if let Some(r)=r{
        let result=if r.get::<&str,_>("status")=="cancelled" || r.get::<bool,_>("paused"){json!({"paused":true})}
        else if s.n>=r.get::<i64,_>("minutes"){json!({"finished":true})}
        else if let Some(script)=r.get::<Option<String>,_>("script"){s.waiting_since=None;s.wait_notified=false;s.playing_story=true;s.script=script;
        let mut reading=s.prepare_reading();
        if s.continuous && s.suffix.is_none() {
            send(out,json!({"job":s.id,"state":"Preparing","preparing":true,"continuous":true,
                "recordingSection":s.n+1,"minutes":r.get::<i64,_>("minutes"),
                "notice":"Playback starts automatically when the recording is ready."}))?;
        }
        s.discard=false;
        let base=r.get::<i64,_>("target_wpm");
        let rate=if let Some(words)=r.get::<Option<i64>,_>("words_left"){
            let seconds=r.get::<i64,_>("minutes") as f64*60.0-r.get::<f64,_>("before_seconds");
            let rate=timing::reading_rate(base,words,seconds);
            let count=reading["script"].as_str().unwrap_or_default().split_whitespace().count();
            reading["targetSeconds"]=json!((count as f64*60.0/rate as f64).round().max(1.0));
            reading["instruction"]=json!("Speak the exact script once, matching targetSeconds with natural phrase pauses. Start immediately. No labels, acknowledgement, recap or explanation.");
            rate
        }else{base};
        send(out,json!({"job":s.id,"base":if s.suffix.is_some(){s.pcm.len()/2}else{0},"title":format!("Section {}",s.n+1),"startSeconds":r.get::<f64,_>("before_seconds"),"startSection":s.n,"wpm":rate,"minutes":r.get::<i64,_>("minutes")}))?;
        reading["targetWpm"]=json!(rate);
        reading["last"]=json!(s.n+1==r.get::<i64,_>("minutes")&&!s.has_more());
        reading}
        else if r.get::<&str,_>("status")=="queued" && let Some(message)=r.get::<Option<String>,_>("error"){
            if !s.wait_notified || s.waiting_since.take().is_some() {s.wait_notified=true;s.waiting_since=None;send(out,json!({"state":"Preparing","preparing":true,"notice":message}))?;}
            continue
        }
        else if r.get::<&str,_>("status")=="failed"{
        send(out,json!({"preparing":false,"notice":r.get::<Option<String>,_>("error").unwrap_or_else(||"Story writing failed".into()),"state":"Listening"}))?;
        json!({"error":r.get::<Option<String>,_>("error")})}
        else{
            if s.waiting_since.is_none() && s.wait_notified {
                send(out,json!({"preparing":true,"notice":"Retrying narration automatically…"}))?;
            }
            if s.n==0 && count%26==0 && s.wait_notified {
                let stage=preparation_stage(d,&s.id).await?;
                if !stage.is_empty() && s.stage!=stage{
                    s.stage=stage;
                    send(out,json!({"preparing":true,"notice":s.stage}))?;
                }
            }
            let since=s.waiting_since.get_or_insert_with(Instant::now);
            if since.elapsed()>Duration::from_secs(2) && !s.wait_notified {
                s.wait_notified=true;
                send(out,json!({"preparing":true,"notice":if s.n==0{"Writing and checking the complete story before playback…"}else{"Preparing the next passage. Narration will continue automatically."}}))?;
            }
            continue
        };
        let more=result["script"].is_string();
        let finished=result["finished"]==true;
        let failed=result["error"].is_string();
        // If the provider has stopped consuming streaming responses on this
        // tool, send the actual unread script on Live's real-time text input.
        // No synthetic listener utterance or new function ID. The open tool
        // still owns completion, interruption and cancellation.
        if more && (s.direct_reading || s.retry>0 || s.delivery_retry || s.reconnect_tried) {
            let mut passage=json!({"script":result["script"],"targetWpm":result["targetWpm"],"targetSeconds":result["targetSeconds"]});
            if s.continuous && r.get::<&str,_>("language") == "Hindi" {
                passage["instruction"]=json!("Read the script exactly once in Hindi. Keep Hindi words in Devanagari throughout, without Romanization, preamble or commentary.");
            }
            let payload=format!("KATHA_READING {passage}");
            priority.try_send(wire(json!({"realtimeInput":{"text":payload}})))?;
            event(d,"audio","direct script recovery",model,&s.id).await;
            continue
        }
        if s.direct_reading {
            s.direct_reading=false;
            send(out,json!({"turnEnd":true,"preparing":false}))?;
            continue
        }
        let Some(f)=s.waiting.as_ref() else{continue};
        let mut reply=response(f,result);
        reply["toolResponse"]["functionResponses"][0]["willContinue"]=json!(more);
        if !more{s.waiting=None;if finished||failed{send(out,json!({"turnEnd":true,"preparing":false}))?;reply["toolResponse"]["functionResponses"][0]["scheduling"]=json!("SILENT");}}
        priority.try_send(wire(reply))?;
        }}
        }
        m=source.next()=>{
        let Some(Ok(msg))=m else{anyhow::bail!("Disconnected")};
        if let Message::Close(frame)=msg{
            if let Some(f)=frame{
                let code=u16::from(f.code);
                if let Some(category)=close_category(&f.reason){anyhow::bail!(category)}
                if !matches!(code,1000|1001|1011){anyhow::bail!("Live closed WS {code}")}
                if !ready {event(d,"live",if code==1011{"provider setup failure 1011"}else{"closed during setup"},model,id).await;}
            }
            anyhow::bail!("Disconnected")
        }
        if !msg.is_text()&&!msg.is_binary(){continue}
        let v:Value=serde_json::from_slice(&msg.into_data())?;
        if let Some(code)=v["error"]["code"].as_u64(){anyhow::bail!(classify(code as u16,""))}
        if v.get("setupComplete").is_some(){ready=true;
        if s.cache_active(){send(out,json!({"state":if s.cache_paused{"Paused"}else{"Narrating"},"ready":true,"voiceOffline":false,"notice":""}))?;}
        else{send(out,json!({"state":"Listening","ready":true,"voiceOffline":false}))?;}let _=reports.try_send(("live","connected".into()));s.recovered(d,out).await?;}
        if v["sessionResumptionUpdate"]["resumable"]==false{handle.clear()}
        if v["sessionResumptionUpdate"]["resumable"]==true{*handle=v["sessionResumptionUpdate"]["newHandle"].as_str().unwrap_or("").into()}
        if let Some(ids)=v["toolCallCancellation"]["ids"].as_array(){
            if lookup.as_ref().is_some_and(|job:&Lookup|job.cancelled_by(ids)){lookup=None;turn.new_input();send(out,json!({"working":false,"notice":""}))?;}
            if s.parked.as_ref().is_some_and(|f|ids.contains(&f["id"])){s.parked=None;}
            if s.waiting.as_ref().is_some_and(|f|ids.contains(&f["id"])){
                if s.continuous && !s.interrupted {
                    // The provider no longer owns this tool. The local
                    // recording and the listener's request are still valid.
                    s.waiting=None;
                    s.direct_reading=true;
                    if !s.script.is_empty() {
                        s.rollback_pending();
                        s.script.clear();
                        s.sent_at=None;
                        s.last_audio=None;
                        s.refresh_tool=true;
                    }
                } else {
                s.checkpoint(d).await?;s.invalidate();s.interrupted=true;
                send(out,json!({"flush":true,"gen":s.generation,"state":"Paused","preparing":false,"notice":"Narration was cancelled. Ask to resume from your saved position."}))?;
                }
            }
        }
        if v.get("goAway").is_some(){anyhow::bail!("GoAway")}
        let sc=&v["serverContent"];
        let listening=s.continuous_playback();
        let tracking=listening || (s.continuous && s.active_reading() && !s.interrupted);
        let mut paused_here=false;
        let refreshing=s.recovery_boundary(sc);
        let side_boundary=sc["interrupted"]==true && ((s.discard && s.interrupted && turn.signature.is_some()) || refreshing);
        if (sc["interrupted"]==true && !side_boundary) || sc["inputTranscription"]["text"].as_str().is_some_and(|s|!s.trim().is_empty()){turn.new_input();}
        if tracking {
            let input=&sc["inputTranscription"];
            if input["text"].as_str().is_some_and(|x| !x.trim().is_empty()) { last_request=Some(Instant::now()); }
            let utterance=transcribe(&mut command,input).or_else(||
                (sc["turnComplete"]==true && !command.is_empty()).then(||std::mem::take(&mut command))
            );
            let phrase=utterance.as_deref().unwrap_or(&command);
            if (phrase.is_empty() && input["finished"]==true) || continuous::keep_request(phrase) {
                last_request=None;
            }
            if utterance.as_deref().is_some_and(continuous::pause_request) {
                paused_here=true;
                last_request=None;
                resume_due=None;
                s.pause_continuous(d,out,&priority).await?;
                event(d,"story","spoken pause",model,&s.id).await;
            }
        }
        if !listening && !paused_here {
        if side_boundary {
            if refreshing{event(d,"story","self interruption ignored",model,&s.id).await;}
            s.discard=refreshing && s.script.is_empty();
        }
        else if sc["interrupted"]==true && s.continuous && s.active_reading() && !s.interrupted {
            // Live can cancel its own turn when it detects room noise. An
            // unfinished recording has never reached the speaker. Discard
            // just that turn, giving pending control tools time to arrive.
            if !s.script.is_empty() {
                s.rollback_pending();s.script.clear();s.last_audio=None;s.sent_at=None;s.delivery_retry=true;
            }
            s.discard=true;
            s.refresh_deadline=Some(Instant::now()+Duration::from_millis(1000));
        }
        else if sc["interrupted"]==true{if s.active_reading(){event(d,"story","provider interruption",model,&s.id).await;}s.checkpoint(d).await?;Lookup::cancel(&mut lookup,&priority)?;if !s.awaiting_opening(){s.take_floor(&priority)?;s.playing_story=false;s.invalidate();}s.discard=false;send(out,json!({"flush":true,"working":false,"state":"Listening","notice":"","gen":s.generation}))?;}
        }
        let input=&sc["inputTranscription"];
        if !tracking && s.interrupted && (s.parked.is_some() || s.continuous) && input.is_object(){
            if input["text"].as_str().is_some_and(|s|!s.trim().is_empty()){resume_due=None;}
            if let Some(command)=transcribe(&mut command,input){
                if resume_request(&command){resume_due=Some(Instant::now()+Duration::from_millis(900));}
                else if lookup.is_none() && let Some(job)=s.side_question(&command,a,id,&mut turn).await?{
                    lookup=Some(job);
                    send(out,json!({"working":true,"notice":"Checking the story so far…"}))?;
                }
            }
        }
        if sc["turnComplete"]==true && !command.is_empty(){
            if lookup.is_none() && resume_request(&command){resume_due=Some(Instant::now()+Duration::from_millis(250));}
            command.clear();
        }
        if !listening&&!s.discard&&s.refresh_deadline.is_none()&&s.replay.is_none()&&resume_due.is_none()&&lookup.is_none()&&(!s.script.is_empty()||(!turn.answered&&s.suffix.is_none()&& !s.refresh_tool)){ if captions&&let Some(line)=sc["outputTranscription"]["text"].as_str(){send(out,json!({"caption":line}))?;}
        if let Some(x)=sc["outputTranscription"]["text"].as_str()&&!s.script.is_empty()&&s.words.len()<64000{s.words.push_str(x);
            let at=s.pcm.len()/2;
            if at>0 && s.marks.len()<1500{s.marks.push((at,s.words.split_whitespace().count().saturating_sub(1)));}
        }
        if let Some(parts)=sc["modelTurn"]["parts"].as_array(){for p in parts{
        if let Some(b)=p["inlineData"]["data"].as_str(){
        let Ok(audio)=B64.decode(b) else{continue};
        if audio.is_empty() || audio.len()%2!=0{continue}
        s.sent_at=None;
        if s.script.is_empty(){turn.speaking=true;}else{s.last_audio=Some(Instant::now());}
        s.playing_story= !s.script.is_empty();
        if first{let _=reports.try_send(("live","first generated".into()));first=false}
        if !s.script.is_empty(){
            anyhow::ensure!(s.pcm.len()+audio.len()<=8500000,"Narration exceeded section audio limit");
            s.pcm.extend(audio);
        }else{
            s.seq+=1;
            send(out,json!({"pcm":b,"seq":s.seq,"gen":s.generation,"ms":start.elapsed().as_millis(),"job":"","section":s.n}))?;
        }
        }}}
        s.release(out,start.elapsed().as_millis())?;
        }
        if sc["turnComplete"]==true{
            turn.complete();s.playing_story=false;s.discard=false;
            if !listening {
                s.finish(d,out).await?;
                s.generation+=1;
                send(out,json!({"turnEnd":true,"preparing":s.active_reading()&&!s.interrupted&&s.replay.is_none()}))?;
            }
        }
        if let Some(fs)=v["toolCall"]["functionCalls"].as_array(){for f in fs{
        let Some(fid)=f["id"].as_str() else{continue};
        if !s.seen.insert(fid.to_owned()){continue}
        if s.continuous_playback() || (s.continuous && s.active_reading() && !s.interrupted) {
            // Ignore unsolicited calls and continuation prompts. A spoken
            // request may still pause, seek, replace or ask about the story.
            let recent = last_request.is_some_and(|t| t.elapsed()<Duration::from_secs(6));
            if !recent || matches!(f["name"].as_str(), Some("resume_story"|"next_section")) {
                let mut reply=response(f,json!({"pending":true}));
                reply["toolResponse"]["functionResponses"][0]["scheduling"]=json!("SILENT");
                priority.try_send(wire(reply))?;
                continue
            }
            last_request=None;
        }
        if matches!(f["name"].as_str(),Some("resume_story"|"seek_story"|"start_story"|"replace_story"|"cancel_story"|"pause_story")){
            command.clear();resume_due=None;
            if f["name"]=="pause_story"{
                s.take_floor(&priority)?;
            }else if let Some(old)=s.parked.take(){
                let mut end=response(&old,json!({"closed":true}));
                end["toolResponse"]["functionResponses"][0]["scheduling"]=json!("SILENT");
                priority.try_send(wire(end))?;
            }
        }
        if (f["name"]=="resume_story" && !s.interrupted && s.active_reading()) || (matches!(f["name"].as_str(),Some("start_story"|"replace_story")) && turn.started){
            let mut skip=response(f,json!({"pending":true}));
            skip["toolResponse"]["functionResponses"][0]["scheduling"]=json!("SILENT");
            priority.try_send(wire(skip))?;
            continue
        }
        if matches!(f["name"].as_str(),Some("stop_task"|"resume_story"|"seek_story"|"cancel_story")){
            s.attachment=None;
        }
        if f["name"]=="stop_task"||matches!(f["name"].as_str(),Some("replace_story"|"start_story"|"resume_story"|"seek_story"|"cancel_story")){
          Lookup::cancel(&mut lookup,&priority)?;
          send(out,json!({"working":false,"notice":""}))?;
          if f["name"]=="stop_task"{priority.try_send(wire(response(f,json!({"stopped":true}))))?;continue}
        }
        if f["name"]=="list_scripture_stories"||f["name"]=="delegate_task"||f["name"]=="source_question"{
          resume_due=None;command.clear();
          if lookup.as_ref().is_some_and(Lookup::is_side_question)|| !turn.delegate(f){
              let mut answer=response(f,json!({"duplicate":true}));
              answer["toolResponse"]["functionResponses"][0]["scheduling"]=json!("SILENT");
              priority.try_send(wire(answer))?;
              continue
          }
          s.attachment=None;
          let mut request=f.clone();
          if f["name"]=="source_question"{
              let data=s.tool(f,d,out,id).await?.unwrap_or(Value::Null);
              request["heard"]=data["lastCompleted"].clone();
          }
          Lookup::cancel(&mut lookup,&priority)?;
          if !s.awaiting_opening(){s.take_floor(&priority)?;}
          if s.replay.is_some()||s.playing_story||!s.script.is_empty(){s.checkpoint(d).await?;s.invalidate();send(out,json!({"flush":true,"working":false,"gen":s.generation}))?;}
          lookup=Some(Lookup::start(&request,a,id));
          send(out,json!({"notice":"Working with NVIDIA…","discovery":null,"working":true}))?;
          continue
        }
        if matches!(f["name"].as_str(),Some("pause_story"|"seek_story"|"replace_story"|"start_story")){s.checkpoint(d).await?;}
        if let Some(result)=s.tool(f,d,out,id).await?{
        let accepted=result["accepted"].is_string();
        let pending=result["pending"]==true;
        let mut answer=response(f,result);
        if accepted{turn.started=true;turn.expect_reply();answer["toolResponse"]["functionResponses"][0]["willContinue"]=json!(true);}
        if pending{answer["toolResponse"]["functionResponses"][0]["scheduling"]=json!("SILENT");}
        if f["name"]=="next_section"&&s.interrupted{answer["toolResponse"]["functionResponses"][0]["scheduling"]=json!("SILENT");}
        priority.try_send(wire(answer))?;}
        }}
        }
        Some(b)=audio.recv()=>{if !s.muted{s.observe_mic(&b);}
        if ready&&!s.muted&&frames.try_send(wire(json!({"realtimeInput":{"audio":{"data":B64.encode(b),"mimeType":"audio/pcm;rate=16000"}}}))).is_err() && Instant::now()>=next_frame_notice{
            next_frame_notice=Instant::now()+Duration::from_secs(1);
            let _=reports.try_send(("audio","drop".into()));
        }}
        }
    }
}
impl Story {
    async fn side_question(
        &self,
        text: &str,
        app: &App,
        id: &str,
        turn: &mut AnswerTurn,
    ) -> anyhow::Result<Option<Lookup>> {
        let Some(stream) = self.parked.as_ref() else {
            return Ok(None);
        };
        if !self.interrupted || !story_question(text) {
            return Ok(None);
        }
        let Some((section,language))=sqlx::query_as::<_,(i64,String)>("SELECT section,coalesce(language,'Hindi') FROM jobs WHERE id=? AND status!='cancelled'").bind(&self.id).fetch_optional(&app.db).await? else{return Ok(None)};
        let heard = checkpoint::heard(&app.db, &self.id, section).await?;
        if heard.as_array().is_none_or(Vec::is_empty) {
            return Ok(None);
        }
        let request = json!({"name":"source_question","args":{"question":text,"language":language},"heard":heard});
        Ok(turn
            .delegate(&request)
            .then(|| Lookup::side_question(stream, &request, app, id)))
    }
    async fn record_played(
        &mut self,
        db: &SqlitePool,
        n: i64,
        pos: i64,
        frame: &Value,
    ) -> anyhow::Result<()> {
        if !(0..=86400000).contains(&pos) || n < 0 {
            return Ok(());
        }
        if let Some(ack) = frame["ack"].as_u64() {
            if ack <= self.last_ack {
                return Ok(());
            }
            self.last_ack = ack;
        }
        if self.reposition {
            let base = frame["base"].as_i64().unwrap_or(0).clamp(0, pos);
            let mut tx = db.begin().await?;
            let change=sqlx::query("UPDATE jobs SET section=?,offset=? WHERE id=? AND status!='cancelled' AND EXISTS (SELECT 1 FROM parts WHERE job=jobs.id AND n=?)").bind(n).bind(pos).bind(&self.id).bind(n).execute(&mut *tx).await?;
            if change.rows_affected() == 0 {
                return Ok(());
            }
            sqlx::query("UPDATE parts SET heard_from=?,heard=? WHERE job=? AND n=?")
                .bind(base)
                .bind(pos)
                .bind(&self.id)
                .bind(n)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            self.reposition = false;
        } else {
            storage::advance_cursor(db, &self.id, n, pos).await?;
        }
        Ok(())
    }
    fn accept_cursor(&self, frame: &Value) -> bool {
        frame["gen"].as_u64().map_or(self.cursor_floor == 0, |g| {
            g >= self.cursor_floor && g <= self.generation
        })
    }
}

// Restrict local routing to questions with an explicit narrative context.
// Ambiguous requests, external searches and playback commands go to Live.
fn story_question(input: &str) -> bool {
    let t = input.to_lowercase();
    if t.len() > 4000
        || [
            "web search",
            "search the web",
            "दूसरी कहानी",
            "नई कहानी",
            "another story",
            "continue",
            "resume",
            "आगे सुनाओ",
            "पीछे जाओ",
        ]
        .iter()
        .any(|x| t.contains(x))
    {
        return false;
    }
    let question = t.contains('?')
        || [
            "क्यों",
            "कैसे",
            "किसने",
            "क्या",
            "कौन",
            "कब",
            "why ",
            "what ",
            "who ",
            "kaun ",
            "kyun ",
            "kya ",
        ]
        .iter()
        .any(|x| t.contains(x));
    question
        && [
            "शुरुआत",
            "पात्र",
            "कहानी में",
            "इस कहानी",
            "कथा में",
            "अभी जो",
            "पहले जो",
            "in the story",
            "in this story",
            "character",
            "at the beginning",
            "kahani mein",
            "shuruaat",
        ]
        .iter()
        .any(|x| t.contains(x))
}
// Track a single delegated answer across multiple nonblocking provider turns.
// Keep the request signature in memory only until new listener input.
#[derive(Default)]
struct AnswerTurn {
    started: bool,
    signature: Option<u64>,
    expected: Option<Instant>,
    speaking: bool,
    answered: bool,
}
impl AnswerTurn {
    fn new_input(&mut self) {
        *self = Self::default();
    }
    fn delegate(&mut self, f: &Value) -> bool {
        let args = &f["args"];
        let request = ["request", "question", "scripture"]
            .iter()
            .find_map(|k| args[*k].as_str())
            .unwrap_or("");
        let key = request
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .trim_end_matches(['?', '!', '.', '।'])
            .to_lowercase();
        use std::hash::{Hash, Hasher};
        let mut digest = std::collections::hash_map::DefaultHasher::new();
        key.hash(&mut digest);
        let key = digest.finish();
        if self.answered || self.signature.as_ref() == Some(&key) {
            return false;
        }
        self.signature = Some(key);
        true
    }
    fn expect_reply(&mut self) {
        self.expected = Some(Instant::now());
        self.speaking = false;
        self.answered = false;
    }
    fn busy(&self) -> bool {
        self.expected
            .is_some_and(|t| t.elapsed() < Duration::from_secs(if self.speaking { 45 } else { 2 }))
    }
    fn complete(&mut self) {
        if self.speaking {
            self.answered = (self.started || self.signature.is_some()) && self.expected.is_some();
            self.expected = None;
            self.speaking = false;
        }
    }
}
// Match the complete listener turn only while a story is suspended.
fn transcribe(command: &mut String, input: &Value) -> Option<String> {
    let fragment = input["text"].as_str().unwrap_or("").trim();
    if !fragment.is_empty() {
        if command.len() + fragment.len() >= 512 {
            command.clear();
            command.push('?');
        } else {
            if !command.is_empty() {
                command.push(' ')
            }
            command.push_str(fragment);
        }
    }
    (input["finished"] == true).then(|| std::mem::take(command))
}
fn resume_request(text: &str) -> bool {
    let normalized = text.to_lowercase().replace(['.', ',', '!', '।', '…'], " ");
    let words = normalized.split_whitespace().collect::<Vec<_>>().join(" ");
    let phrase = words
        .trim_start_matches("okay ")
        .trim_start_matches("ok ")
        .trim_start_matches("please ")
        .trim_start_matches("now ")
        .trim_start_matches("अब ");
    if let Some(rest) = phrase
        .strip_prefix("resume")
        .or_else(|| phrase.strip_prefix("continue"))
    {
        let mut rest = rest;
        for options in [
            &[
                " the same story",
                " my story",
                " the story",
                " narrating",
                " narration",
                " करो",
                " karo",
            ][..],
            &[" in hindi", " in english", " in hinglish"],
            &[
                " from where we stopped",
                " from where we left off",
                " from there",
                " from the next unfinished part",
            ],
            &[" in hindi", " in english", " in hinglish"],
            &[" please"],
        ] {
            if let Some(tail) = options.iter().find_map(|p| rest.strip_prefix(p)) {
                rest = tail;
            }
        }
        return rest.is_empty();
    }
    matches!(
        phrase,
        "आगे सुनाओ"
            | "आगे सुनाइए"
            | "कहानी आगे सुनाओ"
            | "कहानी जारी रखो"
            | "आगे बताओ"
            | "कहानी चालू करो"
            | "फिर से आगे सुनाओ"
            | "हाँ अच्छा आगे सुनाओ"
            | "हां अच्छा आगे सुनाओ"
            | "जहाँ रुके थे वहीं से continue करो"
            | "जहां रुके थे वहीं से continue करो"
            | "जहाँ रुके थे वहीं से आगे सुनाओ"
            | "वहीं से आगे सुनाओ"
            | "aage sunao"
            | "continue karo"
    )
}
#[derive(Default)]
struct Replay {
    // Keep ownership until the browser drains the final packet. A server
    // write is not a playback acknowledgement.
    through: Option<i64>,
    end_seq: Option<u64>,
    prefix: bool,
    section: i64,
    offset: usize,
    chunk: Vec<u8>,
    // Owned by this replay so a pause or seek drops the pending result.
    fitting: Option<tokio::task::JoinHandle<Vec<u8>>>,
    due: Option<Instant>,
    allow_unverified: bool,
    ratio: f64,
}
impl Story {
    async fn replay(
        &mut self,
        d: &SqlitePool,
        out: &Out,
        section: i64,
        offset: i64,
        accepted: bool,
    ) -> anyhow::Result<bool> {
        let Some((voice,ok,ratio,available))=sqlx::query_as::<_,(Option<String>,bool,f64,bool)>("SELECT voice,verified,ratio,pcm IS NOT NULL FROM parts JOIN jobs ON job=id WHERE job=? AND n=? AND status!='cancelled'").bind(&self.id).bind(section).fetch_optional(d).await? else{return Ok(false)};
        if !available || voice.as_deref() != Some(self.model.as_str()) {
            return Ok(false);
        }
        if !accepted && !ok {
            send(
                out,
                json!({"notice":"Transcript mismatch. Accept an unverified replay?","accept":self.id}),
            )?;
            return Ok(true);
        }
        let mut starts = Vec::new();
        let mut duration = 0.;
        let through = if self.continuous {
            let samples: Vec<i64> =
                sqlx::query_scalar("SELECT samples FROM parts WHERE job=? ORDER BY n")
                    .bind(&self.id)
                    .fetch_all(d)
                    .await?;
            if section + 1 == samples.len() as i64
                && samples
                    .last()
                    .is_some_and(|n| offset >= timing::fitted_samples(*n as usize, ratio) as i64)
            {
                self.n = samples.len() as i64;
                send(
                    out,
                    json!({"job":self.id,"flush":true,"gen":self.generation,"state":"Listening","preparing":false,"storyEnded":true,"notice":"You reached the end. Ask for the first chapter to listen again."}),
                )?;
                return Ok(true);
            }
            for len in &samples {
                starts.push(duration);
                duration += timing::fitted_samples(*len as usize, ratio) as f64 / 24000.;
            }
            Some(samples.len() as i64)
        } else {
            None
        };
        self.generation += 1;
        self.replay = Some(Replay {
            through,
            section,
            offset: offset.max(0) as usize,
            allow_unverified: accepted,
            ratio,
            ..Default::default()
        });
        send(
            out,
            json!({"state":"Preparing","flush":true,"working":false,"job":self.id,"gen":self.generation,"base":offset,"accept":"","continuous":self.continuous,"starts":starts,"durationSeconds":duration,"recordingSection":null,"voice":self.model,"ratio":ratio}),
        )?;
        Ok(true)
    }
    async fn pump(&mut self, d: &SqlitePool, out: &Out) -> anyhow::Result<()> {
        let Some(r) = self.replay.as_mut() else {
            return Ok(());
        };
        if r.end_seq.is_some() || r.due.is_some_and(|x| x > Instant::now()) {
            return Ok(());
        }
        if let Some(task) = r.fitting.take() {
            // Awaiting a busy worker inside the session select loop starves
            // microphone input and pause commands during tempo correction.
            if !task.is_finished() {
                r.fitting = Some(task);
                return Ok(());
            }
            r.chunk = task.await?;
            self.generation += 1;
        } else if r.chunk.is_empty() {
            let part=sqlx::query_as::<_,(Vec<u8>,bool)>("SELECT pcm,verified FROM parts JOIN jobs ON job=id WHERE job=? AND n=? AND voice=? AND pcm IS NOT NULL AND status!='cancelled'").bind(&self.id).bind(r.section).bind(&self.model).fetch_optional(d).await?;
            if let Some((pcm, ok)) = part
                && (ok || r.allow_unverified)
            {
                let ratio = r.ratio;
                let samples = pcm.len() / 2;
                if timing::fitted_samples(samples, ratio) != samples {
                    r.fitting = Some(tokio::task::spawn_blocking(move || timing::fit(pcm, ratio)));
                    return Ok(());
                }
                r.chunk = pcm;
                self.generation += 1;
            } else {
                self.n = r.section;
                self.replay = None;
                if self.active_reading() {
                    return Ok(());
                }
                send(
                    out,
                    json!({"turnEnd":true,"notice":"Saved audio ends here."}),
                )?;
                return Ok(());
            }
        }
        let start = (r.offset * 2).min(r.chunk.len());
        let end = (start + 14400).min(r.chunk.len());
        if end > start {
            self.seq += 1;
            let mut packet = json!({"pcm":B64.encode(&r.chunk[start..end]),"gen":self.generation,"seq":self.seq,"job":self.id,"section":r.section,"cached":true, "continuous":r.through.is_some()});
            if start == 0 || r.through.is_some() {
                packet["base"] = json!(start / 2);
            }
            send(out, packet)?;
            // Give the provider time to begin the uncached suffix while the
            // worklet plays the last buffered words. Keep replay interruptible.
            let lead = if r.through.is_some() {
                // The measured recording is local. Absorb provider reconnects
                // and section loading without filling the worklet indefinitely.
                20000
            } else if r.prefix || self.waiting.is_some() || self.direct_reading {
                1800
            } else {
                600
            };
            r.due = Some(
                r.due
                    .unwrap_or_else(|| Instant::now() - Duration::from_millis(lead))
                    + Duration::from_secs_f64((end - start) as f64 / 48000.),
            );
        }
        if end == r.chunk.len() {
            if r.prefix {
                self.n = r.section;
                self.replay = None;
                if self.suffix.as_deref() == Some("") {
                    self.script =
                        sqlx::query_scalar("SELECT script FROM parts WHERE job=? AND n=?")
                            .bind(&self.id)
                            .bind(self.n)
                            .fetch_one(d)
                            .await?;
                    self.finish(d, out).await?;
                    self.generation += 1;
                }
                return Ok(());
            }
            r.chunk.clear();
            r.offset = 0;
            r.section += 1;
            if r.through == Some(r.section) {
                r.end_seq = Some(self.seq);
                send(
                    out,
                    json!({"endOfStory":self.seq,"job":self.id,"gen":self.generation}),
                )?;
            }
        } else {
            r.offset = end / 2
        }
        Ok(())
    }
    async fn render_complete(&mut self, d: &SqlitePool, out: &Out) -> anyhow::Result<()> {
        let (total,count,bad,minutes):(i64,i64,i64,i64)=sqlx::query_as("SELECT coalesce(sum(samples),0),count(*),coalesce(sum(1-verified),0),minutes FROM parts JOIN jobs ON job=id WHERE id=? AND voice=? AND pcm IS NOT NULL").bind(&self.id).bind(&self.model).fetch_one(d).await?;
        if count < minutes || total == 0 {
            return Ok(());
        }
        let ratio = minutes as f64 * 1440000. / total as f64;
        let fit = if self.continuous {
            timing::continuous_ratio(ratio)
        } else if (0.95..=1.05).contains(&ratio) {
            ratio
        } else {
            1.0
        };
        sqlx::query("UPDATE jobs SET ratio=? WHERE id=?")
            .bind(fit)
            .bind(&self.id)
            .execute(d)
            .await?;
        let duration = total as f64 * fit / 24000.;
        let msg = format!(
            "Measured {:.1}s • target {}s • {} unverified sections",
            duration,
            minutes * 60,
            bad
        );
        if bad > 0 || (!self.continuous && (ratio - fit).abs() > 0.02) {
            self.interrupted = true;
            self.parked = self.waiting.take();
            sqlx::query("UPDATE jobs SET paused=1 WHERE id=?")
                .bind(&self.id)
                .execute(d)
                .await?;
            send(
                out,
                json!({"preparing":false,"state":"Paused","notice":msg,"accept":self.id}),
            )?;
        } else {
            let (n, off) = self.render_start.take().unwrap_or_default();
            self.replay(d, out, n, off, false).await?;
            send(out, json!({"notice":msg}))?
        }
        Ok(())
    }
}
#[cfg(test)]
#[path = "session_tests.rs"]
mod session_tests;

async fn preparation_stage(db: &SqlitePool, id: &str) -> sqlx::Result<String> {
    let Some(row) = sqlx::query(
        "SELECT (SELECT code FROM events WHERE ref=jobs.id AND component IN ('writer','research')
            ORDER BY rowid DESC LIMIT 1) AS phase,
            json_extract(plan,'$.partial.done') AS done,
            json_array_length(plan,'$.partial.arc.movements') AS total,
            json_extract(plan,'$.partial.arc.sourcesUsed') AS consulted,
            json_array_length(plan,'$.sources') AS sources,
            json_extract(plan,'$.reviewed') AS reviewed, minutes
         FROM jobs WHERE id=? AND status='writing'",
    )
    .bind(id)
    .fetch_optional(db)
    .await?
    else {
        return Ok(String::new());
    };
    let phase: Option<&str> = row.try_get("phase")?;
    let done: Option<i64> = row.try_get("done")?;
    let total: Option<i64> = row.try_get("total")?;
    let reviewed: Option<i64> = row.try_get("reviewed")?;
    let minutes: i64 = row.try_get("minutes")?;
    if done == Some(0)
        && matches!(
            phase,
            Some("writing complete manuscript" | "repairing manuscript")
        )
        && let (Some(used), Some(count)) = (
            row.try_get::<Option<i64>, _>("consulted")?,
            row.try_get::<Option<i64>, _>("sources")?,
        )
        && used > 0
        && used < count
    {
        return Ok(format!(
            "Building the timeline · {used} of {count} sources checked"
        ));
    }
    Ok(match phase {
        Some("reviewing complete manuscript") if reviewed.is_some_and(|n| n > 0 && n < minutes) => {
            format!(
                "Checking sources · {} of {minutes} passages verified",
                reviewed.unwrap()
            )
        }
        Some("reviewing complete manuscript") => {
            "Checking the full story for continuity and evidence…".into()
        }
        Some("restoring source details") => {
            "Checking for missing events in the source text…".into()
        }
        Some("developing short manuscript") => {
            "Expanding the story to fit the requested duration…".into()
        }
        Some("writing complete manuscript" | "repairing manuscript") => match (done, total) {
            (Some(n), Some(t)) if t > 0 => format!("Writing the story · {n} of {t} scenes drafted"),
            _ if phase == Some("repairing manuscript") => {
                "Revising the draft before narration…".into()
            }
            _ => "Writing the complete story…".into(),
        },
        Some("checking story sources" | "broad search" | "semantic search") => {
            "Finding sources for the story…".into()
        }
        Some("open sources" | "follow links" | "seeking detailed account") => {
            "Reading the sources…".into()
        }
        Some("resuming source review") => "Resuming checks on the saved sources…".into(),
        Some("checking source coverage" | "pages ready for review") => {
            "Checking the events and ending against the sources…".into()
        }
        _ => String::new(),
    })
}
