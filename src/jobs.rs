use crate::*;
pub async fn enqueue(d: &SqlitePool, nonce: &str, args: &Value) -> Result<String, String> {
    let request = args["request"]
        .as_str()
        .filter(|s| !s.is_empty() && s.len() < 6000)
        .ok_or("Missing story request")?;
    let min = args["minutes"]
        .as_i64()
        .filter(|n| (1..=120).contains(n))
        .ok_or("Choose 1–120 minutes")?;
    let fiction = args["fiction"].as_bool().ok_or("Specify fiction")?;
    let row = sqlx::query("SELECT * FROM prefs")
        .fetch_one(d)
        .await
        .map_err(|_| "Storage")?;
    let model: &str = row.get("writer");
    if model.is_empty() || min > row.get("limit_min") {
        return Err("Select writer or check duration limit".into());
    }
    let id = uid();
    let language = match args["language"].as_str() {
        Some(x @ ("Hindi" | "English" | "Hinglish")) => x,
        _ if request
            .chars()
            .any(|c| ('\u{0900}'..='\u{097f}').contains(&c)) =>
        {
            "Hindi"
        }
        _ => "Auto",
    };
    let style = row.get::<&str, _>("style");
    let wpm = timing::initial(
        language,
        style,
        args["pace"].as_str().unwrap_or("natural"),
        min,
    );
    let s = format!("{style} • {request}");
    sqlx::query_scalar("INSERT INTO jobs(id,nonce,request,minutes,fiction,writer,precise,language,wpm) VALUES(?,?,?,?,?,?,?,?,?) ON CONFLICT(nonce) DO UPDATE SET nonce=excluded.nonce RETURNING id").bind(id).bind(nonce).bind(s).bind(min).bind(fiction).bind(model).bind(row.get::<bool,_>("precise")).bind(language).bind(wpm).fetch_one(d).await.map_err(|_|"Storage".into())
}
pub async fn worker(a: App) {
    loop {
        let owner = uid();
        if let Ok(Some(r)) = claim(&a.db, &owner).await {
            let id: &str = r.get("id");
            let mut interval = tokio::time::interval(Duration::from_millis(750));
            let task = write(&a, &r);
            tokio::pin!(task);
            loop {
                tokio::select! {
                _=interval.tick()=>{
                if !sqlx::query("UPDATE jobs SET lease=unixepoch()+120 WHERE id=? AND owner=? AND status='writing'").bind(id).bind(&owner).execute(&a.db).await.is_ok_and(|r|r.rows_affected()==1){break}
                }
                result=&mut task=>{
                let msg=result.err().map(|e|if e.is::<sqlx::Error>(){"Storage error".into()}else{e.to_string()});
                let state=if msg.is_none(){"ready"}else{"failed"};
                let _=sqlx::query("UPDATE jobs SET status=?,error=? WHERE id=? AND owner=? AND status='writing'").bind(state).bind(&msg).bind(id).bind(&owner).execute(&a.db).await;
                event(&a.db,"writer",msg.as_deref().unwrap_or("complete"),r.get("writer"),id).await;break
                }}
            }
        } else {
            tokio::time::sleep(Duration::from_millis(350)).await
        }
    }
}
async fn write(a: &App, r: &sqlx::sqlite::SqliteRow) -> anyhow::Result<()> {
    let d = &a.db;
    let c = &a.c;
    let id: &str = r.get("id");
    let m: &str = r.get("writer");
    let request: &str = r.get("request");
    let minutes: i64 = r.get("minutes");
    let language: &str = r.get("language");
    let base: i64 = r.get("wpm");
    let k = secret("nvidia", None).await.map_err(anyhow::Error::msg)?;
    anyhow::ensure!(!k.is_empty(), "NVIDIA key missing");
    let plan: Value = if let Some(x) = r.get::<Option<String>, _>("plan") {
        serde_json::from_str(&x)?
    } else {
        let sources = if r.get::<bool, _>("fiction") {
            json!([])
        } else {
            let sources = delegate::search(c, &k, m, request, "story", Some(minutes))
                .await
                .map_err(anyhow::Error::msg)?;
            event(d, "research", "retrieved", m, id).await;
            sources
        };
        let fiction = r.get::<bool, _>("fiction");
        let mut p=structured(c,&k,m,
            "Plan a concise, chronological spoken story. Output JSON with beginning (string), events (array of strings), ending (string), characters (object), openingEvidence and outcomeEvidence (strings). For factual stories first select two short verbatim snippets of 4-12 words from sources[].evidence in their original language as openingEvidence and outcomeEvidence, supporting the setup and outcome respectively. Write the narrative outline in the requested language. Focus on a supported arc within the word budget. Omit unsupported details and distinguish traditions. If the requested topic or specific source is unsupported, return an empty object. For fiction invent an original plot and leave both evidence strings empty. No verbatim readings.",
            json!({"request":request,"fiction":fiction,"minutes":minutes,"language":language,"targetWpm":base,"wordBudget":base*minutes,"sources":sources})).await.map_err(anyhow::Error::msg)?;
        anyhow::ensure!(
            fiction || grounded(&p, &sources),
            "Insufficient source evidence. Narrow the request."
        );
        anyhow::ensure!(
            ["ending", "beginning"]
                .iter()
                .all(|key| p[*key].as_str().is_some_and(|s| !s.trim().is_empty()))
                && p["events"].as_array().is_some_and(|a| !a.is_empty()),
            "Writer returned an incomplete outline."
        );
        p["sources"] = sources;
        sqlx::query("UPDATE jobs SET plan=? WHERE id=?")
            .bind(p.to_string())
            .bind(id)
            .execute(d)
            .await?;
        p
    };
    let mut memory = r.get::<Option<String>, _>("memory").unwrap_or_default();
    let mut previous = sqlx::query_scalar::<_, String>(
        "SELECT script FROM parts WHERE job=? ORDER BY n DESC LIMIT 1",
    )
    .bind(id)
    .fetch_optional(d)
    .await?
    .unwrap_or_default();
    let start: i64 = sqlx::query_scalar("SELECT count(*) FROM parts WHERE job=?")
        .bind(id)
        .fetch_one(d)
        .await?;
    for n in start..minutes {
        let measured: Vec<(String, i64)> =
            sqlx::query_as("SELECT script,samples FROM parts WHERE job=? ORDER BY n")
                .bind(id)
                .fetch_all(d)
                .await?;
        let (rate, target) = timing::pace(minutes, base, &measured);
        let data = json!({"request":request,"fiction":r.get::<bool,_>("fiction"),"plan":plan,"assignment":assignment(&plan,n,minutes),"memory":memory,"previous":previous,"section":n+1,"total":minutes,"language":language,"targetWpm":rate,"targetWords":target,"final":n+1==minutes});
        let draft = verified_section(c, &k, m, data).await?;
        let script = draft["script"]
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("Missing section"))?;
        memory = draft["memory"].to_string();
        previous = script.to_string();
        let evidence = json!({"sources":plan["sources"],"claims":draft["claims"]});
        let mut tx = d.begin().await?;
        let res =
            sqlx::query("UPDATE jobs SET memory=? WHERE id=? AND owner=? AND status='writing'")
                .bind(&memory)
                .bind(id)
                .bind(r.get::<&str, _>("owner"))
                .execute(&mut *tx)
                .await?;
        anyhow::ensure!(res.rows_affected() == 1, "Lease lost");
        sqlx::query(
            "INSERT INTO parts(job,n,script,evidence,target_words,target_wpm) VALUES(?,?,?,?,?,?)",
        )
        .bind(id)
        .bind(n)
        .bind(script)
        .bind(evidence.to_string())
        .bind(target)
        .bind(rate)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        event(d, "writer", "section ready", m, id).await;
    }
    Ok(())
}

fn grounded(plan: &Value, sources: &Value) -> bool {
    fn normalize(s: &str) -> String {
        s.to_lowercase()
            .split(|c: char| !c.is_alphanumeric() && !('\u{0900}'..='\u{097f}').contains(&c))
            .filter(|w| !w.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }
    let corpus = sources
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| row["evidence"].as_str())
        .map(|s| format!(" {} ", normalize(s)))
        .collect::<Vec<_>>();
    let mut seen = std::collections::HashSet::new();
    ["openingEvidence", "outcomeEvidence"].iter().all(|field| {
        let snippet = normalize(plan[*field].as_str().unwrap_or_default());
        snippet.split_whitespace().count() >= 4
            && corpus.iter().any(|s| s.contains(&format!(" {snippet} ")))
            && seen.insert(snippet)
    })
}

#[test]
fn require_both_source_passages() {
    let sources = json!([{"evidence":"The mission was launched. It landed on the Moon."}]);
    let mut plan = json!({"openingEvidence":"The mission was launched","outcomeEvidence":"it landed on the moon"});
    assert!(grounded(&plan, &sources));
    plan["outcomeEvidence"] = json!("it landed on another planet");
    assert!(!grounded(&plan, &sources));
    plan["outcomeEvidence"] = plan["openingEvidence"].clone();
    assert!(!grounded(&plan, &sources));
    assert!(!grounded(&json!({}), &sources));
}

// Distribute the opening, events and resolution across the requested minutes.
// When an event spans sections, identify the slice to develop without repeating it.
fn assignment(plan: &Value, n: i64, minutes: i64) -> Value {
    let mut beats = vec![&plan["beginning"]];
    beats.extend(plan["events"].as_array().into_iter().flatten());
    beats.push(&plan["ending"]);
    let count = beats.len() as i64;
    if minutes <= count {
        return json!({"beats":beats[(n*count/minutes) as usize..((n+1)*count/minutes) as usize],"part":1,"of":1});
    }
    let index = ((n + 1) * count - 1) / minutes;
    let start = index * minutes / count;
    let end = (index + 1) * minutes / count;
    json!({"beats":[beats[index as usize]],"part":n-start+1,"of":end-start})
}

fn rejection(check: &Value) -> &'static str {
    match check["issue"].as_str() {
        Some("unsupported") => "Draft contains claims without source support",
        Some("repeat") => "Draft repeats prior narration",
        Some("timeline") => "Draft conflicts with the story timeline",
        Some("coverage") => "Draft missed its assigned events",
        Some("ending") => "Draft ending is incomplete or premature",
        _ => "Draft failed verification",
    }
}

async fn verified_section(
    c: &reqwest::Client,
    k: &str,
    m: &str,
    mut data: Value,
) -> anyhow::Result<Value> {
    let previous = data["previous"].as_str().unwrap_or_default().to_owned();
    let target = data["targetWords"].as_i64().unwrap_or_default();
    let mut reason = "Draft failed verification";
    data["suggestedSentences"] = json!((target + 6) / 13);
    for _ in 0..2 {
        let mut draft=match structured(c,k,m,concat!(
            "Write only the assigned narrative beats in the requested language, natural Devanagari for Hindi. ",
            "When the assignment spans several parts, develop only the specified part, continuing directly from previous. ",
            "Use the plan for continuity. Save later events for their sections. Finish the story only when final=true. ",
            "Aim for suggestedSentences sentences averaging 13 words each, within eight percent of targetWords. No greetings, labels, timing directions, filler or recaps. ",
            "For nonfiction, narrate supported events only. Distinguish tradition and dramatic imagery. No invented scripture or quotations. ",
            "If revisionReason exists, address it in a new draft. Use this JSON template with English keys. Use single quotes for any dialogue inside the script. ",
            r#"{"script":"","memory":{"names":[],"pronunciation":[],"relationships":[],"places":[],"timeline":[],"threads":[],"tone":"","ending":""},"claims":[{"claim":"","sourceIndex":0,"kind":"","locator":""}]} "#,
            "Use zero-based source indices. Do not invent locators. For fiction, claims may be empty."),
            data.clone()).await {
            Ok(draft) => draft,
            Err(e) if e=="Writer returned invalid structure" => {
                reason="Writer returned invalid structure";
                data["revisionReason"]=json!("Malformed JSON. Escape quotes and line breaks and use only valid JSON.");
                continue;
            }
            Err(e)=>return Err(anyhow::Error::msg(e)),
        };
        let script = draft["script"].as_str().unwrap_or_default();
        let actual = script.split_whitespace().count() as i64;
        if !draft["memory"].is_object() {
            reason = "Writer omitted continuity memory";
        } else if script.len() <= 30 || script.len() >= 16000 || script.trim() == previous.trim() {
            reason = "Missing or repeated section";
        } else {
            let check=structured(c,k,m,concat!(
                "Verify this one section against its assignment, prior narration and evidence. ",
                "Only the assigned beats are due, and beats split across multiple parts need only progress until their final part. ",
                "Future events, unresolved threads and the ending are not required before their assigned section. ",
                "Judge the ending for completeness only if context.final=true. Reject premature endings, repetition, contradictions, omitted due events and invented citations. ",
                "For nonfiction require evidence for factual claims, allowing clearly conveyed traditional accounts and figurative language. ",
                "When valid but outside ten percent of targetWords, provide a correctedScript near targetWords using the exact wordsToAdd or wordsToRemove count by editing only flexible prose, preserving events, names, language, evidence and ending. ",
                "Return JSON with valid (boolean), issue (one of none, unsupported, repeat, timeline, coverage, ending) and optional correctedScript."),
                json!({"context":data,"draft":draft,"actualWords":actual,"wordsToAdd":(target-actual).max(0),"wordsToRemove":(actual-target).max(0)})).await.map_err(anyhow::Error::msg)?;
            if check["valid"] == true && check["issue"].as_str().is_none_or(|s| s == "none") {
                if let Some(text) = check["correctedScript"].as_str().filter(|text| {
                    (actual - target).abs() * 10 > target
                        && text.len() > 30
                        && text.len() < 16000
                        && text.trim() != previous.trim()
                        && (text.split_whitespace().count() as i64 - target).abs()
                            < (actual - target).abs()
                }) {
                    draft["script"] = json!(text);
                }
                return Ok(draft);
            }
            reason = rejection(&check);
        }
        data["revisionReason"] = json!(reason);
    }
    anyhow::bail!(reason)
}

#[test]
fn each_beat_is_completed_once() {
    let plan = json!({"beginning":"A","events":["B","C","D","E","F","G","H"],"ending":"I"});
    for minutes in 1..=120 {
        let mut finished = Vec::new();
        for n in 0..minutes {
            let a = assignment(&plan, n, minutes);
            assert!(!a["beats"].as_array().unwrap().is_empty());
            if a["part"] == a["of"] {
                finished.extend(a["beats"].as_array().unwrap().clone());
            }
        }
        assert_eq!(
            json!(finished),
            json!(["A", "B", "C", "D", "E", "F", "G", "H", "I"])
        );
    }
}
#[tokio::test]
#[ignore = "Uses the selected NVIDIA provider for a failed test job. Requires explicit job ID and quota consent."]
async fn verify_failed_opening() {
    assert_eq!(std::env::var("KATHA_LIVE_CHECK").as_deref(), Ok("yes"));
    let id = std::env::var("KATHA_TEST_JOB").unwrap();
    let dir = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("Katha");
    let db = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(dir.join("katha.sqlite"))
                .read_only(true),
        )
        .await
        .unwrap();
    let row=sqlx::query("SELECT * FROM jobs WHERE id=? AND status='failed' AND plan IS NOT NULL AND writer=(SELECT writer FROM prefs) AND NOT EXISTS(SELECT 1 FROM parts WHERE job=jobs.id)").bind(id).fetch_one(&db).await.unwrap();
    let model: &str = row.get("writer");
    let plan: Value = serde_json::from_str(row.get("plan")).unwrap();
    let minutes: i64 = row.get("minutes");
    let (rate, target) = timing::pace(minutes, row.get("wpm"), &[]);
    let data = json!({"request":row.get::<&str,_>("request"),"fiction":row.get::<bool,_>("fiction"),"plan":plan,"assignment":assignment(&plan,0,minutes),"memory":"","previous":"","section":1,"total":minutes,"language":row.get::<&str,_>("language"),"targetWpm":rate,"targetWords":target,"final":minutes==1});
    let key = storage::vault(
        dir.join("nvidia.dpapi").to_string_lossy().into_owned(),
        None,
    )
    .await
    .unwrap();
    let c = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let draft = verified_section(&c, &key, model, data).await.unwrap();
    println!(
        "Opening accepted. Target {} words, draft {} words",
        target,
        draft["script"].as_str().unwrap().split_whitespace().count()
    );
}
