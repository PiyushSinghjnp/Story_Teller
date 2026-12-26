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
        let data = json!({"request":request,"plan":plan,"memory":memory,"previous":previous,"section":n+1,"total":minutes,"language":language,"targetWpm":rate,"targetWords":target,"final":n+1==minutes});
        let draft=structured(c,&k,m,"Write this section only. Aim within 8 percent of targetWords. Control detail and sentence length to match the intended speaking pace. Never include timing instructions in the spoken text. Spoken narrative in requested language (natural Devanagari for Hindi), proportionally advance outlined events. No labels, filler, recap, greetings, fabricated Sanskrit or citations. End only on final section, resolve all threads then. Output {script:string,memory:{names:[],pronunciation:[],relationships:[],places:[],timeline:[],threads:[],tone:string,ending:string},claims:[{claim:string,sourceIndex:number,kind:string,locator:string}]}. Zero based source indices, locators only when given. Distinguish tradition, disputed accounts and dramatization.",data.clone()).await.map_err(anyhow::Error::msg)?;
        let script = draft["script"]
            .as_str()
            .filter(|s| s.len() > 30 && s.len() < 16000 && *s != previous)
            .ok_or_else(|| anyhow::anyhow!("Missing or repeated section"))?;
        let actual = script.split_whitespace().count() as i64;
        let check=structured(c,&k,m,"Verify section against plan, previous and evidence. Reject repeated paragraphs, contradictions, missed required events, premature or incomplete ending, unsupported factual claims and invented citations. If actualWords differs by over ten percent from targetWords, also return a correctedScript near the target by changing only flexible prose without altering events, evidence, language, names or the ending. Otherwise omit correctedScript. Return {valid:boolean,correctedScript?:string}.",json!({"context":data,"draft":draft,"actualWords":actual})).await.map_err(anyhow::Error::msg)?;
        anyhow::ensure!(
            check["valid"] == true && draft["memory"].is_object(),
            "Draft failed verification"
        );
        let script = check["correctedScript"]
            .as_str()
            .filter(|text| {
                (actual - target).abs() * 10 > target
                    && text.len() > 30
                    && text.len() < 16000
                    && *text != previous
                    && (text.split_whitespace().count() as i64 - target).abs()
                        < (actual - target).abs()
            })
            .unwrap_or(script);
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
