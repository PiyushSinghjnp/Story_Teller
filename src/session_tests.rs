use super::*;
use tokio::io::DuplexStream;
use tokio_tungstenite::{WebSocketStream, tungstenite::protocol::Role};
async fn delivery_db() -> SqlitePool {
    let db = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    sqlx::migrate!().run(&db).await.unwrap();
    sqlx::query("INSERT INTO jobs(id,minutes,status) VALUES('probe',10,'ready')")
        .execute(&db)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO parts(job,n,script) VALUES ('probe',0,'opening'),('probe',1,'closing')",
    )
    .execute(&db)
    .await
    .unwrap();
    db
}
#[tokio::test]
async fn preparation_distinguishes_source_checks_from_completed_scenes() {
    let db = delivery_db().await;
    let mut p = json!({"sources":[{},{}],"partial":{"done":0,"arc":{"sourcesUsed":1,"movements":["early","late"]}}});
    event(
        &db,
        "writer",
        "writing complete manuscript",
        "test",
        "probe",
    )
    .await;
    for expected in [
        "Building the timeline · 1 of 2 sources checked",
        "Writing the story · 1 of 2 scenes drafted",
    ] {
        sqlx::query("UPDATE jobs SET status='writing',plan=? WHERE id='probe'")
            .bind(p.to_string())
            .execute(&db)
            .await
            .unwrap();
        assert_eq!(preparation_stage(&db, "probe").await.unwrap(), expected);
        p["partial"]["done"] = json!(1);
    }
    sqlx::query("UPDATE jobs SET plan=? WHERE id='probe'")
        .bind(json!({"reviewed":4}).to_string())
        .execute(&db)
        .await
        .unwrap();
    event(
        &db,
        "writer",
        "reviewing complete manuscript",
        "test",
        "probe",
    )
    .await;
    assert_eq!(
        preparation_stage(&db, "probe").await.unwrap(),
        "Checking sources · 4 of 10 passages verified"
    );
}

#[tokio::test]
async fn cursor_regression_requires_explicit_seek() {
    let db = delivery_db().await;
    let mut s = Story {
        id: "probe".into(),
        ..Default::default()
    };
    for (n, off) in [(1, 257281), (1, 168892), (0, 300000)] {
        s.record_played(&db, n, off, &Value::Null).await.unwrap();
    }
    let read = || sqlx::query_as::<_, (i64, i64)>("SELECT section,offset FROM jobs").fetch_one(&db);
    assert_eq!(read().await.unwrap(), (1, 257281));
    s.reposition = true;
    s.record_played(&db, 0, 5000, &Value::Null).await.unwrap();
    s.record_played(&db, 0, 4000, &Value::Null).await.unwrap();
    assert_eq!(read().await.unwrap(), (0, 5000));
}
#[tokio::test]
async fn rejected_audio_is_inaudible_and_recovery_preserves_every_word() {
    let db = delivery_db().await;
    let (out, mut rx) = mpsc::channel(128);
    let script = (0..131)
        .map(|n| format!("शब्द{n}।"))
        .collect::<Vec<_>>()
        .join(" ");
    let mut s = Story {
        id: "probe".into(),
        model: ONE.into(),
        waiting: Some(json!({"id":"real"})),
        ..Default::default()
    };
    let mut delivered = vec![];
    for step in 0..6 {
        s.script = script.clone();
        let payload = s.prepare_reading();
        s.sent_at = None;
        let read = payload["script"].as_str().unwrap();
        assert!(read.split_whitespace().count() <= 92);
        let base = s.pcm.len();
        if step == 1 {
            s.words
                .push_str("This is a completely unrelated acknowledgement.");
            s.pcm.extend([255; 200]);
        } else {
            delivered.push(read.to_owned());
            s.words.push_str(read);
            s.pcm.extend([5; 200]);
        }
        s.release(&out, 0).unwrap();
        s.finish(&db, &out).await.unwrap();
        if step == 1 {
            assert_eq!(s.pcm.len(), base);
            assert_eq!(s.retry, 1);
        }
        while let Ok(B::Text(x)) = rx.try_recv() {
            let packet: Value = serde_json::from_str(&x).unwrap();
            if let Some(b) = packet["pcm"].as_str() {
                assert_ne!(step, 1);
                assert_eq!(packet["base"], base / 2);
                assert_eq!(B64.decode(b).unwrap(), vec![5; 200]);
            }
        }
        if s.n == 1 {
            break;
        }
    }
    assert_eq!(delivered.join(" "), script);
    assert_eq!(s.n, 1);
    assert!(
        sqlx::query_scalar::<_, bool>("SELECT verified FROM parts WHERE n=0")
            .fetch_one(&db)
            .await
            .unwrap()
    );
}
#[test]
fn distinguish_story_questions_from_navigation() {
    assert!(story_question("थोड़ा रुको, शुरुआत में उसे क्या मिला था?"));
    assert!(story_question("Who was the character at the beginning?"));
    for command in [
        "resume the story",
        "कहानी में दो मिनट पीछे जाओ",
        "web search for a character",
        "थोड़ा रुको",
    ] {
        assert!(!story_question(command))
    }
}
#[tokio::test]
async fn question_reuses_real_stream_and_preserves_heard_opening() {
    let db = delivery_db().await;
    for n in 0..8 {
        sqlx::query("INSERT OR REPLACE INTO parts(job,n,script,heard,samples,verified) VALUES('probe',?,?,24000,24000,1)").bind(n).bind(format!("text {n}")).execute(&db).await.unwrap();
    }
    let app = App {
        db,
        c: reqwest::Client::new(),
        port: 9147,
        failures: Default::default(),
        pair: Default::default(),
        remote: String::new(),
        call: Arc::new(tokio::sync::Semaphore::new(1)),
    };
    let heard = checkpoint::heard(&app.db, "probe", 6).await.unwrap();
    assert_eq!(heard[0]["spoken"], "text 0");
    assert!(!heard.to_string().contains("text 7"));
    let stream = json!({"id":"parked","name":"resume_story"});
    let request = json!({"name":"source_question","args":{"question":"What happened at the beginning?"},"heard":heard});
    let job = Lookup::side_question(&stream, &request, &app, "test");
    let msg = job.answer(json!({"answer":"test result"}));
    let data: Value = serde_json::from_str(msg.to_text().unwrap()).unwrap();
    let f = &data["toolResponse"]["functionResponses"][0];
    assert_eq!(f["id"], "parked");
    assert_eq!(f["name"], "resume_story");
    assert_eq!(f["willContinue"], true);
    assert_eq!(f["response"]["sideAnswer"]["answer"], "test result");
}
#[tokio::test]
async fn exact_suffix_survives_process_restart_despite_asr_noise() {
    let db = delivery_db().await;
    let text = "one two three four five six seven eight nine";
    sqlx::query("UPDATE parts SET script=? WHERE n=0")
        .bind(text)
        .execute(&db)
        .await
        .unwrap();
    let s = Story {
        id: "probe".into(),
        model: ONE.into(),
        script: text.into(),
        pcm: vec![8; 24000],
        words: "one two unknown".into(),
        suffix: Some("four five six seven eight nine".into()),
        ..Default::default()
    };
    s.checkpoint(&db).await.unwrap();
    let mut fresh = Story {
        id: "probe".into(),
        model: ONE.into(),
        ..Default::default()
    };
    let (out, _rx) = mpsc::channel(8);
    assert!(fresh.restore_prefix(&db, &out, 9000).await.unwrap());
    assert_eq!(fresh.suffix, s.suffix);
    assert_eq!(fresh.pcm.len(), 24000);
}
#[tokio::test]
async fn divergent_audio_never_crosses_a_validated_prefix() {
    let db = delivery_db().await;
    let (out, mut rx) = mpsc::channel(32);
    let mut s = Story {
        id: "probe".into(),
        model: ONE.into(),
        script: "this is the opening passage and here comes the next scene".into(),
        waiting: Some(json!({"id":"real"})),
        ..Default::default()
    };
    s.prepare_reading();
    s.sent_at = None;
    s.words = "this is the opening passage".into();
    s.pcm = vec![5; 8000];
    s.release(&out, 0).unwrap();
    assert!(rx.try_recv().unwrap().to_text().unwrap().contains("pcm"));
    s.words
        .push_str(" entirely different characters now appeared far away");
    s.pcm.extend([7; 9000]);
    s.release(&out, 1).unwrap();
    assert!(rx.try_recv().is_err());
    s.finish(&db, &out).await.unwrap();
    assert_eq!(s.suffix.as_deref(), Some("and here comes the next scene"));
    assert_eq!(s.pcm, vec![5; 8000]);
    assert_eq!(s.n, 0);
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT length(prefix_pcm) FROM parts WHERE n=0")
            .fetch_one(&db)
            .await
            .unwrap(),
        8000
    );
}
#[tokio::test]
async fn silent_mic_does_not_park_an_active_reading() {
    let mut s = Story {
        waiting: Some(json!({"id":"live"})),
        script: "next passage".into(),
        last_audio: Some(Instant::now()),
        ..Default::default()
    };
    let boundary = json!({"interrupted":true});
    assert!(!s.recovery_boundary(&boundary));
    s.observe_mic(&[0; 640]);
    assert!(s.recovery_boundary(&boundary));
    assert!(
        !s.recovery_boundary(&json!({"interrupted":true,"inputTranscription":{"text":"pause"}}))
    );
    s.observe_mic(&[128; 640]);
    assert!(!s.recovery_boundary(&boundary));
}
#[tokio::test]
async fn continuous_retry_waits_for_the_turn_and_rejects_a_false_tail_anchor() {
    let db = delivery_db().await;
    let (out, mut rx) = mpsc::channel(16);
    let (priority, _prx) = mpsc::channel(8);
    let mut s = Story {
        id: "probe".into(),
        continuous: true,
        direct_reading: true,
        model: FOUR.into(),
        ..Default::default()
    };
    let script = "उसने उनसे कुछ नहीं कहा और चुपचाप अपने रास्ते पर बढ़ती रही।";
    s.script = script.into();
    s.prepare_reading();
    s.sent_at = None;
    s.words = "उसne unse kuchh nahin kaha aur chupchaap apne".into();
    s.pcm = vec![9; 96000];
    assert!(s.wrong_opening());
    s.check_delivery(&db, &out, &priority).await.unwrap();
    assert!(rx.try_recv().is_err());
    assert_eq!(s.retry, 0);
    s.words.push_str(" रास्ते पर बढ़ती रही।");
    s.finish(&db, &out).await.unwrap();
    assert!(s.pcm.is_empty() && s.words.is_empty() && s.refresh_tool);
    assert_eq!((s.n, s.retry), (0, 1));
    s.script = script.into();
    assert_eq!(s.prepare_reading()["script"], script);
    s.sent_at = None;
    s.words = script.into();
    s.pcm = vec![3; 96000];
    s.finish(&db, &out).await.unwrap();
    assert_eq!((s.n, s.retry), (1, 0));
    let saved: Vec<u8> = sqlx::query_scalar("SELECT pcm FROM parts WHERE n=0 AND verified=1")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(saved, vec![3; 96000]);
    while let Ok(B::Text(msg)) = rx.try_recv() {
        let frame: Value = serde_json::from_str(&msg).unwrap();
        assert!(frame.get("pcm").is_none() && frame["state"] != "Paused");
    }
}

#[tokio::test]
async fn continuous_recording_checks_spoken_years_before_saving_the_take() {
    let db = delivery_db().await;
    let (out, mut rx) = mpsc::channel(16);
    let mut story = Story {
        id: "probe".into(),
        continuous: true,
        direct_reading: true,
        model: ONE.into(),
        ..Default::default()
    };
    let script = "सन् 1834 में लोग यहाँ आए। उन्होंने एक नया नगर बसाया। सन् 1865 में वहाँ पहला स्कूल खुला।";
    let spoken = script
        .replace("1834", "अठारह सौ चौंतीस")
        .replace("1865", "अट्ठारह सौ पैंसठ");
    story.script = script.into();
    story.prepare_reading();
    story.sent_at = None;
    story.words = spoken.replace("चौंतीस", "पैंतीस");
    story.pcm = vec![5; 96000];
    story.finish(&db, &out).await.unwrap();
    assert_eq!((story.n, story.retry), (0, 1));
    assert!(story.pcm.is_empty());
    story.script = script.into();
    assert_eq!(story.prepare_reading()["script"], script);
    story.sent_at = None;
    story.words = spoken;
    story.pcm = vec![8; 96000];
    story.finish(&db, &out).await.unwrap();
    assert_eq!((story.n, story.retry), (1, 0));
    assert!(!story.section_retried);
    let saved: Vec<u8> = sqlx::query_scalar("SELECT pcm FROM parts WHERE n=0 AND verified=1")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(saved, vec![8; 96000]);
    while let Ok(B::Text(msg)) = rx.try_recv() {
        let frame: Value = serde_json::from_str(&msg).unwrap();
        assert!(frame.get("pcm").is_none() && frame["state"] != "Paused");
    }
}

#[tokio::test]
async fn divergent_opening_refreshes_before_reconnect() {
    let db = delivery_db().await;
    let (out, _rx) = mpsc::channel(8);
    let (priority, _prx) = mpsc::channel(8);
    let mut s = Story {
        id: "probe".into(),
        model: ONE.into(),
        waiting: Some(json!({"id":"real"})),
        can_resume: true,
        n: 2,
        ..Default::default()
    };
    for i in 0..3 {
        s.script = "The mountain shifted beneath the water at dawn.".into();
        s.prepare_reading();
        s.sent_at = Some(Instant::now());
        s.words = "Once upon a time an unrelated story began.".into();
        s.pcm = vec![0; 96000];
        assert_eq!(
            s.check_delivery(&db, &out, &priority).await.is_err(),
            i == 2
        );
        assert!(s.pcm.is_empty() && s.script.is_empty() && s.sent_at.is_none());
        assert_eq!(s.n, 2);
        assert_eq!(s.reconnect_tried, i == 2);
        if i < 2 {
            assert!(s.recovery_boundary(&json!({"interrupted":true})));
            assert!(!s.recovery_boundary(
                &json!({"interrupted":true,"inputTranscription":{"text":"रुको"}})
            ));
        }
        if i < 2 {
            assert!(s.refresh_tool);
            s.refresh_tool = false;
        }
    }
}
#[tokio::test]
async fn silence_reenters_resumable_session_only_once() {
    let d = delivery_db().await;
    let (out, _) = mpsc::channel(4);
    let (tx, _) = mpsc::channel(4);
    let mut s = Story {
        id: "probe".into(),
        model: ONE.into(),
        waiting: Some(json!({"id":"real"})),
        can_resume: true,
        ..Default::default()
    };
    for i in 0..3 {
        s.script = "first passage for the listener".into();
        let reading = s.prepare_reading();
        assert_eq!(reading["retryReading"], i > 0);
        s.sent_at = Some(Instant::now() - Duration::from_secs(5));
        assert_eq!(s.check_delivery(&d, &out, &tx).await.is_err(), i == 2);
    }
    s.prepare_reconnect(true);
    assert!(s.reconnect_tried && s.waiting.is_some());
}
#[test]
fn one_answer_per_question_even_with_new_function_ids() {
    let mut gate = AnswerTurn::default();
    let first = json!({"id":"first","args":{"request":"Who was there?"}});
    let duplicate = json!({"id":"other","args":{"question":" who   was there "}});
    assert!(gate.delegate(&first));
    assert!(!gate.delegate(&duplicate));
    gate.expect_reply();
    gate.complete(); // tool-only turn, no answer yet
    assert!(!gate.answered);
    gate.speaking = true;
    gate.complete();
    assert!(gate.answered);
    assert!(!gate.delegate(&first));
    gate.new_input();
    assert!(gate.delegate(&first));
}
#[test]
fn align_partial_tail_and_refuse_ambiguous_repeats() {
    assert_eq!(
        timing::continuation(
            "One day they walked into the forest together",
            "Won day they walked into the for"
        )
        .as_deref(),
        Some("forest together")
    );
    assert!(
        timing::continuation(
            "then they came home then they came home again",
            "wrong then they came home"
        )
        .is_none()
    );
}
#[tokio::test]
async fn long_prefix_pause_twice_resumes_exact_samples() {
    let db = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    sqlx::migrate!().run(&db).await.unwrap();
    sqlx::query(
        "INSERT INTO jobs(id,minutes,status,section,offset) VALUES('long',2,'ready',1,24000)",
    )
    .execute(&db)
    .await
    .unwrap();
    sqlx::query("INSERT INTO parts(job,n,script) VALUES('long',1,'one two three four five six')")
        .execute(&db)
        .await
        .unwrap();
    let (out, mut rx) = mpsc::channel(128);
    let mut s = Story {
        id: "long".into(),
        model: FOUR.into(),
        n: 1,
        script: "one two three four five six".into(),
        words: "one two three four".into(),
        pcm: (0..240000u32)
            .flat_map(|n| (n as u16).to_le_bytes())
            .collect(),
        ..Default::default()
    };
    s.checkpoint(&db).await.unwrap();
    for off in [24000, 48000] {
        cursor(&db, "long", 1, off).await.unwrap();
        s.tool(&json!({"name":"pause_story"}), &db, &out, "call")
            .await
            .unwrap();
        s.tool(
            &json!({"name":"resume_story","id":"real"}),
            &db,
            &out,
            "call",
        )
        .await
        .unwrap();
        assert!(!s.accept_cursor(&json!({"gen":0})));
        assert_eq!(s.replay.as_ref().unwrap().offset, off as usize);
        assert_eq!(s.suffix.as_deref(), Some("five six"));
        let mut next = off as usize;
        while s.replay.is_some() {
            s.replay.as_mut().unwrap().due = None;
            s.pump(&db, &out).await.unwrap();
            while let Ok(B::Text(frame)) = rx.try_recv() {
                let v: Value = serde_json::from_str(&frame).unwrap();
                if let Some(data) = v["pcm"].as_str() {
                    let bytes = B64.decode(data).unwrap();
                    assert_eq!(bytes, s.pcm[next * 2..next * 2 + bytes.len()]);
                    next += bytes.len() / 2;
                }
            }
            if off == 24000 && next >= 48000 {
                break;
            }
        }
        if off == 48000 {
            assert_eq!(next, 240000);
            assert_eq!(s.n, 1);
        }
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT offset FROM jobs")
                .fetch_one(&db)
                .await
                .unwrap(),
            off
        );
    }
}
#[tokio::test]
async fn late_ack_cannot_restart_script_and_stream_stall_is_bounded() {
    let db = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    sqlx::migrate!().run(&db).await.unwrap();
    let (out, mut rx) = mpsc::channel(6);
    let (tx, _) = mpsc::channel(2);
    let mut s = Story {
        script: "opening passage".into(),
        sent_at: Some(Instant::now()),
        waiting: Some(json!({"id":"real"})),
        ..Default::default()
    };
    s.finish(&db, &out).await.unwrap();
    assert!(rx.try_recv().is_err());
    assert_eq!(s.retry, 0);
    assert_eq!(s.script, "opening passage");
    s.sent_at = None;
    s.last_audio = Some(Instant::now() - Duration::from_secs(11));
    assert_eq!(
        s.check_delivery(&db, &out, &tx)
            .await
            .unwrap_err()
            .to_string(),
        "Disconnected"
    );
}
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
    assert!(s.delivery_retry && !s.interrupted);
    s.sent_at = Some(Instant::now() - Duration::from_secs(5));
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
    sqlx::query("UPDATE prefs SET writer='fixture',continuous=0")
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
        port: 9147,
        failures: Default::default(),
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
    // The provider can emit a fresh call ID or a second spoken turn for
    // the same result. Neither is a new listener request.
    peer.send(wire(json!({"toolCall":{"functionCalls":[{"id":"duplicate","name":"delegate_task","args":{"mode":"unsupported","request":"test?"}}]}}))).await.unwrap();
    assert_eq!(
        receive(&mut peer).await["toolResponse"]["functionResponses"][0]["scheduling"],
        "SILENT"
    );
    for _ in 0..2 {
        peer.send(wire(json!({"serverContent":{"modelTurn":{"parts":[{"inlineData":{"data":"AQIDBA=="}}]},"turnComplete":true}}))).await.unwrap();
    }
    let (mut spoken, mut ends) = (0, 0);
    while ends < 2 {
        let message = rx.recv().await.unwrap();
        let v: Value = serde_json::from_str(message.to_text().unwrap()).unwrap();
        spoken += usize::from(v.get("pcm").is_some());
        ends += usize::from(v["turnEnd"] == true);
    }
    assert_eq!(spoken, 1);
    peer.send(wire(
        json!({"serverContent":{"inputTranscription":{"text":request}}}),
    ))
    .await
    .unwrap();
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
    // Reproduce a provider boundary while the live microphone is silent.
    // The pending tool must still deliver the next section. Actual speech
    // later in this test must still interrupt and park it.
    mic.send(vec![0; 640].into()).await.unwrap();
    assert!(receive(&mut peer).await["realtimeInput"]["audio"]["data"].is_string());
    peer.send(wire(json!({"serverContent":{"interrupted":true}})))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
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
    sqlx::query("UPDATE jobs SET offset=24000")
        .execute(&db)
        .await
        .unwrap();
    let mut s = Story {
        id: "job".into(),
        model: ONE.into(),
        waiting: Some(json!({"id":"real"})),
        n: 2,
        reconnect_tried: true,
        ..Default::default()
    };
    s.prepare_reconnect(true);
    s.recovered(&db, &out).await.unwrap();
    assert_eq!(s.n, 2);
    assert!(s.refresh_tool && s.replay.is_none() && s.waiting.is_some());
    s.prepare_reconnect(false);
    s.recovered(&db, &out).await.unwrap();
    assert!(s.direct_reading && s.active_reading() && s.waiting.is_none());
    assert_eq!(s.n, 2);
    let (tx, mut rx) = mpsc::channel(2);
    s.take_floor(&tx).unwrap();
    assert!(!s.active_reading() && rx.try_recv().is_err());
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
            port: 9147,
            failures: Default::default(),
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

#[tokio::test]
async fn precise_silence_section_retry_and_acceptance() {
    let db = delivery_db().await;
    sqlx::query("UPDATE jobs SET minutes=1,precise=1")
        .execute(&db)
        .await
        .unwrap();
    let (out, _rx) = mpsc::channel(32);
    let mut s = Story {
        id: "probe".into(),
        model: ONE.into(),
        precise: true,
        waiting: Some(json!({"id":"real"})),
        ..Default::default()
    };
    for attempt in 0..3 {
        s.script = "opening".into();
        s.prepare_reading();
        s.sent_at = None;
        if attempt > 0 {
            s.words = "different".into();
            s.pcm = vec![0; 48000];
        }
        s.finish(&db, &out).await.unwrap();
        assert!(s.script.is_empty());
        if attempt == 0 {
            assert_eq!(s.retry, 1);
        }
        if attempt == 1 {
            assert!(s.section_retried);
            assert_eq!(s.n, 0);
        }
    }
    assert!(s.interrupted && s.parked.is_some() && s.waiting.is_none());
    assert!(
        sqlx::query_scalar::<_, bool>("SELECT paused FROM jobs")
            .fetch_one(&db)
            .await
            .unwrap()
    );
}

#[tokio::test]
async fn seek_holds_back_unrendered_samples() {
    let (out, mut rx) = mpsc::channel(8);
    let mut s = Story {
        seek_samples: 50,
        script: "opening".into(),
        ..Default::default()
    };
    s.prepare_reading();
    s.words = "opening".into();
    s.pcm = vec![1; 80];
    s.release(&out, 0).unwrap();
    assert!(rx.try_recv().is_err());
    s.pcm.extend([2; 60]);
    s.release(&out, 0).unwrap();
    let msg: Value = serde_json::from_str(rx.try_recv().unwrap().to_text().unwrap()).unwrap();
    assert_eq!(msg["base"], 50);
    assert_eq!(msg["pcm"], B64.encode([2; 40]));
}

#[test]
fn finished_utterances_are_separate() {
    let mut cmd = String::new();
    assert!(transcribe(&mut cmd, &json!({"text":"हाँ, अच्छा","finished":true})).is_some());
    assert!(cmd.is_empty());
    assert!(transcribe(&mut cmd, &json!({"text":"आगे"})).is_none());
    assert!(transcribe(&mut cmd, &json!({"text":"सुनाओ"})).is_none());
    assert!(resume_request(
        &transcribe(&mut cmd, &json!({"finished":true})).unwrap()
    ));
}

#[tokio::test]
async fn future_seek_survives_precise_render() {
    let db = delivery_db().await;
    sqlx::query("UPDATE jobs SET precise=1,minutes=2")
        .execute(&db)
        .await
        .unwrap();
    let (out, _rx) = mpsc::channel(16);
    let mut s = Story {
        id: "probe".into(),
        model: ONE.into(),
        ..Default::default()
    };
    let f = json!({"name":"seek_story","id":"seek","args":{"seconds":72}});
    s.tool(&f, &db, &out, "call").await.unwrap();
    assert_eq!(s.render_start, Some((1, 288000)));
    assert_eq!(s.n, 0);
    sqlx::query("UPDATE parts SET samples=1440000,voice=?,verified=1,pcm=zeroblob(2)")
        .bind(ONE)
        .execute(&db)
        .await
        .unwrap();
    s.render_complete(&db, &out).await.unwrap();
    let r = s.replay.unwrap();
    assert_eq!((r.section, r.offset), (1, 288000));
}

#[tokio::test]
async fn regression_seek_without_playback_rejects_unrelated_output() {
    let db = delivery_db().await;
    let (out, mut rx) = mpsc::channel(8);
    let mut s = Story {
        id: "probe".into(),
        model: ONE.into(),
        seek_samples: 50,
        script: "opening".into(),
        waiting: Some(json!({"id":"seek"})),
        ..Default::default()
    };
    s.prepare_reading();
    s.sent_at = None;
    // A short passage can receive PCM before the first transcript update.
    s.pcm = vec![1; 80];
    s.release(&out, 0).unwrap();
    assert!(rx.try_recv().is_err());
    s.words = "entirely unrelated".into();
    s.release(&out, 0).unwrap();
    s.finish(&db, &out).await.unwrap();
    assert_eq!(s.n, 0);
    assert!(s.refresh_tool && s.pcm.is_empty() && s.words.is_empty());
    assert_eq!(s.seek_samples, 50);
}

#[tokio::test]
async fn regression_document_clarification() {
    for typed in [false, true] {
        timeout(Duration::from_secs(5), document_clarification(typed))
            .await
            .unwrap();
    }
}

async fn document_clarification(typed: bool) {
    let db = delivery_db().await;
    sqlx::query("UPDATE prefs SET writer='fixture'")
        .execute(&db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO devices(id,token) VALUES('id','token')")
        .execute(&db)
        .await
        .unwrap();
    let app = App {
        db: db.clone(),
        c: reqwest::Client::new(),
        port: 9147,
        failures: Default::default(),
        pair: Default::default(),
        remote: String::new(),
        call: Arc::new(tokio::sync::Semaphore::new(1)),
    };
    let (x, y) = tokio::io::duplex(65536);
    let ws = WebSocketStream::from_raw_socket(x, Role::Client, None).await;
    let mut peer = WebSocketStream::from_raw_socket(y, Role::Server, None).await;
    let (out, mut rx) = mpsc::channel(32);
    let (_hi, mut ctrl) = mpsc::channel(8);
    let (_mic, mut audio) = mpsc::channel(8);
    let (input, mut incoming) = mpsc::channel(8);
    let task = tokio::spawn(async move {
        let mut story = Story {
            model: ONE.into(),
            ..Default::default()
        };
        session(
            ws,
            &app,
            "token",
            &out,
            &mut ctrl,
            &mut audio,
            &mut incoming,
            "call",
            ONE,
            &mut String::new(),
            &mut story,
        )
        .await
    });
    receive(&mut peer).await;
    peer.send(wire(json!({"setupComplete":{}}))).await.unwrap();
    rx.recv().await.unwrap();
    input.send(json!({"text":"Read my attached document","document":"A private story.","verbatim":true,"consent":true})).await.unwrap();
    receive(&mut peer).await;
    if typed {
        peer.send(wire(json!({"toolCall":{"functionCalls":[{"name":"start_story","id":"ask","args":{"kind":"document","request":"Read","fiction":false}}]}}))).await.unwrap();
        assert_eq!(
            receive(&mut peer).await["toolResponse"]["functionResponses"][0]["response"]["needs_duration"],
            true
        );
    }
    peer.send(wire(json!({"serverContent":{"outputTranscription":{"text":"How many minutes?"},"turnComplete":true}}))).await.unwrap();
    while !rx
        .recv()
        .await
        .unwrap()
        .to_text()
        .unwrap()
        .contains("turnEnd")
    {}
    if typed {
        input.send(json!({"text":"one minute"})).await.unwrap();
        receive(&mut peer).await;
    } else {
        peer.send(wire(
            json!({"serverContent":{"inputTranscription":{"text":"one minute","finished":true}}}),
        ))
        .await
        .unwrap();
    }
    peer.send(wire(json!({"toolCall":{"functionCalls":[{"name":"start_story","id":"read","args":{"kind":"document","request":"Read","fiction":false,"minutes":1}}]}}))).await.unwrap();
    let reply = receive(&mut peer).await;
    let result = &reply["toolResponse"]["functionResponses"][0]["response"];
    assert!(result["accepted"].is_string(), "{result}");
    let doc: (String, bool) = sqlx::query_as("SELECT document,verbatim FROM jobs WHERE id=?")
        .bind(result["accepted"].as_str().unwrap())
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(doc, ("A private story.".into(), true));
    task.abort();
}

#[tokio::test]
async fn unrelated_story_discards_pending_document() {
    let db = delivery_db().await;
    sqlx::query("UPDATE prefs SET writer='fixture'")
        .execute(&db)
        .await
        .unwrap();
    let (out, _rx) = mpsc::channel(8);
    let mut s = Story {
        attachment: Some(workflow::Attachment {
            text: "Private material".into(),
            verbatim: true,
        }),
        ..Default::default()
    };
    let f = json!({"name":"replace_story","id":"new","args":{"request":"Tell an original story","kind":"fiction","fiction":true,"minutes":1}});
    let reply = s.tool(&f, &db, &out, "call").await.unwrap().unwrap();
    assert!(s.attachment.is_none());
    let clean: bool = sqlx::query_scalar(
        "SELECT document IS NULL AND verbatim=0 AND fiction=1 FROM jobs WHERE id=?",
    )
    .bind(reply["accepted"].as_str().unwrap())
    .fetch_one(&db)
    .await
    .unwrap();
    assert!(clean);
}

#[tokio::test]
async fn forward_seek_excludes_skipped_words_and_stale_acknowledgements() {
    let db = delivery_db().await;
    sqlx::query("UPDATE parts SET script='hidden beginning middle heard future',alignment='[[2000,1],[4000,2],[6000,3],[8000,4],[13000,5]]',samples=15000,verified=1 WHERE n=0").execute(&db).await.unwrap();
    let mut s = Story {
        id: "probe".into(),
        generation: 3,
        cursor_floor: 3,
        reposition: true,
        ..Default::default()
    };
    assert!(!s.accept_cursor(&json!({})));
    assert!(!s.accept_cursor(&json!({"gen":2})));
    s.record_played(&db, 0, 11000, &json!({"base":5500,"ack":8}))
        .await
        .unwrap();
    s.record_played(&db, 0, 15000, &json!({"ack":7}))
        .await
        .unwrap();
    let heard = checkpoint::heard(&db, "probe", 0).await.unwrap();
    assert_eq!(heard[0]["spoken"], "heard");
    s.reposition = true;
    s.record_played(&db, 0, 6500, &json!({"base":0,"ack":9}))
        .await
        .unwrap();
    let heard = checkpoint::heard(&db, "probe", 0).await.unwrap();
    assert_eq!(heard[0]["spoken"], "hidden beginning");
}

#[tokio::test]
async fn continuous_renders_holes_before_any_playback_and_remembers_a_seek() {
    let db = delivery_db().await;
    sqlx::query("UPDATE jobs SET continuous=1, minutes=3")
        .execute(&db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO parts(job,n,script) VALUES('probe',2,'final')")
        .execute(&db)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE parts SET pcm=zeroblob(96000), samples=48000, verified=1,voice=? WHERE n!=1",
    )
    .bind(ONE)
    .execute(&db)
    .await
    .unwrap();
    let (out, mut rx) = mpsc::channel(32);
    let mut s = Story {
        id: "probe".into(),
        model: ONE.into(),
        continuous: true,
        ..Default::default()
    };
    s.resume_continuous(&db, &out, 2, 5000, true).await.unwrap();
    assert_eq!(s.n, 1);
    assert!(s.replay.is_none() && s.active_reading());
    s.prepare_reconnect(false);
    s.recovered(&db, &out).await.unwrap();
    assert!(s.active_reading());
    assert_eq!(s.render_start, Some((2, 5000)));
    s.script = "closing".into();
    s.prepare_reading();
    s.sent_at = None;
    s.words = "closing".into();
    s.pcm = vec![5; 96000];
    s.release(&out, 0).unwrap();
    s.finish(&db, &out).await.unwrap();
    assert!(s.continuous_playback());
    assert_eq!(s.replay.as_ref().unwrap().section, 2);
    assert_eq!(s.replay.as_ref().unwrap().offset, 5000);
    assert!(!s.interrupted);
    while let Ok(frame) = rx.try_recv() {
        let packet: Value = serde_json::from_str(frame.to_text().unwrap()).unwrap();
        assert!(packet.get("pcm").is_none() && packet["state"] != "Paused");
    }
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT offset FROM jobs")
            .fetch_one(&db)
            .await
            .unwrap(),
        0
    );
}

#[tokio::test]
async fn fast_verified_reading_fits_the_request_and_keeps_the_same_clock_after_resume() {
    let db = delivery_db().await;
    sqlx::query("UPDATE jobs SET continuous=1,minutes=4")
        .execute(&db)
        .await
        .unwrap();
    // Section lengths measured in a live four-minute Hindi narration.
    let lengths = [1_037_522usize, 1_134_722, 1_169_764, 1_176_963];
    for (n, samples) in lengths.iter().enumerate() {
        sqlx::query("INSERT OR REPLACE INTO parts(job,n,script,voice,samples,pcm,verified) VALUES('probe',?,'test',?,?,zeroblob(?),1)")
            .bind(n as i64).bind(ONE).bind(*samples as i64).bind((2*samples) as i64)
            .execute(&db).await.unwrap();
    }
    let (out, mut rx) = mpsc::channel(16);
    let mut s = Story {
        id: "probe".into(),
        model: ONE.into(),
        continuous: true,
        ..Default::default()
    };
    s.advance_render(&db, &out).await.unwrap();
    let frame = rx.try_recv().unwrap();
    let first: Value = serde_json::from_str(frame.to_text().unwrap()).unwrap();
    let seconds = first["durationSeconds"].as_f64().unwrap();
    assert!((216.0..=240.0).contains(&seconds), "only {seconds} seconds");
    let ratio = first["ratio"].as_f64().unwrap();
    let mut heard = 0usize;
    for (i, samples) in lengths.into_iter().enumerate() {
        assert!((first["starts"][i].as_f64().unwrap() * 24000. - heard as f64).abs() < 0.01);
        heard += timing::fitted_samples(samples, ratio);
    }
    assert!((seconds * 24000. - heard as f64).abs() < 0.01);
    while rx.try_recv().is_ok() {}
    s.resume_continuous(&db, &out, 2, 12000, false)
        .await
        .unwrap();
    let frame = rx.try_recv().unwrap();
    let resume: Value = serde_json::from_str(frame.to_text().unwrap()).unwrap();
    assert_eq!(resume["base"], 12000);
    assert_eq!(first["starts"], resume["starts"]);
    assert_eq!(first["ratio"], resume["ratio"]);
}

#[tokio::test]
async fn tempo_worker_yields_to_pause_and_cannot_leak_into_a_new_replay() {
    let db = delivery_db().await;
    sqlx::query("UPDATE jobs SET continuous=1,minutes=2,ratio=1.1")
        .execute(&db)
        .await
        .unwrap();
    sqlx::query("UPDATE parts SET pcm=zeroblob(14400),samples=7200,verified=1,voice=?")
        .bind(FOUR)
        .execute(&db)
        .await
        .unwrap();
    let (out, mut rx) = mpsc::channel(16);
    let (priority, _) = mpsc::channel(4);
    let mut s = Story {
        id: "probe".into(),
        model: FOUR.into(),
        continuous: true,
        ..Default::default()
    };
    s.resume_continuous(&db, &out, 0, 0, false).await.unwrap();
    s.pump(&db, &out).await.unwrap();
    assert!(s.replay.as_ref().unwrap().fitting.is_some());
    // Hold a result across the pause so the test is independent of CPU speed.
    let (release, held) = tokio::sync::oneshot::channel();
    s.replay.as_mut().unwrap().fitting = Some(tokio::spawn(async move { held.await.unwrap() }));
    timeout(Duration::from_millis(200), s.pump(&db, &out))
        .await
        .unwrap()
        .unwrap();
    s.pause_continuous(&db, &out, &priority).await.unwrap();
    assert!(s.replay.is_none() && s.cache_paused);
    release.send(vec![9; 14400]).unwrap();
    while let Ok(frame) = rx.try_recv() {
        assert!(!frame.to_text().unwrap().contains("pcm"));
    }
    s.resume_saved_continuous(&db, &out).await.unwrap();
    let mut samples = 0;
    timeout(Duration::from_secs(4), async {
        while samples < 7920 {
            s.pump(&db, &out).await.unwrap();
            while let Ok(frame) = rx.try_recv() {
                let p: Value = serde_json::from_str(frame.to_text().unwrap()).unwrap();
                if let Some(data) = p["pcm"].as_str() {
                    let pcm = B64.decode(data).unwrap();
                    assert!(pcm.iter().all(|&x| x == 0));
                    assert_eq!(p["base"], samples);
                    samples += pcm.len() / 2;
                }
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(samples, 7920);
}

#[tokio::test]
async fn continuous_replay_holds_the_last_packet_until_device_drain_across_reconnect() {
    let db = delivery_db().await;
    sqlx::query("UPDATE jobs SET continuous=1,minutes=2")
        .execute(&db)
        .await
        .unwrap();
    sqlx::query("UPDATE parts SET pcm=zeroblob(14400),samples=7200,verified=1,voice=?")
        .bind(ONE)
        .execute(&db)
        .await
        .unwrap();
    let (out, mut rx) = mpsc::channel(16);
    let mut s = Story {
        id: "probe".into(),
        model: ONE.into(),
        continuous: true,
        waiting: Some(json!({"id":"stream"})),
        ..Default::default()
    };
    s.resume_continuous(&db, &out, 0, 0, false).await.unwrap();
    s.pump(&db, &out).await.unwrap();
    s.prepare_reconnect(false);
    assert!(s.waiting.is_none() && s.continuous_playback());
    s.pump(&db, &out).await.unwrap();
    for _ in 0..4 {
        s.pump(&db, &out).await.unwrap();
    }
    s.playback_ack(&json!({"job":"probe","drained":1}), &out)
        .unwrap();
    s.playback_ack(&json!({"job":"other","drained":2}), &out)
        .unwrap();
    assert!(s.continuous_playback());
    let mut sections = vec![];
    let mut ends = 0;
    while let Ok(frame) = rx.try_recv() {
        let packet: Value = serde_json::from_str(frame.to_text().unwrap()).unwrap();
        if packet["pcm"].is_string() {
            sections.push(packet["section"].as_i64().unwrap());
        }
        if packet["endOfStory"] == 2 {
            ends += 1;
        }
        assert!(packet["storyEnded"] != true);
    }
    assert_eq!(sections, vec![0, 1]);
    assert_eq!(ends, 1);
    for _ in 0..2 {
        s.playback_ack(&json!({"job":"probe","drained":2}), &out)
            .unwrap();
    }
    assert!(!s.continuous_playback());
    assert!(
        rx.try_recv()
            .unwrap()
            .to_text()
            .unwrap()
            .contains("storyEnded")
    );
    assert!(rx.try_recv().is_err());
}

#[test]
fn only_explicit_pause_commands_interrupt_continuous_audio() {
    for text in [
        "रुको।",
        "थोड़ा रुको",
        "रोक दो",
        "Ruk jao",
        "Katha, pause please",
        "stop the story!",
        "एक मिनट रुको।",
        "Please pause the narration",
        "Please pause the story now.",
        "Stop now, please!",
    ] {
        assert!(continuous::pause_request(text), "{text}");
    }
    for text in [
        "हम्म",
        "अच्छा",
        "रुको मत",
        "कहानी मत रोकना",
        "don't stop",
        "bus stop",
        "how do I pause?",
        "Don't stop the story now.",
        "Should we pause the story now?",
        "आगे सुनाओ",
    ] {
        assert!(!continuous::pause_request(text), "{text}");
    }
    for text in [
        "रुकिए मत, आगे सुनाओ।",
        "Please don’t stop the story!",
        "कहानी मत रोको",
        "हाँ अच्छा आगे सुनाओ",
    ] {
        assert!(continuous::keep_request(text), "{text}");
    }
}

#[tokio::test]
async fn reconnect_continues_after_queued_audio_but_saves_only_heard_samples() {
    let db = delivery_db().await;
    sqlx::query("UPDATE jobs SET continuous=1,minutes=2")
        .execute(&db)
        .await
        .unwrap();
    sqlx::query("UPDATE parts SET pcm=zeroblob(48000),samples=24000,verified=1,voice=?")
        .bind(ONE)
        .execute(&db)
        .await
        .unwrap();
    let (out, mut rx) = mpsc::channel(8);
    let mut s = Story {
        model: ONE.into(),
        ..Default::default()
    };
    let mut queued = json!({"job":"probe","voice":ONE,"gen":8,"seq":40,"section":1,"offset":24001,"ratio":1.,"queued":19000});
    let cursor = json!({"job":"probe","gen":7,"section":0,"played":13000,"ack":23});
    assert!(!s.reattach(&db, &out, &queued, &cursor).await.unwrap());
    queued["offset"] = json!(8000);
    assert!(s.reattach(&db, &out, &queued, &cursor).await.unwrap());
    assert_eq!(
        sqlx::query_as::<_, (i64, i64)>("SELECT section,offset FROM jobs")
            .fetch_one(&db)
            .await
            .unwrap(),
        (0, 13000)
    );
    s.pump(&db, &out).await.unwrap();
    assert!(
        rx.try_recv()
            .unwrap()
            .to_text()
            .unwrap()
            .contains("attached")
    );
    let packet: Value = serde_json::from_str(rx.try_recv().unwrap().to_text().unwrap()).unwrap();
    assert_eq!(packet["seq"], 41);
    assert_eq!(packet["gen"], 9);
    assert_eq!(packet["base"], 8000);
    assert_eq!(packet["section"], 1);
    assert!(packet.get("flush").is_none());
    let mut stale = Story {
        model: ONE.into(),
        ..Default::default()
    };
    sqlx::query("UPDATE jobs SET paused=1")
        .execute(&db)
        .await
        .unwrap();
    assert!(!stale.reattach(&db, &out, &queued, &cursor).await.unwrap());
}

#[tokio::test]
async fn provider_outage_keeps_pumping_and_honors_device_pause_and_resume() {
    let db = delivery_db().await;
    sqlx::query("INSERT INTO devices(token,id) VALUES('test-token','device')")
        .execute(&db)
        .await
        .unwrap();
    sqlx::query("UPDATE jobs SET continuous=1,minutes=2")
        .execute(&db)
        .await
        .unwrap();
    sqlx::query("UPDATE parts SET pcm=zeroblob(48000),samples=24000,verified=1,voice=?")
        .bind(ONE)
        .execute(&db)
        .await
        .unwrap();
    let (out, mut rx) = mpsc::channel(16);
    let (high, mut ctrl) = mpsc::channel(4);
    let (browser, mut incoming) = mpsc::channel(4);
    let mut s = Story {
        id: "probe".into(),
        model: ONE.into(),
        continuous: true,
        ..Default::default()
    };
    s.resume_continuous(&db, &out, 0, 0, false).await.unwrap();
    let playback = s.keep_playing(&db, "test-token", &out, &mut ctrl, &mut incoming);
    let user = async {
        let mut requested = false;
        let mut resumed = false;
        let mut heard = false;
        loop {
            let packet: Value =
                serde_json::from_str(rx.recv().await.unwrap().to_text().unwrap()).unwrap();
            if !requested && packet["pcm"].is_string() {
                high.send(json!({"pause":true,"cursor":{"job":"probe","section":0,"played":1832,"gen":packet["gen"],"ack":3}})).await.unwrap();
                requested = true;
            } else if packet["state"] == "Paused" {
                assert_eq!(
                    sqlx::query_as::<_, (bool, i64)>("SELECT paused,offset FROM jobs")
                        .fetch_one(&db)
                        .await
                        .unwrap(),
                    (true, 1832)
                );
                browser.send(json!({"resume":"probe"})).await.unwrap();
                resumed = true;
            } else if resumed && !heard && packet["pcm"].is_string() {
                assert_eq!(packet["base"], 1832);
                heard = true;
            } else if packet["endOfStory"].is_number() {
                assert!(heard);
                browser.send(json!({"drained":packet["endOfStory"],"job":"probe","gen":packet["gen"],"section":1,"played":24000,"ack":4})).await.unwrap();
                break;
            }
        }
    };
    let (result, ()) = timeout(Duration::from_secs(3), async {
        tokio::join!(playback, user)
    })
    .await
    .unwrap();
    result.unwrap();
    assert!(!s.interrupted && !s.cache_active());
    assert_eq!(
        sqlx::query_as::<_, (bool, i64, i64)>("SELECT paused,section,offset FROM jobs")
            .fetch_one(&db)
            .await
            .unwrap(),
        (false, 1, 24000)
    );
}

#[tokio::test]
async fn continuous_device_hears_one_story_through_noise_and_resumes_on_a_real_command() {
    timeout(Duration::from_secs(8),async {
        let d=delivery_db().await;
        sqlx::query("INSERT INTO devices(id,token) VALUES('phone','authorized')").execute(&d).await.unwrap();
        // Play again starts at zero even after the last sample was saved.
        sqlx::query("UPDATE jobs SET continuous=1,minutes=2,section=1,offset=24000").execute(&d).await.unwrap();
        sqlx::query("UPDATE parts SET verified=1,pcm=zeroblob(48000),voice=?,samples=24000").bind(FOUR).execute(&d).await.unwrap();
        let a=App{db:d.clone(),c:reqwest::Client::new(),port:0,failures:Default::default(),pair:Default::default(),remote:String::new(),call:Arc::new(tokio::sync::Semaphore::new(1))};
        let (x,y)=tokio::io::duplex(65536);
        let ws=WebSocketStream::from_raw_socket(x,Role::Client,None).await;
        let mut peer=WebSocketStream::from_raw_socket(y,Role::Server,None).await;
        let (out,mut rx)=mpsc::channel(80);
        let (_hi,mut ctrl)=mpsc::channel(4);
        let (_mic,mut audio)=mpsc::channel(4);
        let (browser,mut incoming)=mpsc::channel(10);
        let task=tokio::spawn(async move{
            let mut s=Story {model:FOUR.into(),..Default::default()};
            session(ws,&a,"authorized",&out,&mut ctrl,&mut audio,&mut incoming,"call",FOUR,&mut String::new(),&mut s).await
        });
        assert!(receive(&mut peer).await["setup"].is_object());
        peer.send(wire(json!({"setupComplete":{}}))).await.unwrap();
        rx.recv().await.unwrap();
        browser.send(json!({"resume":"probe","restart":true})).await.unwrap();
        let next=|frame:B|serde_json::from_str::<Value>(frame.to_text().unwrap()).unwrap();
        assert!(next(rx.recv().await.unwrap())["flush"]==true);
        let first=next(rx.recv().await.unwrap());
        assert_eq!(first["section"],0);
        assert_eq!(first["base"],0);
        browser.send(json!({"job":"probe","section":0,"gen":first["gen"],"played":3500,"ack":1})).await.unwrap();
        for sc in [json!({"interrupted":true}),json!({"inputTranscription":{"text":"रुको मत","finished":true}}),json!({"turnComplete":true})]{
            peer.send(wire(json!({"serverContent":sc}))).await.unwrap();
        }
        peer.send(wire(json!({"toolCall":{"functionCalls":[{"name":"pause_story","id":"false-pause","args":{}}]}}))).await.unwrap();
        let ignored=receive(&mut peer).await;
        assert_eq!(ignored["toolResponse"]["functionResponses"][0]["scheduling"],"SILENT");
        let mut sections=vec![0];
        loop{
            let p=next(rx.recv().await.unwrap());
            assert!(p["flush"]!=true && p["state"]!="Paused");
            if p["pcm"].is_string(){sections.push(p["section"].as_i64().unwrap())}
            if p["endOfStory"].is_number(){break}
        }
        assert_eq!(sections,vec![0,0,0,0,1,1,1,1]);
        peer.send(wire(json!({"serverContent":{"inputTranscription":{"text":"रुको","finished":true}}}))).await.unwrap();
        let pause=next(rx.recv().await.unwrap());
        assert_eq!(pause["state"],"Paused");
        assert_eq!(pause["flush"],true);
        assert_eq!(sqlx::query_as::<_,(i64,i64,bool)>("SELECT section,offset,paused FROM jobs").fetch_one(&d).await.unwrap(),(0,3500,true));
        // This history replay has no live tool to park. Resume must be
        // possible via the transcript alone after the old session was lost.
        peer.send(wire(json!({"serverContent":{"inputTranscription":{"text":"आगे सुनाओ","finished":true}}}))).await.unwrap();
        let resume=next(rx.recv().await.unwrap());
        assert_eq!(resume["base"],3500);
        let pcm=next(rx.recv().await.unwrap());
        assert_eq!(pcm["base"],3500);
        assert_eq!(pcm["section"],0);
        assert!(pcm["seq"].as_u64().unwrap()>8);
        drop(browser);
        task.await.unwrap().unwrap();
    }).await.unwrap();
}

#[tokio::test]
async fn first_voice_packet_bypasses_busy_diagnostics_and_paused_render_never_leaks() {
    let db = delivery_db().await;
    sqlx::query("UPDATE parts SET script='एक बार की बात है।' WHERE n=0")
        .execute(&db)
        .await
        .unwrap();
    sqlx::query("UPDATE jobs SET continuous=1,minutes=2,language='Hindi'")
        .execute(&db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO devices(id,token) VALUES('phone','authorized')")
        .execute(&db)
        .await
        .unwrap();
    let app = App {
        db: db.clone(),
        c: reqwest::Client::new(),
        port: 0,
        failures: Default::default(),
        pair: Default::default(),
        remote: String::new(),
        call: Arc::new(tokio::sync::Semaphore::new(1)),
    };
    let (x, y) = tokio::io::duplex(65536);
    let ws = WebSocketStream::from_raw_socket(x, Role::Client, None).await;
    let mut peer = WebSocketStream::from_raw_socket(y, Role::Server, None).await;
    let (out, mut rx) = mpsc::channel(24);
    let (_hi, mut ctrl) = mpsc::channel(4);
    let (_mic, mut audio) = mpsc::channel(4);
    let (browser, mut incoming) = mpsc::channel(10);
    let task = tokio::spawn(async move {
        let mut s = Story {
            model: FOUR.into(),
            ..Default::default()
        };
        session(
            ws,
            &app,
            "authorized",
            &out,
            &mut ctrl,
            &mut audio,
            &mut incoming,
            "call",
            FOUR,
            &mut String::new(),
            &mut s,
        )
        .await
    });
    let next = |frame: B| serde_json::from_str::<Value>(frame.to_text().unwrap()).unwrap();
    let speech = || {
        wire(
            json!({"serverContent":{"modelTurn":{"parts":[{"inlineData":{"data":"EAAQAA=="}}]},"turnComplete":true}}),
        )
    };
    assert!(receive(&mut peer).await["setup"].is_object());
    // Deliberately hold the only connection across the first audio packet.
    let held = db.acquire().await.unwrap();
    peer.send(wire(json!({"setupComplete":{}}))).await.unwrap();
    assert_eq!(next(rx.recv().await.unwrap())["ready"], true);
    peer.send(speech()).await.unwrap();
    let first = timeout(Duration::from_millis(500), rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(next(first)["pcm"], "EAAQAA==");
    assert_eq!(next(rx.recv().await.unwrap())["turnEnd"], true);
    drop(held);
    browser.send(json!({"resume":"probe"})).await.unwrap();
    timeout(Duration::from_secs(4), async {
        loop {
            let frame = next(rx.recv().await.unwrap());
            assert!(frame.get("pcm").is_none());
            if frame["recordingSection"] == 1 {
                break;
            }
        }
        let reading = receive(&mut peer).await;
        let payload = reading["realtimeInput"]["text"].as_str().unwrap();
        let passage: Value =
            serde_json::from_str(payload.strip_prefix("KATHA_READING ").unwrap()).unwrap();
        assert_eq!(passage["script"], "एक बार की बात है।");
        assert!(
            passage["instruction"]
                .as_str()
                .unwrap()
                .contains("Devanagari")
        );
        peer.send(wire(
            json!({"serverContent":{"inputTranscription":{"text":"थोड़ा रुको","finished":true}}}),
        ))
        .await
        .unwrap();
        loop {
            let frame = next(rx.recv().await.unwrap());
            assert!(frame.get("pcm").is_none());
            if frame["state"] == "Paused" {
                break;
            }
        }
        peer.send(speech()).await.unwrap();
        let ending = next(rx.recv().await.unwrap());
        assert!(ending["turnEnd"] == true && ending.get("pcm").is_none());
        assert_eq!(
            sqlx::query_as::<_, (bool, i64)>("SELECT paused,offset FROM jobs")
                .fetch_one(&db)
                .await
                .unwrap(),
            (true, 0)
        );
        drop(browser);
        task.await.unwrap().unwrap();
    })
    .await
    .unwrap();
}
