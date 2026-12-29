//! One short Live reading at a time. All offsets refer to the containing
//! section, even across retries, provider turns and changes of packet size.
use super::*;

#[derive(Default)]
pub(super) struct Reading {
    passage: String,
    rest: String,
    bytes: usize,
    text: usize,
    marks: usize,
    sent: usize,
    opened: bool,
    examined: usize,
    aligned: usize,
    audio_limit: usize,
    remaining: Option<String>,
}

// Prefer whole spoken sentences. Keep the original Unicode string intact.
fn split(text: &str, limit: usize) -> (&str, &str) {
    let mut boundary = None;
    for (i, word) in text.split_whitespace().enumerate() {
        let start = word.as_ptr() as usize - text.as_ptr() as usize;
        if i == limit {
            return text.split_at(boundary.unwrap_or(start));
        }
        if i >= limit / 2
            && word
                .trim_end_matches(['”', '"', '’'])
                .ends_with(['।', '॥', '.', '?', '!'])
        {
            boundary = Some(start + word.len());
        }
    }
    (text, "")
}

fn starts_with_script(expected: &str, actual: &str) -> bool {
    fn normalize(s: &str) -> String {
        s.chars()
            .take(160)
            .filter(|c| c.is_alphanumeric() || ('\u{0900}'..='\u{0963}').contains(c))
            .flat_map(char::to_lowercase)
            .collect()
    }
    let first = normalize(expected);
    let heard = normalize(actual);
    if heard.is_empty() {
        return false;
    }
    let common = first
        .chars()
        .zip(heard.chars())
        .take_while(|(x, y)| x == y)
        .count();
    if common >= 7 || common == first.chars().count() {
        return true;
    }
    // Allow an ASR substitution in one opening word.
    let a: Vec<_> = expected.split_whitespace().take(5).collect();
    let b: Vec<_> = actual.split_whitespace().take(5).collect();
    a.iter()
        .zip(b)
        .filter(|(x, y)| normalize(x) == normalize(y))
        .count()
        >= 3
}
impl Story {
    pub(super) fn prepare_reading(&mut self) -> Value {
        if self.suffix.is_none() {
            self.words.clear();
            self.marks.clear();
            self.pcm.clear();
        }
        let pending = self.suffix.as_deref().unwrap_or(&self.script).trim();
        let recovering = self.retry > 0 || self.delivery_retry;
        let (passage, rest) = split(pending, if recovering { 32 } else { 66 });
        self.reading = Some(Reading {
            passage: passage.trim().into(),
            rest: rest.trim().into(),
            bytes: self.pcm.len(),
            text: self.words.len(),
            marks: self.marks.len(),
            sent: self.pcm.len(),
            opened: passage.split_whitespace().count() < 3,
            examined: self.words.len(),
            aligned: self.words.len(),
            audio_limit: self.pcm.len() + 14400,
            remaining: None,
        });
        self.sent_at = Some(Instant::now());
        json!({"script":passage.trim(),"section":self.n+1,"fromSample":self.pcm.len()/2,
            "retryReading":recovering, "sectionEnd":rest.trim().is_empty(),
            "instruction":"Narrate the supplied script now, exactly once. Begin with its first word. No acknowledgement, recap or explanation."})
    }
    pub(super) fn has_more(&self) -> bool {
        self.reading.as_ref().is_some_and(|r| !r.rest.is_empty())
    }
    pub(super) fn release(&mut self, out: &Out, ms: u128) -> anyhow::Result<()> {
        if self.render_first() {
            return Ok(());
        }
        let Some(r) = self.reading.as_mut() else {
            return Ok(());
        };
        // Authorize only a bounded lead beyond the most recent aligned
        // transcript. Stop releasing immediately on a jump to another line.
        if r.examined != self.words.len() {
            r.examined = self.words.len();
            let spoken = &self.words[r.text..];
            if (r.opened || starts_with_script(&r.passage, spoken))
                && let Some(rest) = timing::continuation(&r.passage, spoken)
            {
                // Avoid leaving only the last word of a sentence for a retry.
                // The provider often drops an isolated auxiliary at the start.
                if !rest.is_empty()
                    && rest
                        .split_whitespace()
                        .next()
                        .is_some_and(|word| word.ends_with(['।', '!', '?', '.']))
                    && rest.split_whitespace().count() > 1
                {
                    return Ok(());
                }
                r.opened = true;
                r.aligned = r.examined;
                r.audio_limit = self.pcm.len() + 14400;
                r.remaining = Some(rest);
            }
        }
        if !r.opened || r.examined != r.aligned {
            return Ok(());
        }
        let limit = self.pcm.len().min(r.audio_limit);
        self.emit_pending(out, ms, limit)
    }
    fn emit_pending(&mut self, out: &Out, ms: u128, limit: usize) -> anyhow::Result<()> {
        let r = self.reading.as_mut().unwrap();
        // Keep the full section for verification and future replay.
        // Skipping samples is not playback. Advance sent only after a packet
        // reaches the outbound queue so an inaudible mismatch can roll back.
        let mut start = r.sent.max(self.seek_samples.saturating_mul(2)).min(limit);
        for bytes in self.pcm[start..limit].chunks(14400) {
            self.seq += 1;
            send(
                out,
                json!({"pcm":B64.encode(bytes),"seq":self.seq,"gen":self.generation,"ms":ms,"job":self.id,"section":self.n,"base":start/2}),
            )?;
            start += bytes.len();
            r.sent = start;
        }
        Ok(())
    }
    pub(super) fn wrong_opening(&self) -> bool {
        self.reading.as_ref().is_some_and(|r| {
            r.sent == r.bytes
                && r.aligned == r.text
                && self.pcm.len() >= r.bytes + 96000
                && self.words[r.text..].split_whitespace().take(7).count() == 7
                && !starts_with_script(&r.passage, &self.words[r.text..])
        })
    }
    pub(super) fn pending_suffix(&self) -> Option<String> {
        if let Some(r) = &self.reading {
            let rest = r.remaining.as_deref()?;
            return Some(format!("{rest} {}", r.rest).trim().to_owned());
        }
        self.suffix.clone()
    }
    pub(super) fn safe_prefix(&self) -> (usize, usize) {
        self.reading
            .as_ref()
            .map_or((self.pcm.len(), self.words.len()), |r| (r.sent, r.aligned))
    }
    pub(super) fn rollback_pending(&mut self) {
        if let Some(r) = self.reading.take() {
            self.words.truncate(r.text);
            self.marks.truncate(r.marks);
            self.pcm.truncate(r.bytes);
        }
    }
    pub(super) async fn reject_reading(
        &mut self,
        db: &SqlitePool,
        out: &Out,
    ) -> anyhow::Result<()> {
        self.sent_at = None;
        self.last_audio = None;
        self.rollback_pending();
        self.script.clear();
        if self.retry < 2 {
            self.refresh_tool = true;
            self.retry += 1;
            event(
                db,
                "audio",
                "rejected unrelated reading",
                &self.model,
                &self.id,
            )
            .await;
            send(
                out,
                json!({"preparing":true,"notice":"Recovering narration…"}),
            )?;
        } else if self.can_resume && !self.reconnect_tried {
            self.reconnect_tried = true;
            event(
                db,
                "story",
                "recover rejected stream",
                &self.model,
                &self.id,
            )
            .await;
            anyhow::bail!("Disconnected")
        } else {
            self.pause_recovery(db, out).await?;
        }
        Ok(())
    }
    // Consume only output correlated to this passage. Never resend audio
    // already released to the browser. Final verification covers all spans.
    pub(super) async fn advance_reading(
        &mut self,
        db: &SqlitePool,
        out: &Out,
    ) -> anyhow::Result<bool> {
        let Some(mut r) = self.reading.take() else {
            return Ok(false);
        };
        // Precise mode verifies the complete section before any playback.
        let silent = self.pcm.len() == r.bytes;
        if self.precise && !silent && r.rest.is_empty() {
            return Ok(false);
        }
        let matched = timing::matches(&r.passage, &self.words[r.text..]);
        let mut tail = if matched {
            None
        } else if self.continuous {
            // A four-word streaming anchor cannot certify a recording.
            // Keep a partial take only if its entire prefix matches.
            timing::remaining(&r.passage, &self.words[r.text..])
        } else {
            timing::continuation(&r.passage, &self.words[r.text..])
        };
        let released = r.sent > r.bytes;
        if released && !matched && tail.is_none() && r.remaining.is_some() {
            // The provider deviated *after* a correct prefix. Keep that
            // prefix and discard only audio never sent to the browser.
            self.pcm.truncate(r.sent);
            self.words.truncate(r.aligned);
            self.marks.retain(|(at, _)| *at <= r.sent / 2);
            tail = r.remaining.take();
            event(
                db,
                "audio",
                "withheld divergent tail",
                &self.model,
                &self.id,
            )
            .await;
        }
        if silent || (!released && !matched && tail.is_none()) {
            self.reading = Some(r);
            self.reject_reading(db, out).await?;
            return Ok(true);
        }
        if !self.render_first() && r.sent < self.pcm.len() {
            r.opened = true;
            self.reading = Some(r);
            self.emit_pending(out, 0, self.pcm.len())?;
            r = self.reading.take().unwrap();
        }
        let mut next = r.rest;
        if let Some(missing) = tail.filter(|s| !s.is_empty()) {
            // A shorter suffix is forward progress. Count only attempts
            // with zero progress against the recovery limit.
            self.retry = 1;
            next = format!("{missing} {next}").trim().into();
        } else {
            self.retry = 0;
        }
        if next.is_empty() {
            return Ok(false);
        }
        self.words.push(' ');
        self.suffix = Some(next);
        self.checkpoint(db).await?;
        self.script.clear();
        Ok(true)
    }
    pub(super) async fn pause_recovery(
        &mut self,
        db: &SqlitePool,
        out: &Out,
    ) -> anyhow::Result<()> {
        self.interrupted = true;
        self.direct_reading = false;
        self.parked = self.waiting.take();
        self.script.clear();
        sqlx::query("UPDATE jobs SET paused=1 WHERE id=? AND status!='cancelled'")
            .bind(&self.id)
            .execute(db)
            .await?;
        event(
            db,
            "audio",
            "reading recovery exhausted",
            &self.model,
            &self.id,
        )
        .await;
        send(
            out,
            json!({"preparing":false,"state":"Paused","notice":"Couldn't safely continue this passage. Progress saved. Ask to resume."}),
        )
    }
}
