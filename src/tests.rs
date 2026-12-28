use super::*;
async fn fresh() -> (SqlitePool, String) {
    let p = std::env::temp_dir()
        .join(format!("{}.sqlite", uid()))
        .to_string_lossy()
        .into_owned();
    (open(&p).await.unwrap(), p)
}
#[test]
fn allowed() {
    for v in [ONE, FOUR] {
        assert!(voice(v));
        let setup = protocol::setup(v, "handle");
        assert_eq!(setup["setup"]["model"], format!("models/{v}"));
        assert_eq!(setup["setup"]["sessionResumption"]["handle"], "handle");
        assert_eq!(
            setup["setup"]["tools"][0]["functionDeclarations"]
                .as_array()
                .unwrap()
                .len(),
            12
        )
    }
    assert!(!voice("obsolete"));
    assert!(!voice(""));
    assert!(!voice("gemini-live-1 "));
    let r = protocol::request("example").unwrap();
    assert!(r.uri().query().is_none());
    assert!(r.headers()["x-goog-api-key"].is_sensitive());
}
#[test]
fn errors() {
    assert!(classify(401, "").contains("Invalid"));
    assert!(classify(403, "").contains("denied"));
    assert!(classify(429, "limit: 0").contains("exhausted"));
    assert!(classify(429, "").contains("Rate"));
    assert!(!classify(400, "private").contains("private"))
}
#[test]
fn transcript() {
    assert!(timing::matches("शिव की कथा", "शिव की कथा।"));
    assert!(!timing::matches("शिव की कथा", "शिव की"));
    for n in [1, 17, 20, 25, 40, 120] {
        assert_eq!(timing::pace(n, 125, &[]), (125, 125))
    }
}
#[tokio::test]
async fn persistence() {
    let (d, path) = fresh().await;
    let current = || sqlx::query_scalar::<_, String>("SELECT voice FROM prefs");
    assert_eq!(current().fetch_one(&d).await.unwrap(), ONE);
    sqlx::query("UPDATE prefs SET voice=?,writer='fixture'")
        .bind(FOUR)
        .execute(&d)
        .await
        .unwrap();
    let args = json!({"request":"a river","minutes":20,"fiction":true});
    let id = jobs::enqueue(&d, "abc", &args).await.unwrap();
    assert_eq!(jobs::enqueue(&d, "abc", &args).await.unwrap(), id);
    assert!(
        jobs::enqueue(
            &d,
            "bad",
            &json!({"request":"x","minutes":121,"fiction":true})
        )
        .await
        .is_err()
    );
    assert!(claim(&d, "a").await.unwrap().is_some());
    assert!(claim(&d, "b").await.unwrap().is_none());
    sqlx::query("UPDATE jobs SET lease=0")
        .execute(&d)
        .await
        .unwrap();
    sqlx::query("INSERT INTO parts(job,n) VALUES(?,4)")
        .bind(&id)
        .execute(&d)
        .await
        .unwrap();
    cursor(&d, &id, 4, 999).await.unwrap();
    d.close().await;
    let d = open(&path).await.unwrap();
    assert_eq!(current().fetch_one(&d).await.unwrap(), FOUR);
    let row = claim(&d, "c").await.unwrap().unwrap();
    assert_eq!(row.get::<i64, _>("offset"), 999);
    sqlx::query("UPDATE jobs SET status='cancelled',lease=0")
        .execute(&d)
        .await
        .unwrap();
    assert!(claim(&d, "x").await.unwrap().is_none());
    sqlx::query("DELETE FROM jobs").execute(&d).await.unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM parts")
            .fetch_one(&d)
            .await
            .unwrap(),
        0
    );
    d.close().await;
    for _ in 0..30 {
        if std::fs::remove_file(&path).is_ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await
    }
    panic!("SQLite handle still open")
}
#[cfg(windows)]
#[tokio::test]
async fn dpapi() {
    let p = std::env::temp_dir()
        .join(format!("{}.dpapi", uid()))
        .to_string_lossy()
        .into_owned();
    let token = uid();
    storage::vault(p.clone(), Some(token.clone()))
        .await
        .unwrap();
    assert!(!String::from_utf8_lossy(&std::fs::read(&p).unwrap()).contains(&token));
    assert_eq!(storage::vault(p.clone(), None).await.unwrap(), token);
    storage::vault(p.clone(), Some(uid())).await.unwrap();
    assert_ne!(storage::vault(p.clone(), None).await.unwrap(), token);
    storage::vault(p.clone(), Some(String::new()))
        .await
        .unwrap();
    assert!(!std::path::Path::new(&p).exists())
}
#[test]
fn fit_keeps_tail() {
    let mut pcm: Vec<u8> = (0..24000)
        .flat_map(|i| ((i as f64 * 0.11).sin().mul_add(8000., 0.) as i16).to_le_bytes())
        .collect();
    pcm.extend(321i16.to_le_bytes());
    let x = timing::fit(pcm, 0.96);
    assert_eq!(x.len(), 46082);
    assert_eq!(x.last(), Some(&1));
}
#[tokio::test]
#[ignore = "Uses a real NVIDIA key and quota"]
async fn selected_inference() {
    assert_eq!(std::env::var("KATHA_LIVE_CHECK").as_deref(), Ok("yes"));
    let dir = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("Katha");
    let d = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(dir.join("katha.sqlite"))
                .read_only(true),
        )
        .await
        .unwrap();
    let model: String = sqlx::query_scalar("SELECT writer FROM prefs")
        .fetch_one(&d)
        .await
        .unwrap();
    let k = storage::vault(
        dir.join("nvidia.dpapi").to_string_lossy().into_owned(),
        None,
    )
    .await
    .unwrap();
    assert!(!k.is_empty() && !model.is_empty());
    let c = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let result = chat(
        &c,
        &k,
        &model,
        "Answer only with the resulting number.",
        json!("3+4"),
        48,
    )
    .await
    .unwrap();
    assert!(result.contains('7'));
}

// Opt-in temporary text fixture for the full browser audio check. No synthetic assistant audio.
#[tokio::test]
#[ignore = "Live NVIDIA authoring for the 15-minute browser test"]
async fn prepare_narration_test() {
    assert_eq!(std::env::var("KATHA_LIVE_CHECK").as_deref(), Ok("yes"));
    let dir = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("Katha");
    let db = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(sqlx::sqlite::SqliteConnectOptions::new().filename(dir.join("katha.sqlite")))
        .await
        .unwrap();
    let model: String =
        sqlx::query_scalar("SELECT writer FROM prefs WHERE limit_min>=15 AND precise=0")
            .fetch_one(&db)
            .await
            .unwrap();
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
    let beats = [
        "Meera is a young map maker looking for the lost lake in the Himalayas to save her village spring.",
        "Her grandmother gives her a brass compass with a broken needle.",
        "Meera follows a dry stream uphill with her dog Badal.",
        "A cedar tree bears a carved fish pointing west.",
        "A rainstorm sends them to a cave.",
        "A faint dripping sound leads to an old stone channel.",
        "She finds a map engraved on a stone gate.",
        "The compass fits the gate and turns a latch.",
        "They climb through a staircase into sunlight.",
        "The hidden lake finally appears behind a wall of ice.",
        "She finds the outlet blocked by debris from a storm.",
        "An old inscription reveals a second smaller water channel.",
        "She frees the wooden lever to open that channel.",
        "They follow the water down and meet the villagers at the restored spring.",
        "Meera draws a map for the village to protect the lake. End with the broken compass on grandmother's windowsill and the sound of water.",
    ];
    let mut scripts: Vec<String> = Vec::new();
    for (n, beat) in beats.iter().enumerate() {
        let txt=chat(&c,&key,&model,"Write exactly one immersive passage of original Hindi fiction in Devanagari for oral narration. Develop only currentBeat in 4 rich paragraphs of about 60 words each. Include vivid action, dialogue and sounds. Aim for 230 words total. Continue from previous without repeating. Future beats are for context only, never narrate them. No labels, headings, summaries, markdown or requests to continue. Return only the narrative prose.",json!({"currentBeat":beat,"previous":scripts.last(),"future":&beats[n+1..]}),2400).await.unwrap();
        let count = txt.split_whitespace().count();
        println!("Passage {} words {}", n + 1, count);
        assert!(
            (45..=550).contains(&count) && txt.contains('ा') && !scripts.iter().any(|x| x == &txt)
        );
        scripts.push(txt);
    }
    println!(
        "Total words {}",
        scripts
            .iter()
            .map(|s| s.split_whitespace().count())
            .sum::<usize>()
    );
    let id = uid();
    let mut tx = db.begin().await.unwrap();
    sqlx::query("INSERT INTO jobs(id,nonce,request,minutes,fiction,writer,status,language,wpm) VALUES(?,?,'[Live audio test] Meera and the hidden lake',15,1,?,'ready','Hindi',145)").bind(&id).bind(format!("audio-check-{id}")).bind(model).execute(&mut *tx).await.unwrap();
    for (n, s) in scripts.iter().enumerate() {
        sqlx::query("INSERT INTO parts(job,n,script,evidence,target_words,target_wpm) VALUES(?,?,?,'{}',?,?)").bind(&id).bind(n as i64).bind(s).bind(s.split_whitespace().count() as i64).bind((s.split_whitespace().count() as i64).clamp(95,165)).execute(&mut *tx).await.unwrap();
    }
    tx.commit().await.unwrap();
}

#[cfg(windows)]
#[tokio::test]
#[ignore = "Uses the default model for one real voice response with explicit test authorization"]
async fn live_default_smoke() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use futures_util::{SinkExt, StreamExt};
    assert_eq!(std::env::var("KATHA_LIVE_CHECK").as_deref(), Ok("yes"));
    let path = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap())
        .join("Katha")
        .join("google.dpapi");
    let key = storage::vault(path.to_string_lossy().into_owned(), None)
        .await
        .unwrap();
    assert!(!key.is_empty());
    let result = tokio::time::timeout(Duration::from_secs(28), async {
        let (mut ws, _) = tokio_tungstenite::connect_async(protocol::request(&key).unwrap())
            .await
            .map_err(|_| "Connection failed")?;
        ws.send(protocol::wire(protocol::setup(ONE, "")))
            .await
            .map_err(|_| "Setup failed")?;
        let mut samples = 0;
        while let Some(Ok(msg)) = ws.next().await {
            if msg.is_close() {
                break;
            }
            let Ok(v) = serde_json::from_slice::<Value>(&msg.into_data()) else {
                continue;
            };
            if let Some(code) = v["error"]["code"].as_u64() {
                return Err(classify(code as u16, ""));
            }
            if v.get("setupComplete").is_some() {
                ws.send(protocol::wire(
                    json!({"realtimeInput":{"text":"Greet me briefly in Hindi."}}),
                ))
                .await
                .map_err(|_| "Request failed")?;
            }
            let sc = &v["serverContent"];
            if let Some(data) = sc["modelTurn"]["parts"][0]["inlineData"]["data"].as_str() {
                samples += STANDARD.decode(data).map_err(|_| "Invalid PCM")?.len() / 2
            }
            if sc["turnComplete"] == true {
                break;
            }
        }
        let _ = ws.close(None).await;
        Ok::<usize, String>(samples)
    })
    .await
    .unwrap()
    .unwrap();
    println!("Default Live response samples {result}");
    assert!(result > 2400);
}

#[cfg(windows)]
#[tokio::test]
#[ignore = "One opt-in real public research task using the installed writer, no speech"]
async fn evidence_live() {
    assert_eq!(std::env::var("KATHA_LIVE_CHECK").as_deref(), Ok("yes"));
    let dir = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("Katha");
    let installed = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(dir.join("katha.sqlite"))
                .read_only(true),
        )
        .await
        .unwrap();
    let model: String = sqlx::query_scalar("SELECT writer FROM prefs")
        .fetch_one(&installed)
        .await
        .unwrap();
    let k = storage::vault(
        dir.join("nvidia.dpapi").to_string_lossy().into_owned(),
        None,
    )
    .await
    .unwrap();
    assert!(!k.is_empty() && !model.is_empty());
    let db = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    sqlx::migrate!().run(&db).await.unwrap();
    let app = App {
        db,
        c: reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(45))
            .build()
            .unwrap(),
        port: 9147,
        failures: Default::default(),
        pair: Default::default(),
        remote: String::new(),
        call: Arc::new(tokio::sync::Semaphore::new(1)),
    };
    let result = agent::run(
        &app,
        &k,
        &model,
        "fixture",
        "मुझे शिव पुराण के अनुसार शिवलिंग की उत्पत्ति की पूरी कहानी बीस मिनट में सुनाओ, एक कथावाचक की तरह।",
        "story",
        Some(20),
    )
    .await;
    let actions: Vec<String> = sqlx::query_scalar("SELECT code FROM events ORDER BY rowid")
        .fetch_all(&app.db)
        .await
        .unwrap();
    println!("Actions {actions:?}");
    let pages = result.unwrap();
    let mut text = String::new();
    for page in pages.as_array().unwrap() {
        println!(
            "Source {} {}",
            page["sourceId"],
            page["title"]
                .as_str()
                .unwrap_or("")
                .chars()
                .take(90)
                .collect::<String>()
        );
        text.push_str(&page["evidence"].as_str().unwrap_or("").to_lowercase());
    }
    for (name, terms) in [
        (
            "dispute",
            vec![
                "dispute",
                "quarrel",
                "battle",
                "supremacy",
                "विवाद",
                "युद्ध",
                "श्रेष्ठ",
            ],
        ),
        ("pillar", vec!["pillar", "column", "स्तंभ", "स्तम्भ"]),
        (
            "limits",
            vec!["endless", "bottom", "top", "limit", "अन्त", "अंत", "छोर"],
        ),
        (
            "worship",
            vec!["worship", "puja", "pūj", "venerat", "पूज", "अर्चन", "उपासना"],
        ),
    ] {
        assert!(terms.iter().any(|s| text.contains(s)), "Missing {name}");
        println!("Matched topic {name}");
    }
}
