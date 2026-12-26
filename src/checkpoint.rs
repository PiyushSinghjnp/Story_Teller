use super::*;

// Only assistant output is stored. Never use the input transcript for alignment.
impl Story {
    pub(super) async fn checkpoint(&self, db: &SqlitePool) -> anyhow::Result<()> {
        if self.precise || self.script.is_empty() || self.pcm.is_empty() || self.words.is_empty() {
            return Ok(());
        }
        if timing::remaining(&self.script, &self.words).is_none() {
            return Ok(());
        }
        sqlx::query("UPDATE parts SET prefix_pcm=?, prefix_words=?, prefix_voice=? WHERE job=? AND n=? AND EXISTS (SELECT 1 FROM jobs WHERE id=job AND status!='cancelled')")
            .bind(&self.pcm).bind(&self.words).bind(&self.model).bind(&self.id).bind(self.n).execute(db).await?;
        Ok(())
    }

    pub(super) async fn restore_prefix(
        &mut self,
        db: &SqlitePool,
        out: &Out,
        offset: i64,
    ) -> anyhow::Result<bool> {
        if self.precise || offset <= 0 {
            return Ok(false);
        }
        let row=sqlx::query("SELECT script,prefix_pcm,prefix_words FROM parts WHERE job=? AND n=? AND prefix_voice=? AND prefix_pcm IS NOT NULL")
            .bind(&self.id).bind(self.n).bind(&self.model).fetch_optional(db).await?;
        let Some(row) = row else { return Ok(false) };
        let pcm: Vec<u8> = row.get("prefix_pcm");
        let words: String = row.get("prefix_words");
        let Some(rest) = timing::remaining(row.get("script"), &words) else {
            return Ok(false);
        };
        let start = (offset as usize).saturating_mul(2);
        if start > pcm.len() || pcm.len() - start > 48000 * 6 {
            return Ok(false);
        }
        send(
            out,
            json!({"flush":true,"gen":self.generation,"base":offset,"job":self.id,"notice":"Resuming from saved audio. Word alignment is approximate.","state":"Preparing","working":false}),
        )?;
        for chunk in pcm[start..].chunks(14400) {
            self.seq += 1;
            send(
                out,
                json!({"pcm":B64.encode(chunk),"seq":self.seq,"gen":self.generation,"job":self.id,"section":self.n,"cached":true}),
            )?;
        }
        self.words = words;
        self.words.push(' ');
        self.pcm = pcm;
        self.suffix = Some(rest);
        Ok(true)
    }
}
