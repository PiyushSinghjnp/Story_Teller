use super::*;

// Real writer state machine and storage. Only the network replies are fixtures.
fn reply(prompt: &str, data: &Value) -> String {
    if prompt.starts_with("Write ONE flowing") {
        let prior = data["prior"].as_str().unwrap();
        if prior == "The boat reached shore." {
            return json!({"paragraphs":[]}).to_string();
        }
        if data["editing"].is_null() {
            return json!({"paragraphs":["A short opening.","Another moment follows."]})
                .to_string();
        }
        let n = prior[1..]
            .split_once('x')
            .unwrap()
            .0
            .parse::<usize>()
            .unwrap()
            + 1;
        let words = data["targetWords"].as_u64().unwrap() / 2;
        let paragraphs = [n, n + 1].map(|section| {
            format!(
                "{}.",
                (0..words)
                    .map(|i| format!("w{section}x{i}"))
                    .collect::<Vec<_>>()
                    .join(" ")
            )
        });
        return json!({"paragraphs":paragraphs}).to_string();
    }
    if prompt.starts_with("Check first and second") {
        let evidence = json!({"evidence":[{"event":"The crew continued","passage":1}]});
        return json!({"decision":"accept","first":evidence,"second":evidence}).to_string();
    }
    if prompt.starts_with("Edit a chronological") {
        assert_eq!(data["count"], 3);
        assert_eq!(data["previous"], "The boat reached shore.");
        return json!({"scenes":[
            {"action":"The rope is secured","passage":1},
            {"action":"The cargo is unloaded","passage":1},
            {"action":"The crew gathers","passage":1}
        ]})
        .to_string();
    }
    if prompt.starts_with("Independently check") {
        return json!({"decision":"repeat","quote":"The boat reached shore."}).to_string();
    }
    if prompt.starts_with("Verify and edit") {
        if data["context"]["assignment"]["beats"][0] == "Land the boat" {
            return json!({"valid":false,"issue":"overlap"}).to_string();
        }
        assert!(
            !data["prose"]
                .as_str()
                .unwrap()
                .contains("The boat reached shore.")
        );
        return json!({"valid":true,"sceneOnly":true,"evidence":[{"event":"The expedition continued","passage":1}],"memory":{}}).to_string();
    }
    assert!(prompt.starts_with("Write one section"));
    let section = data["section"].as_i64().unwrap();
    let length = data["targetWords"].as_i64().unwrap();
    let prose = (0..length)
        .map(|i| format!("w{section}x{i}"))
        .collect::<Vec<_>>()
        .join(" ");
    format!("The boat reached shore. {prose}.")
}

#[tokio::test]
async fn recover_overlap_and_publish_remaining_nineteen_sections() {
    let db = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    sqlx::migrate!().run(&db).await.unwrap();
    let app = App {
        db: db.clone(),
        c: reqwest::Client::new(),
        port: 0,
        failures: Default::default(),
        pair: Default::default(),
        remote: String::new(),
        call: Arc::new(tokio::sync::Semaphore::new(1)),
    };
    let mut events = vec!["Land the boat".to_owned()];
    events.extend((2..=18).map(|i| format!("moment{i}")));
    let plan = json!({"beginning":"Arrival","events":events,"ending":"Home","sceneEvidence":vec![1;20],"sources":[{"sourceId":1,"evidence":"The boat reached shore. They secured the rope, unloaded the cargo and gathered the crew."}]});
    sqlx::query("INSERT INTO jobs(id,request,minutes,writer,status,owner,language,wpm,fiction,brief,plan) VALUES('resume','Expedition',20,'fixture','writing','owner','English',145,0,'{}',?)").bind(plan.to_string()).execute(&db).await.unwrap();
    sqlx::query("INSERT INTO parts(job,n,script) VALUES('resume',0,'The boat reached shore.')")
        .execute(&db)
        .await
        .unwrap();
    let r = sqlx::query("SELECT * FROM jobs")
        .fetch_one(&db)
        .await
        .unwrap();
    TEST_WRITER
        .scope(reply, write_generated(&app, &r, "fixture".into()))
        .await
        .unwrap();
    let scripts: Vec<String> = sqlx::query_scalar("SELECT script FROM parts ORDER BY n")
        .fetch_all(&db)
        .await
        .unwrap();
    assert_eq!(scripts.len(), 20);
    let pairs: i64 =
        sqlx::query_scalar("SELECT count(*) FROM parts WHERE evidence LIKE '%The crew continued%'")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(pairs, 18);
    let memory: String = sqlx::query_scalar("SELECT memory FROM jobs")
        .fetch_one(&db)
        .await
        .unwrap();
    let state: Value = serde_json::from_str(&memory).unwrap();
    assert_eq!(state["throughSection"], 20);
    assert_eq!(state["timeline"].as_array().unwrap().len(), 19);
    assert_eq!(scripts[0], "The boat reached shore.");
    for (i, script) in scripts.iter().enumerate().skip(1) {
        assert!(script.starts_with(&format!("w{}x0 ", i + 1)));
        assert!(!script.contains("reached shore"));
    }
    let raw: String = sqlx::query_scalar("SELECT plan FROM jobs")
        .fetch_one(&db)
        .await
        .unwrap();
    let revised: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(
        revised["schedule"][1]["scene"]["beats"][0],
        "The rope is secured"
    );
    assert_eq!(revised["schedule"][19]["scene"]["beats"][0], "Home");
}

#[tokio::test]
#[ignore = "Uses NVIDIA quota for the next section of an isolated live test"]
async fn replay_failed_review() {
    assert_eq!(std::env::var("KATHA_LIVE_CHECK").as_deref(), Ok("yes"));
    let home = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap());
    let file = std::path::PathBuf::from(std::env::var_os("KATHA_REPLAY_DB").unwrap());
    let db = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(file)
                .read_only(true),
        )
        .await
        .unwrap();
    let row = sqlx::query("SELECT * FROM jobs WHERE status='failed' AND plan IS NOT NULL")
        .fetch_one(&db)
        .await
        .unwrap();
    let id: &str = row.get("id");
    let mut parts: Vec<(String, i64)> =
        sqlx::query_as("SELECT script,samples FROM parts WHERE job=? ORDER BY n")
            .bind(id)
            .fetch_all(&db)
            .await
            .unwrap();
    let minutes: i64 = row.get("minutes");
    let plan: Value = serde_json::from_str(row.get("plan")).unwrap();
    let brief: Value = serde_json::from_str(row.get("brief")).unwrap();
    let req: &str = row.get("request");
    let request = format!("{req}\nStory preferences {brief}");
    let mut memory = row.get::<Option<String>, _>("memory").unwrap_or_default();
    if std::env::var_os("KATHA_REPLAY_OPENING").is_some() {
        parts.clear();
        memory.clear();
    }
    let key = storage::vault(
        home.join("Katha/nvidia.dpapi")
            .to_string_lossy()
            .into_owned(),
        None,
    )
    .await
    .unwrap();
    let c = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let n = parts.len() as i64;
    let (rate, target) = timing::pace(minutes, row.get("wpm"), &parts);
    let data = json!({"request":request,"brief":brief,"fiction":false,"plan":plan,"assignment":assignment(&plan,n,minutes),"memory":memory,"previous":parts.last().map_or("",|p|&p.0),"section":n+1,"total":minutes,"language":row.get::<&str,_>("language"),"targetWpm":rate,"targetWords":target,"final":n+1==minutes});
    if std::env::var_os("KATHA_REPLAY_FOCUS").is_some() {
        let v = focused_continuation(
            &c,
            &key,
            row.get("writer"),
            &data,
            &progression::History::from_parts(&parts),
        )
        .await
        .expect("review provider")
        .expect("verified continuation");
        println!(
            "Section {} accepted, {} claims",
            n + 1,
            v["claims"].as_array().unwrap().len()
        );
        if std::env::var_os("KATHA_SHOW_TEST_SCRIPT").is_some() {
            println!("{}", v["script"])
        }
        return;
    }
    if std::env::var_os("KATHA_REPLAY_PAIR").is_some() {
        let mut data = data;
        if progression::needs_review(&plan, minutes)
            && let Some(revised) =
                progression::redirect(&c, &key, row.get("writer"), &data, "outline")
                    .await
                    .unwrap()
        {
            data["assignment"] = assignment(&revised, n, minutes);
            data["plan"] = revised;
        }
        eprintln!("assignment {}", data["assignment"]);
        let pair = sequence::pair(
            &c,
            &key,
            row.get("writer"),
            &data,
            &progression::History::from_parts(&parts),
        )
        .await
        .unwrap()
        .expect("two accepted passages");
        for draft in pair {
            let script = draft["script"].as_str().unwrap();
            println!(
                "Accepted {} words for {} target, {} citations",
                script.split_whitespace().count(),
                target,
                draft["claims"].as_array().unwrap().len()
            );
            if std::env::var_os("KATHA_SHOW_TEST_SCRIPT").is_some() {
                println!("{script}")
            }
        }
        return;
    }
    let draft = verified_section(
        &c,
        &key,
        row.get("writer"),
        data,
        &progression::History::from_parts(&parts),
    )
    .await
    .unwrap();
    let text = draft["script"].as_str().unwrap();
    println!(
        "Section {} accepted. Words {}/{}; claims {}",
        n + 1,
        text.split_whitespace().count(),
        target,
        draft["claims"].as_array().unwrap().len()
    );
    assert!(!progression::History::from_parts(&parts).repeated(text));
    if std::env::var_os("KATHA_SHOW_TEST_SCRIPT").is_some() {
        println!("{text}");
    }
}

#[test]
fn overlap_requires_words_actually_narrated() {
    let quote = json!({"decision":"repeat","quote":"The boat reached shore."});
    assert!(!confirmed_overlap("", &quote));
    assert!(!confirmed_overlap(
        "They proposed sailing to shore.",
        &quote
    ));
    assert!(confirmed_overlap("The boat reached shore.", &quote));
    assert!(!confirmed_overlap(
        "The boat reached shore.",
        &json!({"decision":"repeat","quote":"shore"})
    ));
}

#[test]
fn passage_boundaries_keep_sentence_context() {
    let text = format!(
        "{}Only the captain could see the signal. They followed the river.",
        "earlier ".repeat(32)
    );
    let plan = json!({"sources":[{"evidence":text}],"sceneEvidence":[1,2,2],"beginning":"Introduction","events":["Signal"],"ending":"Return"});
    let passages = source_passages(&plan["sources"]);
    let mut data = json!({"section":2,"total":3,"assignment":assignment(&plan,1,3),"plan":plan});
    data["boundary"] = progression::boundary(&data);
    let scene = progression::scene(&data, &passages);
    assert_eq!(
        scene["sceneEvidence"][0]["sentenceStart"],
        "earlier ".repeat(32) + "Only the captain could"
    );
    assert_eq!(scene["sceneEvidence"][0]["id"], 2);
    assert_eq!(
        passages[1]["text"],
        "see the signal. They followed the river."
    );
}

#[tokio::test]
async fn adjudicate_disputed_scene_without_mistaking_plan_for_action() {
    let previous = "The crew proposed rowing across.";
    let plan = json!({"beginning":previous,"events":["The crew rows across"],"ending":"They arrive","sources":[{"sourceId":1,"evidence":"The crew rowed together across the river."}],"sceneEvidence":[1,1,1]});
    let data = json!({"plan":plan,"previous":previous,"section":2,"total":3,"final":false,"assignment":assignment(&plan,1,3),"language":"English","targetWords":10,"fiction":false});
    let history = progression::History::from_parts(&[(previous.into(), 0)]);
    for issue in ["overlap", "missing", "contradiction"] {
        let mut input = data.clone();
        input["language"] = json!(issue);
        let c = reqwest::Client::new();
        let result=TEST_WRITER.scope(|prompt,d|{
            if prompt.starts_with("Write one section"){return "They dipped their oars and rowed steadily across the river.".into()}
            if prompt.starts_with("Verify and edit"){
                assert!(d["context"].get("memory").is_none());
                assert_eq!(d["currentAction"][0],"The crew rows across");
                return match d["context"]["language"].as_str().unwrap(){
                    "missing"=>json!({"valid":true}),
                    "contradiction"=>json!({"valid":true,"sceneOnly":true,"correctedScript":"They all saw a light only the captain could see."}),
                    _=>json!({"valid":false,"issue":"overlap"})
                }.to_string()
            }
            assert!(prompt.starts_with("Independently check"));
            assert_eq!(d["alreadySpoken"],"The crew proposed rowing across.");
            if d["draft"].as_str().unwrap().contains("captain"){
                return json!({"decision":"revise","revisionHint":"Conflicting visibility."}).to_string()
            }
            json!({"decision":"advance","evidence":[{"event":"The crew rowed","passage":1}]}).to_string()
        },verified_section(&c,"test","fixture",input,&history)).await;
        if issue == "contradiction" {
            assert!(result.is_err())
        } else {
            assert_eq!(result.unwrap()["claims"][0]["sourceId"], 1)
        }
    }
}

#[tokio::test]
async fn opening_audit_rejects_a_summary_before_the_equipment_is_ready() {
    let plan = json!({"beginning":"The expedition crossed the sea","events":["Prepare the boat","Sail away"],"ending":"Reach home","sources":[{"sourceId":1,"evidence":"They agreed to cross the sea. They prepared the boat, sailed and reached home."}],"sceneEvidence":[1,1,1,1]});
    let data = json!({"plan":plan,"section":1,"total":4,"language":"English","fiction":false,"assignment":assignment(&plan,0,4),"targetWords":10,"previous":"","openingCandidate":"The crew had sailed away and already reached home."});
    let draft=TEST_WRITER.scope(|prompt,input|{
        if prompt.starts_with("Write one section"){
            assert_eq!(input["reservedActions"][0],"Prepare the boat");
            assert_eq!(input["dueNow"],false);
            return "The crew agreed to cross the sea together at last.".into()
        }
        if prompt.starts_with("Verify and edit"){
            return json!({"valid":true,"sceneOnly":true,"evidence":[{"event":"Agreement","passage":1}]}).to_string()
        }
        assert!(prompt.starts_with("Independently check"));
        assert_eq!(input["reservedActions"][2],"Reach home");
        if input["draft"].as_str().unwrap().contains("reached home"){
            return json!({"decision":"revise","revisionHint":"Begin before departure"}).to_string()
        }
        json!({"decision":"advance","evidence":[{"event":"Agreement","passage":1}]}).to_string()
    },verified_section(&reqwest::Client::new(),"test","fixture",data,&progression::History::default())).await.unwrap();
    assert_eq!(
        draft["script"],
        "The crew agreed to cross the sea together at last."
    );
}

#[tokio::test]
async fn rate_limited_writer_waits_without_blocking_or_resetting_progress() {
    let db = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    sqlx::migrate!().run(&db).await.unwrap();
    sqlx::query(
        "INSERT INTO jobs(id,status,owner,section,offset) VALUES('a','writing','one',16,440)",
    )
    .execute(&db)
    .await
    .unwrap();
    let limit = "Rate limit or quota (429) retry after 120s";
    assert!(!defer_writer(&db, "a", "other", limit).await.unwrap());
    assert!(
        !defer_writer(&db, "a", "one", "Quota exhausted (429)")
            .await
            .unwrap()
    );
    assert!(defer_writer(&db, "a", "one", limit).await.unwrap());
    assert!(claim(&db, "other").await.unwrap().is_none());
    sqlx::query("INSERT INTO jobs(id) VALUES('b')")
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(
        claim(&db, "other")
            .await
            .unwrap()
            .unwrap()
            .get::<String, _>("id"),
        "b"
    );
    sqlx::query("UPDATE jobs SET lease=0 WHERE id='a'")
        .execute(&db)
        .await
        .unwrap();
    let r = claim(&db, "next").await.unwrap().unwrap();
    assert_eq!(
        (r.get::<i64, _>("section"), r.get::<i64, _>("offset")),
        (16, 440)
    );
    assert!(!defer_writer(&db, "a", "next", limit).await.unwrap());
    let timeout = "NVIDIA timed out waiting for response";
    assert!(!defer_writer(&db, "a", "next", timeout).await.unwrap());
    assert!(defer_writer(&db, "b", "other", timeout).await.unwrap());
    assert!(!transient("Invalid credential (401)"));
    assert!(!transient("NVIDIA filtered the response"));
    assert!(!transient("Manuscript failed review."));
    assert!(transient("Provider unavailable (503)"));
}

#[test]
fn long_story_can_recover_when_first_sixteen_sections_run_short() {
    let heard = vec![("word ".repeat(130), 738 * 24000 / 16); 16];
    let (rate, target) = timing::pace(20, 170, &heard);
    let seconds = 738 + 4 * target * 60 / rate;
    assert!((1080..=1260).contains(&seconds));
}

#[tokio::test]
async fn renewal_never_blocks_an_inflight_publication() {
    let db = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    sqlx::migrate!().run(&db).await.unwrap();
    sqlx::query("INSERT INTO jobs(id,owner,status,minutes) VALUES('doc','mine','writing',1)")
        .execute(&db)
        .await
        .unwrap();
    let publish = async {
        let mut tx = db.begin().await.unwrap();
        sqlx::query("INSERT INTO parts(job,n,script) VALUES('doc',0,'Once.')")
            .execute(&mut *tx)
            .await
            .unwrap();
        // The only connection is busy when the first heartbeat tries to write.
        tokio::time::sleep(Duration::from_millis(900)).await;
        tx.commit().await.unwrap();
    };
    assert!(
        tokio::time::timeout(
            Duration::from_secs(3),
            with_lease(&db, "doc", "mine", publish)
        )
        .await
        .unwrap()
        .is_some()
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM parts")
            .fetch_one(&db)
            .await
            .unwrap(),
        1
    );
    sqlx::query("UPDATE jobs SET owner='other'")
        .execute(&db)
        .await
        .unwrap();
    assert!(
        tokio::time::timeout(
            Duration::from_secs(3),
            with_lease(&db, "doc", "mine", std::future::pending::<()>())
        )
        .await
        .unwrap()
        .is_none()
    );
}
