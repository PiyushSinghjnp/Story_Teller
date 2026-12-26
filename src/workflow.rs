use crate::*;

#[derive(Clone)]
pub struct Attachment {
    pub text: String,
    pub verbatim: bool,
}
impl Attachment {
    pub fn parse(v: &Value) -> Result<Self, &'static str> {
        let text = v["document"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= 48000 && !s.contains('\0'))
            .ok_or("Attach up to 48 KB of plain text")?;
        let verbatim = v["verbatim"].as_bool().unwrap_or(false);
        if verbatim && v["consent"] != true {
            return Err("Confirm best-effort reading before continuing");
        }
        Ok(Self {
            text: text.into(),
            verbatim,
        })
    }
}

pub fn brief(args: &Value, style: &str, attached: bool) -> Result<Value, String> {
    let mut result = json!({"style":style});
    for (key, max) in [
        ("source", 400),
        ("kind", 32),
        ("style", 150),
        ("audience", 200),
        ("constraints", 900),
        ("pace", 12),
        ("language", 12),
    ] {
        if let Some(value) = args.get(key) {
            let s = value
                .as_str()
                .filter(|s| s.chars().count() <= max)
                .ok_or("Invalid story detail")?
                .trim();
            if s.is_empty() {
                continue;
            }
            let allowed = match key {
                "kind" => matches!(
                    s,
                    "fiction"
                        | "history"
                        | "scripture"
                        | "mythology"
                        | "true"
                        | "retelling"
                        | "summary"
                        | "document"
                ),
                "language" => matches!(s, "Hindi" | "English" | "Hinglish"),
                "pace" => matches!(s, "slow" | "natural" | "brisk"),
                _ => true,
            };
            if !allowed {
                return Err("Unsupported story detail".into());
            }
            result[key] = json!(s);
        }
    }
    if attached {
        result["kind"] = json!("document")
    }
    if result["kind"] == "document" && !attached {
        return Err("Attach the text in Keyboard before asking for a reading.".into());
    }
    Ok(result)
}

// The script of a consented reading never passes through an editor.
pub fn split_text(text: &str, minutes: usize) -> Result<Vec<&str>, String> {
    let starts: Vec<_> = text
        .split_whitespace()
        .map(|word| word.as_ptr() as usize - text.as_ptr() as usize)
        .collect();
    if minutes == 0 || starts.len() < minutes || starts.len() > minutes * 220 {
        return Err(
            "Adjust the duration to fit the supplied reading (up to 220 words per minute).".into(),
        );
    }
    let mut parts = Vec::new();
    let mut start = 0;
    for n in 1..=minutes {
        let target = n * starts.len() / minutes;
        let end = if n == minutes {
            starts.len()
        } else {
            let radius = (starts.len() / minutes / 6).min(20);
            (target.saturating_sub(radius).max(start + 1)
                ..=(target + radius).min(starts.len() - (minutes - n)))
                .filter(|&i| {
                    text[..starts[i]]
                        .trim_end()
                        .ends_with(['.', '।', '!', '?', '॥'])
                })
                .min_by_key(|i| i.abs_diff(target))
                .unwrap_or(target)
        };
        let part = &text[starts[start]..starts.get(end).copied().unwrap_or(text.len())];
        if part.len() >= 16000 {
            return Err("Use more minutes for this reading.".into());
        }
        parts.push(part);
        start = end;
    }
    Ok(parts)
}

pub async fn reading(
    d: &SqlitePool,
    r: &sqlx::sqlite::SqliteRow,
    text: &str,
) -> anyhow::Result<()> {
    let id: &str = r.get("id");
    let parts =
        split_text(text, r.get::<i64, _>("minutes") as usize).map_err(anyhow::Error::msg)?;
    let mut tx = d.begin().await?;
    let guarded = sqlx::query("UPDATE jobs SET plan=? WHERE id=? AND owner=? AND status='writing'")
        .bind(json!({"reading":true,"sections":parts.len()}).to_string())
        .bind(id)
        .bind(r.get::<&str, _>("owner"))
        .execute(&mut *tx)
        .await?;
    anyhow::ensure!(guarded.rows_affected() == 1, "Lease lost");
    for (n, script) in parts.iter().enumerate() {
        let notes = json!({"sources":[{"sourceId":1,"title":"Supplied text","edition":"Best-effort reading","evidence":script}],"claims":[]});
        sqlx::query("INSERT OR IGNORE INTO parts(job,n,script,evidence,target_words,target_wpm) VALUES(?,?,?,?,?,?)").bind(id).bind(n as i64).bind(script).bind(notes.to_string()).bind(script.split_whitespace().count() as i64).bind(r.get::<i64,_>("wpm")).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

// Never accept model-authored URLs or display a locator absent from the page.
pub fn citations(draft: &mut Value, sources: &Value) -> bool {
    let Some(claims) = draft["claims"].as_array_mut() else {
        return false;
    };
    if claims.is_empty() || claims.len() > 64 {
        return false;
    }
    for c in claims {
        let Some(index) = c["sourceIndex"].as_u64() else {
            return false;
        };
        let Some(src) = sources.get(index as usize) else {
            return false;
        };
        let Some(claim) = c["claim"]
            .as_str()
            .filter(|s| !s.trim().is_empty() && s.len() <= 2600)
        else {
            return false;
        };
        let locator = c["locator"]
            .as_str()
            .filter(|s| {
                !s.is_empty()
                    && s.len() <= 240
                    && ["title", "edition", "evidence"]
                        .iter()
                        .any(|k| src[*k].as_str().is_some_and(|v| v.contains(s)))
            })
            .unwrap_or_default();
        let passage = c["passage"].as_str().filter(|p| {
            src["evidence"].as_str().is_some_and(|s| {
                s.split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .contains(p)
            })
        });
        *c = json!({"passage":passage,"claim":claim,"sourceIndex":index,"sourceId":src["sourceId"],"kind":c["kind"].as_str().unwrap_or("account"),"locator":locator});
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn supplied_reading() {
        let mut a = json!({"document":"पहला वाक्य। दूसरा वाक्य। तीसरा वाक्य।","verbatim":true});
        assert!(Attachment::parse(&a).is_err());
        a["consent"] = json!(true);
        let doc = Attachment::parse(&a).unwrap();
        assert_eq!(split_text(&doc.text, 3).unwrap().concat(), doc.text);
        assert!(split_text(&doc.text, 20).is_err());
        assert!(brief(&json!({"kind":"document"}), "test", false).is_err());
    }
    #[test]
    fn real_locators_only() {
        let mut draft = json!({"claims":[{"claim":"event","sourceIndex":0,"locator":"invented"}]});
        let sources = json!([{"title":"Chapter 2","sourceId":7}]);
        assert!(citations(&mut draft, &sources));
        assert_eq!(draft["claims"][0]["locator"], "");
        assert_eq!(draft["claims"][0]["sourceId"], 7);
        draft["claims"][0]["sourceIndex"] = json!(1);
        assert!(!citations(&mut draft, &sources));
    }
}
