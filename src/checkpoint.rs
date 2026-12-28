use super::*;

// Only aligned assistant output with a device playback observation is eligible.
// A seek into a later chapter does not imply that earlier chapters played.
pub(super) async fn heard(db: &SqlitePool, id: &str, section: i64) -> anyhow::Result<Value> {
    let rows=sqlx::query("SELECT n,script,evidence,heard,heard_from,samples,verified,alignment,ratio,jobs.section,jobs.offset FROM parts JOIN jobs ON jobs.id=parts.job WHERE job=? AND n<=? AND heard>0 ORDER BY (n=0) DESC,n DESC LIMIT 6").bind(id).bind(section).fetch_all(db).await?;
    let mut context = Vec::new();
    let mut rows = rows;
    rows.sort_by_key(|row| row.get::<i64, _>("n"));
    for row in rows {
        let n: i64 = row.get("n");
        let samples: i64 = row.get("samples");
        let ratio = row.get::<f64, _>("ratio").max(0.1);
        let start = (row.get::<i64, _>("heard_from") as f64 / ratio) as usize;
        let mut heard = row.get::<i64, _>("heard");
        if n == row.get::<i64, _>("section") && n == section {
            heard = heard.min(row.get::<i64, _>("offset"));
        }
        let at = (heard as f64 / ratio) as usize;
        let script: &str = row.get("script");
        let complete = row.get::<bool, _>("verified")
            && samples > 0
            && at + 2400 >= samples as usize
            && n < section;
        let marks: Vec<(usize, usize)> = row
            .get::<Option<&str>, _>("alignment")
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default();
        let count = if complete {
            usize::MAX
        } else {
            marks
                .iter()
                .rev()
                .find(|(sample, _)| *sample + 2400 <= at)
                .map_or(0, |x| x.1)
        };
        let skip = if start == 0 {
            0
        } else {
            // Ignore a word straddling the seek and any uncertain partial prefix.
            let Some((_, words)) = marks.iter().find(|(sample, _)| *sample >= start) else {
                continue;
            };
            *words
        };
        if count <= skip {
            continue;
        }
        let spoken = script
            .split_whitespace()
            .take(count)
            .skip(skip)
            .collect::<Vec<_>>()
            .join(" ");
        let mut claims = vec![];
        if complete
            && start == 0
            && let Some(notes) = row
                .get::<Option<&str>, _>("evidence")
                .and_then(|s| serde_json::from_str::<Value>(s).ok())
        {
            for claim in notes["claims"].as_array().into_iter().flatten().take(12) {
                claims.push(json!({"claim":claim["claim"],"locator":claim["locator"],"sourceId":claim["sourceId"]}));
            }
        }
        context.push(json!({"section":n+1,"spoken":spoken,"references":claims}));
    }
    Ok(Value::Array(context))
}

// Only assistant output is stored. Never use the input transcript for alignment.
impl Story {
    pub(super) async fn checkpoint(&self, db: &SqlitePool) -> anyhow::Result<()> {
        let (bytes, chars) = self.safe_prefix();
        if self.render_first()
            || bytes == 0
            || chars == 0
            || self.script.is_empty()
            || self.pcm.is_empty()
            || self.words.is_empty()
        {
            return Ok(());
        }

        sqlx::query("UPDATE parts SET prefix_pcm=?, prefix_words=?, prefix_voice=?,alignment=?,prefix_rest=? WHERE job=? AND n=? AND EXISTS (SELECT 1 FROM jobs WHERE id=job AND status!='cancelled')")
            .bind(&self.pcm[..bytes]).bind(&self.words[..chars]).bind(&self.model).bind(serde_json::to_string(&self.marks.iter().filter(|(at,_)|*at<=bytes/2).collect::<Vec<_>>())?).bind(self.pending_suffix()).bind(&self.id).bind(self.n).execute(db).await?;
        Ok(())
    }

    pub(super) async fn restore_prefix(
        &mut self,
        db: &SqlitePool,
        out: &Out,
        offset: i64,
    ) -> anyhow::Result<bool> {
        if self.render_first() || offset < 0 {
            return Ok(false);
        }
        let row=sqlx::query("SELECT script,prefix_pcm,prefix_words,alignment,prefix_rest FROM parts WHERE job=? AND n=? AND prefix_voice=? AND prefix_pcm IS NOT NULL")
            .bind(&self.id).bind(self.n).bind(&self.model).fetch_optional(db).await?;
        let Some(row) = row else { return Ok(false) };
        let pcm: Vec<u8> = row.get("prefix_pcm");
        let words: String = row.get("prefix_words");
        let script: &str = row.get("script");
        let start = (offset as usize).saturating_mul(2);
        if start > pcm.len() {
            return Ok(false);
        }
        let rest = row.get::<Option<String>, _>("prefix_rest").filter(|rest| {
            script
                .split_whitespace()
                .rev()
                .take(rest.split_whitespace().count())
                .eq(rest.split_whitespace().rev())
        });
        let Some(rest) = rest.or_else(|| timing::continuation(script, &words)) else {
            return Ok(false);
        };
        send(
            out,
            json!({"flush":true,"gen":self.generation,"base":offset,"job":self.id,"notice":"Resuming from saved audio. Word alignment is approximate.","state":"Preparing","working":false}),
        )?;
        // A fast provider can be many seconds ahead. Pace long leads through
        // the normal replay pump. Never move the heard cursor to the write head.
        if pcm.len() - start > 48000 * 2 || rest.is_empty() {
            self.replay = Some(Replay {
                section: self.n,
                offset: offset as usize,
                chunk: pcm.clone(),
                prefix: true,
                ..Default::default()
            });
        } else {
            for chunk in pcm[start..].chunks(14400) {
                self.seq += 1;
                send(
                    out,
                    json!({"pcm":B64.encode(chunk),"seq":self.seq,"gen":self.generation,"job":self.id,"section":self.n,"cached":true}),
                )?;
            }
        }
        self.marks = row
            .get::<Option<&str>, _>("alignment")
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default();
        self.words = words;
        self.words.push(' ');
        self.pcm = pcm;
        self.suffix = Some(rest);
        Ok(true)
    }
}
