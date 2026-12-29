use crate::*;
fn header<'a>(h: &'a HeaderMap, n: &str) -> &'a str {
    h.get(n).and_then(|x| x.to_str().ok()).unwrap_or_default()
}
fn loopback(a: &App, o: &str) -> bool {
    o == format!("http://localhost:{}", a.port) || o == format!("http://127.0.0.1:{}", a.port)
}
fn origin(a: &App, h: &HeaderMap) -> bool {
    let o = header(h, "origin");
    (loopback(a, o) || (o.starts_with("https://") && o == a.remote))
        && o.split_once("://")
            .is_some_and(|(_, s)| s == header(h, "host"))
}
// Only direct loopback browsing may bootstrap without an invitation.
// Remote origins and proxied requests always require explicit pairing.
fn local_access(a: &App, h: &HeaderMap) -> bool {
    std::env::var_os("KATHA_REQUIRE_PAIRING").is_none()
        && loopback(a, header(h, "origin"))
        && !h.keys().any(|k| {
            matches!(k.as_str(), "forwarded" | "x-real-ip" | "via")
                || k.as_str().starts_with("x-forwarded-")
                || k.as_str().starts_with("tailscale-")
        })
}
fn cookie(h: &HeaderMap) -> &'static str {
    if header(h, "origin").starts_with("https://") {
        "__Host-katha="
    } else {
        "katha-local="
    }
}
fn token(h: &HeaderMap) -> String {
    digest(
        header(h, "cookie")
            .split(';')
            .find_map(|x| x.trim().strip_prefix(cookie(h)))
            .unwrap_or(""),
    )
}
pub async fn socket(
    State(a): State<App>,
    h: HeaderMap,
    ws: axum::extract::WebSocketUpgrade,
) -> Response {
    let t = token(&h);
    if !origin(&a, &h)
        || !valid(&a.db, &t).await
        || header(&h, "sec-websocket-protocol") != "katha-v1"
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    ws.protocols(["katha-v1"])
        .max_message_size(65536)
        .on_upgrade(move |s| live::run(a, t, s))
}
pub async fn api(State(a): State<App>, h: HeaderMap, Json(v): Json<Value>) -> Response {
    if !origin(&a, &h) || header(&h, "x-katha") != "1" {
        return StatusCode::FORBIDDEN.into_response();
    }
    let op = v["op"].as_str().unwrap_or("");
    let key = token(&h);
    let authorized = valid(&a.db, &key).await;
    let automatic = op == "state" && !authorized && local_access(&a, &h);
    if op == "pair" || automatic {
        sqlx::query("DELETE FROM devices WHERE created<=unixepoch()-2592000")
            .execute(&a.db)
            .await
            .ok();
        let mut code = a.pair.lock().await;
        if !automatic {
            let mut failures = a.failures.lock().await;
            failures.retain(|at| at.elapsed() < Duration::from_secs(60));
            if failures.len() >= 10 {
                return StatusCode::TOO_MANY_REQUESTS.into_response();
            }
            if code.is_empty() || v["code"] != *code {
                failures.push(std::time::Instant::now());
                return StatusCode::UNAUTHORIZED.into_response();
            }
            failures.clear();
        }
        let key = uid();
        if sqlx::query("INSERT INTO devices(token,id) VALUES(?,?)")
            .bind(digest(&key))
            .bind(uid())
            .execute(&a.db)
            .await
            .is_err()
        {
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
        let result = if automatic {
            match action(&a, &digest(&key), "state", &v).await {
                Ok(value) => value,
                Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
            }
        } else {
            code.clear();
            json!({})
        };
        return (
            [(
                "set-cookie",
                format!(
                    "{}{key}; Path=/; HttpOnly; {}SameSite=Strict; Max-Age=2592000",
                    cookie(&h),
                    if header(&h, "origin").starts_with("https://") {
                        "Secure; "
                    } else {
                        ""
                    }
                ),
            )],
            Json(result),
        )
            .into_response();
    }
    if !authorized {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    match action(&a, &key, op, &v).await {
        Ok(x) => Json(x).into_response(),
        Err(e) => {
            let msg = e
                .downcast_ref::<sqlx::Error>()
                .map(|_| "Storage error".to_string())
                .unwrap_or_else(|| e.to_string());
            event(&a.db, "settings", &msg, "", "").await;
            (StatusCode::BAD_REQUEST, Json(json!({"error":msg}))).into_response()
        }
    }
}
async fn configured(p: &str) -> bool {
    secret(p, None).await.is_ok_and(|s| !s.trim().is_empty())
}
// The first eleven history fields are also consumed by older clients.
// A reviewed manuscript, a recording and the listening cursor represent
// different progress. Expose them without returning the draft or PCM.
async fn history(db: &SqlitePool, voice: &str) -> anyhow::Result<Value> {
    let rows = sqlx::query(
        "SELECT id, request, status, section, offset, minutes, error, bookmark, continuous, ratio,
          (SELECT count(*) FROM parts WHERE job=jobs.id) AS published,
          (SELECT coalesce(sum(CASE WHEN samples>0 THEN samples*jobs.ratio/24000.0 ELSE 60.0 END),0.0)
           FROM parts WHERE job=jobs.id AND n<jobs.section) AS elapsed,
          (SELECT coalesce(sum(CASE WHEN samples>0 THEN samples*jobs.ratio/24000.0 ELSE 60.0 END),0.0)
           FROM parts WHERE job=jobs.id AND n<CAST(jobs.bookmark AS INTEGER)) AS marked,
          (SELECT count(*) FROM parts WHERE job=jobs.id AND voice=? AND verified=1
           AND samples>0 AND length(pcm)=samples*2 AND n>=0 AND n<jobs.minutes) AS recorded,
          (SELECT samples FROM parts WHERE job=jobs.id AND n=jobs.minutes-1 AND verified=1) AS last_samples,
          CASE WHEN status IN ('queued','writing') AND json_valid(plan)
            THEN json_extract(plan,'$.partial.done') END AS drafted,
          CASE WHEN status IN ('queued','writing') AND json_valid(plan)
            THEN json_array_length(plan,'$.partial.arc.movements') END AS scenes
         FROM jobs ORDER BY created DESC, rowid DESC"
    ).bind(voice).fetch_all(db).await?;
    Ok(Value::Array(rows.iter().map(|r| {
        let n=r.get::<i64,_>("section");
        let offset=r.get::<i64,_>("offset");
        let minutes=r.get::<i64,_>("minutes");
        let continuous=r.get::<bool,_>("continuous");
        let status=r.get::<&str,_>("status");
        let ended=continuous && status=="ready" && n==minutes-1
            && r.get::<Option<i64>,_>("last_samples").is_some_and(|len|len>0 &&
                offset>=timing::fitted_samples(len as usize,r.get("ratio")) as i64);
        json!([r.get::<&str,_>("id"),r.get::<&str,_>("request"),status,n,offset,minutes,
            r.get::<Option<&str>,_>("error"), r.get::<Option<&str>,_>("bookmark"),
            r.get::<i64,_>("published"),r.get::<f64,_>("elapsed"),r.get::<f64,_>("marked"),
            {"continuous":continuous,"recorded":r.get::<i64,_>("recorded"),"ended":ended,
             "drafted":r.get::<Option<i64>,_>("drafted"),"scenes":r.get::<Option<i64>,_>("scenes")}])
    }).collect()))
}

async fn action(a: &App, key: &str, op: &str, v: &Value) -> anyhow::Result<Value> {
    let d = &a.db;
    let r = sqlx::query("SELECT * FROM prefs").fetch_one(d).await?;
    let voice_id: &str = r.get("voice");
    let writer: &str = r.get("writer");
    let id = v["id"].as_str().unwrap_or("");
    let val = v["value"].as_str().unwrap_or("").trim();
    match op {
        "state" => {
            return Ok(
                json!({"continuous":r.get::<bool,_>("continuous"),"precise":r.get::<bool,_>("precise"),"voice":voice_id,"writer":writer,"style":r.get::<String,_>("style"),"limit":r.get::<i64,_>("limit_min"),"google":configured("google").await,"nvidia":configured("nvidia").await,"device":sqlx::query_scalar::<_,String>("SELECT id FROM devices WHERE token=?").bind(key).fetch_one(d).await?}),
            );
        }
        "playback" => {
            anyhow::ensure!(
                matches!(val, "quick" | "continuous" | "precise"),
                "Invalid playback mode"
            );
            sqlx::query("UPDATE prefs SET precise=?,continuous=?")
                .bind(val == "precise")
                .bind(val == "continuous")
                .execute(d)
                .await?;
        }
        "precise" => {
            anyhow::ensure!(v["value"].is_boolean(), "Invalid duration mode");
            sqlx::query("UPDATE prefs SET precise=?,continuous=0")
                .bind(v["value"].as_bool().unwrap_or(false))
                .execute(d)
                .await?;
        }
        "reset" => {
            sqlx::query("UPDATE prefs SET precise=0,continuous=1,voice='gemini-live-1',writer='',style='Kathavachak',limit_min=120").execute(d).await?;
        }
        "voice" => {
            anyhow::ensure!(
                voice(val) && v["value"] == val,
                "Choose a supported voice model"
            );
            sqlx::query("UPDATE prefs SET voice=?")
                .bind(val)
                .execute(d)
                .await?;
        }
        "writer" | "style" => {
            if op == "writer" {
                let k = secret("nvidia", None).await.map_err(anyhow::Error::msg)?;
                anyhow::ensure!(
                    !k.is_empty()
                        && catalog(&a.c, &k)
                            .await
                            .map_err(anyhow::Error::msg)?
                            .iter()
                            .any(|s| s == val),
                    "Choose a listed writer"
                )
            }
            anyhow::ensure!(!val.is_empty() && val.len() < 180, "Invalid preference");
            sqlx::query(if op == "writer" {
                "UPDATE prefs SET writer=?"
            } else {
                "UPDATE prefs SET style=?"
            })
            .bind(val)
            .execute(d)
            .await?;
        }
        "limit" => {
            let n = v["value"].as_i64().unwrap_or(0);
            anyhow::ensure!((1..=120).contains(&n), "Choose 1–120 minutes");
            sqlx::query("UPDATE prefs SET limit_min=?")
                .bind(n)
                .execute(d)
                .await?;
        }
        "key" => {
            anyhow::ensure!(
                matches!(id, "nvidia" | "google")
                    && val.len() >= 8
                    && val.len() < 512
                    && val.bytes().all(|b| b.is_ascii_graphic()),
                "Invalid key format"
            );
            let result = if id == "google" {
                google(&a.c, val, voice_id)
                    .await
                    .map_err(anyhow::Error::msg)?;
                json!({})
            } else {
                check_key(&a.c, val, writer)
                    .await
                    .map_err(anyhow::Error::msg)?
            };
            secret(id, Some(val.to_owned()))
                .await
                .map_err(anyhow::Error::msg)?;
            return Ok(result);
        }
        "forget" => {
            secret(id, Some(String::new()))
                .await
                .map_err(anyhow::Error::msg)?;
        }
        "catalog" | "test" => {
            let k = secret("nvidia", None).await.map_err(anyhow::Error::msg)?;
            anyhow::ensure!(!k.is_empty(), "Save NVIDIA key first");
            if op == "catalog" {
                return Ok(json!(catalog(&a.c, &k).await.map_err(anyhow::Error::msg)?));
            }
            anyhow::ensure!(!writer.is_empty(), "Select a writer");
            chat(&a.c, &k, writer, "Respond with OK", json!("test"), 32)
                .await
                .map_err(anyhow::Error::msg)?;
        }
        "devices" => {
            return Ok(json!(
                sqlx::query_as::<_, (String, i64)>("SELECT id,created FROM devices")
                    .fetch_all(d)
                    .await?
            ));
        }
        "revoke" => {
            anyhow::ensure!(!id.is_empty(), "Missing device");
            sqlx::query("DELETE FROM devices WHERE id=?")
                .bind(id)
                .execute(d)
                .await?;
        }
        "invite" => {
            let code = uid()[..12].to_owned();
            *a.pair.lock().await = code.clone();
            return Ok(json!(code));
        }
        "history" => return history(d, voice_id).await,
        "sources" => {
            return Ok(json!(
                sqlx::query_as::<_, (i64, String)>(
                    "SELECT n,evidence FROM parts WHERE job=? ORDER BY n"
                )
                .bind(id)
                .fetch_all(d)
                .await?
            ));
        }
        "bookmark" => {
            let r = sqlx::query(
                "UPDATE jobs SET bookmark=section||':'||offset WHERE id=? AND status!='cancelled'",
            )
            .bind(id)
            .execute(d)
            .await?;
            anyhow::ensure!(r.rows_affected() == 1, "Story unavailable");
        }
        "delete" => {
            sqlx::query("DELETE FROM jobs WHERE id=?")
                .bind(id)
                .execute(d)
                .await?;
        }
        "retry" => {
            let updated=sqlx::query("UPDATE jobs SET status='queued',paused=0,error=NULL,owner=NULL,lease=0 WHERE id=? AND status='failed' AND minutes<=? AND writer=?").bind(id).bind(r.get::<i64,_>("limit_min")).bind(writer).execute(d).await?;
            anyhow::ensure!(
                updated.rows_affected() == 1,
                "Check the saved writer and duration limit before retrying a failed story"
            );
        }
        "cancel" => {
            sqlx::query("UPDATE jobs SET status='cancelled',paused=1 WHERE id=?")
                .bind(id)
                .execute(d)
                .await?;
        }
        "events" => {
            return Ok(json!(
                sqlx::query_as::<_, (i64, String, String, String, String)>(
                    "SELECT * FROM events ORDER BY rowid DESC"
                )
                .fetch_all(d)
                .await?
            ));
        }
        "clear" => {
            sqlx::query("DELETE FROM events").execute(d).await?;
        }
        "audio" => {
            anyhow::ensure!(
                matches!(
                    val,
                    "permission denied" | "device changed" | "suspended" | "audio error"
                ),
                "Unknown event"
            );
            event(d, "browser", val, voice_id, "").await;
        }
        _ => anyhow::bail!("Unknown action"),
    }
    Ok(json!({}))
}
