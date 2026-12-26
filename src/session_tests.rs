use super::*;
use tokio::io::DuplexStream;
use tokio_tungstenite::{WebSocketStream, tungstenite::protocol::Role};
#[test]
fn only_explicit_resume() {
    for s in [
        "don't continue",
        "continue later",
        "resume?",
        "आगे मत सुनाओ",
        "हाँ, लेकिन रुको",
        "resume the story after my question",
    ] {
        assert!(!resume_request(s));
    }
    for s in [
        "Okay, now resume the same story in Hindi from where we stopped.",
        "अब आगे सुनाओ",
        "Please continue the story",
        "resume",
    ] {
        assert!(resume_request(s));
    }
}
#[tokio::test]
async fn silent_delivery_is_bounded() {
    let d = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    sqlx::migrate!().run(&d).await.unwrap();
    let (out, mut rx) = mpsc::channel(5);
    let (tx, mut ctl) = mpsc::channel(5);
    let mut s = Story {
        n: 3,
        waiting: Some(json!({"id":"stream","name":"start_story"})),
        script: "a b c".into(),
        suffix: Some("b c".into()),
        pcm: vec![0; 40],
        sent_at: Some(Instant::now()),
        ..Default::default()
    };
    s.check_delivery(&d, &out, &tx).await.unwrap();
    assert!(!s.script.is_empty());
    s.sent_at = Some(Instant::now() - Duration::from_secs(7));
    s.check_delivery(&d, &out, &tx).await.unwrap();
    assert!(s.script.is_empty() && s.delivery_retry && s.waiting.is_some());
    assert_eq!(s.suffix.as_deref(), Some("b c"));
    assert_eq!(s.pcm.len(), 40);
    s.sent_at = Some(Instant::now() - Duration::from_secs(7));
    s.check_delivery(&d, &out, &tx).await.unwrap();
    assert!(s.interrupted && s.waiting.is_none() && s.parked.is_some());
    assert_eq!(s.n, 3);
    assert!(rx.try_recv().unwrap().to_text().unwrap().contains("Paused"));
    assert!(
        ctl.try_recv()
            .unwrap()
            .to_text()
            .unwrap()
            .contains("SILENT")
    );
}
async fn receive(peer: &mut WebSocketStream<DuplexStream>) -> Value {
    let v = peer.next().await.unwrap().unwrap();
    serde_json::from_slice(&v.into_data()).unwrap()
}
async fn case(model: &'static str, request: &str) {
    let (x, y) = tokio::io::duplex(65536);
    let ws = WebSocketStream::from_raw_socket(x, Role::Client, None).await;
    let mut peer = WebSocketStream::from_raw_socket(y, Role::Server, None).await;
    let (out, mut rx) = mpsc::channel(256);
    let (hi, mut ctrl) = mpsc::channel(10);
    let (mic, mut audio) = mpsc::channel(10);
    let (_input, mut incoming) = mpsc::channel(10);
    let d = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    sqlx::migrate!().run(&d).await.unwrap();
    sqlx::query("UPDATE prefs SET writer='fixture'")
        .execute(&d)
        .await
        .unwrap();
    sqlx::query("INSERT INTO devices(id,token) VALUES('id','token')")
        .execute(&d)
        .await
        .unwrap();
    let a = App {
        db: d.clone(),
        c: reqwest::Client::new(),
        pair: Default::default(),
        remote: String::new(),
        call: Arc::new(tokio::sync::Semaphore::new(1)),
    };
    let task = tokio::spawn(async move {
        let mut s = Story {
            model: model.into(),
            ..Default::default()
        };
        let mut handle = String::new();
        let r = session(
            ws,
            &a,
            "token",
            &out,
            &mut ctrl,
            &mut audio,
            &mut incoming,
            "call",
            model,
            &mut handle,
            &mut s,
        )
        .await;
        (r, handle)
    });
    assert_eq!(
        receive(&mut peer).await["setup"]["model"],
        format!("models/{model}")
    );
    peer.send(wire(json!({"setupComplete":{},"sessionResumptionUpdate":{"resumable":true,"newHandle":"handle"}}))).await.unwrap();
    rx.recv().await.unwrap();
    peer.send(wire(json!({"toolCall":{"functionCalls":[{"id":"list1","name":"list_scripture_stories","args":{"scripture":"http://localhost"}}]}}))).await.unwrap();
    let lookup = receive(&mut peer).await;
    assert_eq!(
        lookup["toolResponse"]["functionResponses"][0]["id"],
        "list1"
    );
    assert!(lookup["toolResponse"]["functionResponses"][0]["response"]["error"].is_string());
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM jobs")
            .fetch_one(&d)
            .await
            .unwrap(),
        0
    );
    peer.send(wire(json!({"toolCall":{"functionCalls":[{"id":"ask","name":"start_story","args":{"request":request,"fiction":false}}]}}))).await.unwrap();
    assert_eq!(
        receive(&mut peer).await["toolResponse"]["functionResponses"][0]["response"]["needs_duration"],
        true
    );
    peer.send(wire(json!({"toolCall":{"functionCalls":[{"id":"task","name":"delegate_task","args":{"mode":"unsupported","request":"test"}}]}}))).await.unwrap();
    let answer = receive(&mut peer).await;
    assert_eq!(answer["toolResponse"]["functionResponses"][0]["id"], "task");
    assert!(answer["toolResponse"]["functionResponses"][0]["response"]["error"].is_string());
    let f = json!({"id":"start","name":"start_story","args":{"request":request,"fiction":false,"minutes":20}});
    peer.send(wire(json!({"toolCall":{"functionCalls":[f.clone(),f]}})))
        .await
        .unwrap();
    let result = receive(&mut peer).await;
    let job = result["toolResponse"]["functionResponses"][0]["response"]["accepted"]
        .as_str()
        .unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM jobs")
            .fetch_one(&d)
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        result["toolResponse"]["functionResponses"][0]["willContinue"],
        true
    );
    tokio::time::sleep(Duration::from_millis(240)).await;
    mic.send(vec![1, 2, 3, 4].into()).await.unwrap();
    assert_eq!(
        receive(&mut peer).await["realtimeInput"]["audio"]["data"],
        "AQIDBA=="
    );
    sqlx::query("INSERT INTO parts(job,n,script) VALUES(?,0,'आरंभ')")
        .bind(job)
        .execute(&d)
        .await
        .unwrap();
    assert_eq!(
        receive(&mut peer).await["toolResponse"]["functionResponses"][0]["response"]["script"],
        "आरंभ"
    );
    peer.send(wire(
        json!({"serverContent":{"modelTurn":{"parts":[{"inlineData":{"data":"AQIDBA=="}}]}}}),
    ))
    .await
    .unwrap();
    while let Some(B::Text(x)) = rx.recv().await {
        if x.contains("pcm") {
            break;
        }
    }
    mic.send(vec![5, 6].into()).await.unwrap();
    assert_eq!(
        receive(&mut peer).await["realtimeInput"]["audio"]["data"],
        "BQY="
    );
    sqlx::query("INSERT INTO parts(job,n,script) VALUES(?,1,'अगला')")
        .bind(job)
        .execute(&d)
        .await
        .unwrap();
    peer.send(wire(
        json!({"serverContent":{"turnComplete":true,"outputTranscription":{"text":"आरंभ"}}}),
    ))
    .await
    .unwrap();
    let next = receive(&mut peer).await;
    let next = &next["toolResponse"]["functionResponses"][0];
    assert_eq!(next["id"], "start");
    assert_eq!(next["response"]["script"], "अगला");
    assert_eq!(next["willContinue"], true);
    for expected in ["verified", "turnEnd", "wpm"] {
        let msg = rx.recv().await.unwrap();
        assert!(msg.to_text().unwrap().contains(expected));
    }
    peer.send(wire(json!({"serverContent":{"interrupted":true}})))
        .await
        .unwrap();
    assert!(
        rx.recv()
            .await
            .unwrap()
            .to_text()
            .unwrap()
            .contains("flush")
    );
    let ack = receive(&mut peer).await;
    assert_eq!(ack["toolResponse"]["functionResponses"][0]["id"], "start");
    assert_eq!(
        ack["toolResponse"]["functionResponses"][0]["scheduling"],
        "SILENT"
    );
    // The provider noticed the interruption before the browser control frame.
    hi.send(json!({"cut":true,"gen":1,"generating":true}))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(40)).await;
    peer.send(wire(
        json!({"serverContent":{"modelTurn":{"parts":[{"inlineData":{"data":"CQo="}}]}}}),
    ))
    .await
    .unwrap();
    let reply = timeout(Duration::from_millis(500), async {
        while let Some(B::Text(x)) = rx.recv().await {
            let frame: Value = serde_json::from_str(&x).unwrap();
            if frame.get("pcm").is_some() {
                return frame;
            }
        }
        Value::Null
    })
    .await
    .expect("late local cut swallowed the reply");
    assert_eq!(reply["pcm"], "CQo=");
    let gen_id = reply["gen"].as_u64().unwrap();
    hi.send(json!({"cut":true,"gen":gen_id,"generating":true}))
        .await
        .unwrap();
    assert!(
        rx.recv()
            .await
            .unwrap()
            .to_text()
            .unwrap()
            .contains("flush")
    );
    peer.send(wire(
        json!({"serverContent":{"modelTurn":{"parts":[{"inlineData":{"data":"AAAA"}}]}}}),
    ))
    .await
    .unwrap();
    peer.send(wire(
        json!({"serverContent":{"turnComplete":true,"outputTranscription":{"text":"आरंभ"}}}),
    ))
    .await
    .unwrap();
    assert!(
        rx.recv()
            .await
            .unwrap()
            .to_text()
            .unwrap()
            .contains("turnEnd")
    );
    cursor(&d, job, 1, 0).await.unwrap();
    peer.send(wire(json!({"serverContent":{"inputTranscription":{"text":"Okay, अब जहाँ रुके थे वहीं से continue करो।"},"turnComplete":true}}))).await.unwrap();
    let resumed = receive(&mut peer).await;
    let response = &resumed["toolResponse"]["functionResponses"][0];
    assert_eq!(response["id"], "start");
    assert_eq!(response["response"]["script"], "अगला");
    while let Ok(frame) = rx.try_recv() {
        assert!(!frame.to_text().unwrap().contains("cached"));
    }
    peer.send(wire(json!({"goAway":{}}))).await.unwrap();
    let (r, h) = task.await.unwrap();
    assert_eq!(r.unwrap_err().to_string(), "GoAway");
    assert_eq!(h, "handle")
}
#[tokio::test]
async fn duplex_matrix() {
    for model in [ONE, FOUR] {
        for prompt in [
            "शिव पुराण की कथा",
            "Tell me the story of Shiva",
            "Shiva की story सुनाओ",
        ] {
            timeout(Duration::from_secs(6), case(model, prompt))
                .await
                .unwrap()
        }
    }
}
#[tokio::test]
async fn chapter_resume() {
    let d = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    sqlx::migrate!().run(&d).await.unwrap();
    sqlx::query("INSERT INTO jobs(id,minutes,status) VALUES ('fixture',20,'ready')")
        .execute(&d)
        .await
        .unwrap();
    let (out, mut rx) = mpsc::channel(64);
    let mut s = Story {
        id: "fixture".into(),
        model: ONE.into(),
        ..Default::default()
    };
    let mut played = 0i64;
    let mut endings = 0;
    let minute = 24000 * 60i64;
    for n in 0..20 {
        let text = match n {
            0 => "एक बार ब्रह्मा और विष्णु में विवाद हुआ।",
            4 => "उनके सामने ज्योति का स्तंभ प्रकट हुआ।",
            5 => "दोनों उसके आदि और अंत की खोज में निकले।",
            19 => "दोनों ने शिव को नमन किया। पूजा का अर्थ समझा। कथा समाप्त हुई।",
            _ => "ज्योति की खोज जारी रही।",
        };
        sqlx::query("INSERT INTO parts(job,n,script,evidence) VALUES('fixture',?,?, '[]')")
            .bind(n)
            .bind(text)
            .execute(&d)
            .await
            .unwrap();
        s.script = text.into();
        s.words = text.into();
        s.pcm = vec![n as u8; minute as usize * 2];
        if text.contains("समाप्त") {
            endings += 1;
        }
        s.finish(&d, &out).await.unwrap();
        assert!(
            rx.recv()
                .await
                .unwrap()
                .to_text()
                .unwrap()
                .contains("\"verified\":true")
        );
        cursor(&d, "fixture", n, minute).await.unwrap();
        played += minute;
        if n == 4 {
            let question =
                json!({"name":"source_question","args":{"question":"ब्रह्मा और विष्णु कौन थे?"}});
            let context = s.tool(&question, &d, &out, "call").await.unwrap().unwrap();
            assert_eq!(played, 300 * 24000);
            assert!(context.to_string().contains("विवाद"));
            assert!(!context.to_string().contains("समाप्त"));
            let resume = json!({"name":"resume_story","args":{"request":"Okay, अब जहाँ रुके थे वहीं से continue करो।"}});
            s.tool(&resume, &d, &out, "call").await.unwrap();
            rx.recv().await.unwrap();
            let r = s.replay.as_ref().unwrap();
            assert_eq!((r.section, r.offset), (4, minute as usize));
            s.pump(&d, &out).await.unwrap();
            s.pump(&d, &out).await.unwrap();
            assert!(s.replay.is_none());
            assert_eq!(s.n, 5);
            assert!(rx.try_recv().is_err(), "no replay of completed audio");
            s.waiting = None;
        }
    }
    assert_eq!(s.n, 20);
    assert_eq!(endings, 1);
    assert_eq!(played, 1200 * 24000);
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT sum(heard) FROM parts")
            .fetch_one(&d)
            .await
            .unwrap(),
        played
    );
    assert!(s.replay(&d, &out, 19, 0, false).await.unwrap());
    s.model = FOUR.into();
    assert!(!s.replay(&d, &out, 19, 0, false).await.unwrap());
}
#[tokio::test]
async fn interrupted_prefix_survives_restart_and_repairs_truncation() {
    let db = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    sqlx::migrate!().run(&db).await.unwrap();
    sqlx::query(
        "INSERT INTO jobs(id,minutes,status,section,offset) VALUES('test',1,'ready',0,294800)",
    )
    .execute(&db)
    .await
    .unwrap();
    let script = "मीरा चली और उसे झील मिली।";
    sqlx::query("INSERT INTO parts(job,n,script) VALUES('test',0,?)")
        .bind(script)
        .execute(&db)
        .await
        .unwrap();
    let (out, mut rx) = mpsc::channel(64);
    let original = Story {
        model: FOUR.into(),
        id: "test".into(),
        words: "मीरा चली".into(),
        script: script.into(),
        pcm: vec![8; 320000 * 2],
        ..Default::default()
    };
    original.checkpoint(&db).await.unwrap();
    drop(original);
    let mut fresh = Story {
        model: ONE.into(),
        id: "test".into(),
        ..Default::default()
    };
    assert!(!fresh.restore_prefix(&db, &out, 294800).await.unwrap());
    fresh.model = FOUR.into();
    let resume = json!({"name":"resume_story","id":"resume"});
    assert!(fresh.tool(&resume, &db, &out, "c").await.unwrap().is_none());
    let mut audio = 0;
    while let Ok(B::Text(raw)) = rx.try_recv() {
        let m: Value = serde_json::from_str(&raw).unwrap();
        if let Some(bytes) = m["pcm"].as_str() {
            audio += B64.decode(bytes).unwrap().len() / 2;
        } else {
            assert_eq!(m["base"], 294800)
        }
    }
    assert_eq!(audio, 25200);
    assert_eq!(fresh.suffix.take().unwrap(), "और उसे झील मिली।");
    fresh.script = script.into();
    fresh.words.push_str("और उसे");
    fresh.pcm.extend(vec![7; 24000]);
    fresh.finish(&db, &out).await.unwrap();
    assert_eq!(fresh.n, 0);
    assert_eq!(fresh.suffix.take().unwrap(), "झील मिली।");
    fresh.script = script.into();
    fresh.words.push_str("झील मिली।");
    fresh.pcm.extend(vec![6; 24000]);
    fresh.finish(&db, &out).await.unwrap();
    assert_eq!(fresh.n, 1);
    let row: (i64, bool, bool) =
        sqlx::query_as("SELECT samples,verified,prefix_pcm IS NULL FROM parts WHERE job='test'")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(row, (344000, true, true));
}
#[tokio::test]
async fn never_skip_near_empty_turn() {
    let db = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    sqlx::migrate!().run(&db).await.unwrap();
    sqlx::query("INSERT INTO jobs(id,minutes,status) VALUES('tiny',15,'ready')")
        .execute(&db)
        .await
        .unwrap();
    let (out, _rx) = mpsc::channel(10);
    let mut s = Story {
        id: "tiny".into(),
        model: FOUR.into(),
        n: 11,
        waiting: Some(json!({"id":"t"})),
        ..Default::default()
    };
    for attempt in 0..2 {
        s.script = "story ".repeat(81);
        s.words = "OK".into();
        s.pcm = if attempt == 0 { vec![1; 43200] } else { vec![] };
        s.finish(&db, &out).await.unwrap();
        assert_eq!(s.n, 11);
        assert!(s.script.is_empty());
        assert_eq!(
            sqlx::query_scalar::<_, bool>("SELECT paused FROM jobs")
                .fetch_one(&db)
                .await
                .unwrap(),
            attempt == 1
        );
    }
}

#[tokio::test]
async fn only_heard_material_is_shared() {
    let db = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    sqlx::migrate!().run(&db).await.unwrap();
    sqlx::query("INSERT INTO jobs(id,minutes,status) VALUES('story',3,'ready')")
        .execute(&db)
        .await
        .unwrap();
    for (n, text) in ["skipped", "heard words future surprise", "spoiler"]
        .into_iter()
        .enumerate()
    {
        sqlx::query("INSERT INTO parts(job,n,script,alignment,verified,samples) VALUES ('story',?,?,'[[1000,2],[9000,4]]',1,12000)").bind(n as i64).bind(text).execute(&db).await.unwrap();
    }
    assert_eq!(checkpoint::heard(&db, "story", 1).await.unwrap(), json!([]));
    cursor(&db, "story", 1, 5500).await.unwrap();
    let heard = checkpoint::heard(&db, "story", 1).await.unwrap();
    assert_eq!(
        heard,
        json!([{"section":2,"spoken":"heard words","references":[]}])
    );
    cursor(&db, "story", 1, 12000).await.unwrap();
    cursor(&db, "story", 2, 200).await.unwrap();
    let heard = checkpoint::heard(&db, "story", 2).await.unwrap();
    assert_eq!(heard[0]["spoken"], "heard words future surprise");
    assert_eq!(heard.as_array().unwrap().len(), 1);
}
#[tokio::test]
async fn supplied_text_survives_claim_and_deletes_with_job() {
    let db = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    sqlx::migrate!().run(&db).await.unwrap();
    sqlx::query("UPDATE prefs SET writer='offline-test'")
        .execute(&db)
        .await
        .unwrap();
    let doc = workflow::Attachment::parse(
        &json!({"document":"डूबता सूरज। घर लौटे।","verbatim":true,"consent":true}),
    )
    .unwrap();
    let args = json!({"request":"Read this","kind":"document","fiction":true,"minutes":2,"audience":"family","style":"Bedtime"});
    let id = jobs::enqueue_with_text(&db, "doc", &args, Some(&doc))
        .await
        .unwrap();
    let row = claim(&db, "test").await.unwrap().unwrap();
    assert!(!row.get::<bool, _>("fiction"));
    assert_eq!(row.get::<String, _>("document"), doc.text);
    assert!(!row.get::<&str, _>("request").contains(&doc.text));
    workflow::reading(&db, &row, &doc.text).await.unwrap();
    let scripts: Vec<String> = sqlx::query_scalar("SELECT script FROM parts ORDER BY n")
        .fetch_all(&db)
        .await
        .unwrap();
    assert_eq!(scripts.concat(), doc.text);
    sqlx::query("UPDATE jobs SET status='cancelled' WHERE id=?")
        .bind(&id)
        .execute(&db)
        .await
        .unwrap();
    assert!(workflow::reading(&db, &row, &doc.text).await.is_err());
    sqlx::query("DELETE FROM jobs").execute(&db).await.unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM parts")
            .fetch_one(&db)
            .await
            .unwrap(),
        0
    );
}

#[tokio::test]
async fn reconnect_keeps_only_resumable_tool_and_replays_heard_cursor() {
    let db = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    sqlx::migrate!().run(&db).await.unwrap();
    sqlx::query(
        "INSERT INTO jobs(id,minutes,status,section,offset) VALUES('job',4,'ready',1,2200)",
    )
    .execute(&db)
    .await
    .unwrap();
    sqlx::query("INSERT INTO parts(job,n,script,verified,samples,pcm,voice) VALUES('job',1,'fixture',1,24000,zeroblob(48000),?)").bind(ONE).execute(&db).await.unwrap();
    let (out, _rx) = mpsc::channel(16);
    let mut s = Story {
        id: "job".into(),
        model: ONE.into(),
        waiting: Some(json!({"name":"start_story","id":"real-request"})),
        n: 2,
        ..Default::default()
    };
    s.seen.insert("real-request".into());
    s.prepare_reconnect(true);
    s.recovered(&db, &out).await.unwrap();
    assert_eq!(s.waiting.as_ref().unwrap()["id"], "real-request");
    assert_eq!(s.replay.as_ref().unwrap().offset, 2200);
    assert_eq!(s.n, 1);
    s.prepare_reconnect(false);
    s.recovered(&db, &out).await.unwrap();
    assert!(s.waiting.is_none());
    assert!(s.seen.contains("real-request"));
    assert_eq!(s.replay.unwrap().offset, 2200);
}
#[tokio::test]
async fn cancelled_lookup_drops_pending_future_and_closes_real_tool() {
    let (tx, mut rx) = mpsc::channel(2);
    let mut lookup = Some(Lookup::start(
        &json!({"id":"real","name":"delegate_task"}),
        &App {
            db: sqlx::sqlite::SqlitePoolOptions::new()
                .connect_lazy("sqlite::memory:")
                .unwrap(),
            c: reqwest::Client::new(),
            pair: Default::default(),
            remote: String::new(),
            call: Arc::new(tokio::sync::Semaphore::new(1)),
        },
        "fixture",
    ));
    Lookup::cancel(&mut lookup, &tx).unwrap();
    assert!(lookup.is_none());
    let reply: Value = serde_json::from_slice(&rx.recv().await.unwrap().into_data()).unwrap();
    assert_eq!(
        reply["toolResponse"]["functionResponses"][0]["response"]["cancelled"],
        true
    );
    assert_eq!(
        reply["toolResponse"]["functionResponses"][0]["scheduling"],
        "SILENT"
    );
}
