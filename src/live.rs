use crate::lookup::Lookup;
use crate::protocol::*;
use crate::*;
use axum::extract::ws::{Message as B, WebSocket};
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use futures_util::{SinkExt, StreamExt};
use tokio::{
    sync::mpsc,
    time::{Instant, timeout},
};
use tokio_tungstenite::tungstenite::Message;
#[path = "checkpoint.rs"]
mod checkpoint;
type Out = mpsc::Sender<B>;
fn send(tx: &Out, v: Value) -> anyhow::Result<()> {
    tx.try_send(B::Text(v.to_string().into()))
        .map_err(|_| anyhow::anyhow!("Client too slow"))
}
pub async fn run(a: App, t: String, socket: WebSocket) {
    let (mut sink, mut stream) = socket.split();
    let (out, mut rx) = mpsc::channel::<B>(128);
    let (hi, mut ctrl) = mpsc::channel(16);
    let (mic, mut audio) = mpsc::channel(12);
    let (input, mut incoming) = mpsc::channel(32);
    let sender = tokio::spawn(async move {
        while let Some(m) = rx.recv().await {
            if !matches!(
                timeout(Duration::from_secs(4), sink.send(m)).await,
                Ok(Ok(()))
            ) {
                break;
            }
        }
    });
    let listener = tokio::spawn(async move {
        while let Some(Ok(m)) = stream.next().await {
            match m {
                B::Binary(b) if b.len() <= 3200 => {
                    if mic.try_send(b).is_err() {
                        let _ = input.try_send(json!({"event":"drop"}));
                    }
                }
                B::Text(s) => {
                    if let Ok(v) = serde_json::from_str::<Value>(&s) {
                        let q = if v["mute"].is_boolean() || v["cut"] == true {
                            &hi
                        } else {
                            &input
                        };
                        if q.send(v).await.is_err() {
                            break;
                        }
                    }
                }
                B::Close(_) => break,
                _ => {}
            }
        }
    });
    let id = uid();
    let model: String = sqlx::query_scalar("SELECT voice FROM prefs")
        .fetch_one(&a.db)
        .await
        .unwrap_or_default();
    let mut handle = String::new();
    let mut story = Story {
        model: model.clone(),
        ..Default::default()
    };
    let mut attempt = 0;
    let _permit = a.call.try_acquire();
    let err = if _permit.is_err() {
        Some("Call already active".to_string())
    } else if !voice(&model) {
        Some("Choose a supported voice model".into())
    } else if let Ok(k) = secret("google", None).await
        && !k.is_empty()
    {
        loop {
            let result = connect(
                &a,
                &t,
                &out,
                &mut ctrl,
                &mut audio,
                &mut incoming,
                &id,
                &model,
                &k,
                &mut handle,
                &mut story,
            )
            .await;
            match result {
                Ok(()) => break None,
                Err(e) => {
                    let reason = e.to_string();
                    if !matches!(reason.as_str(), "Disconnected" | "GoAway" | "Network")
                        || attempt >= 3
                        || ctrl.is_closed()
                    {
                        break Some(reason);
                    }
                    attempt += 1;
                    event(&a.db, "live", "reconnect", &model, &id).await;
                    let _ = send(
                        &out,
                        json!({"state":"Reconnecting","flush":true,"working":false}),
                    );
                    let _ = story.checkpoint(&a.db).await;
                    story.invalidate();
                    tokio::time::sleep(Duration::from_millis(
                        (300 << attempt) + u64::from(uuid::Uuid::new_v4().as_bytes()[0]),
                    ))
                    .await;
                    while audio.try_recv().is_ok() {}
                }
            }
        }
    } else {
        Some("Save Gemini key in Settings".into())
    };
    if let Some(e) = err {
        let msg = if [
            "Session",
            "Setup timeout",
            "Disconnected",
            "GoAway",
            "Network",
            "Client too slow",
            "Save Gemini",
            "Choose a supported",
            "Call already",
            "Invalid credential",
            "Access denied",
            "Model unavailable",
            "Rate limit",
            "Quota exhausted",
            "Provider error",
            "Live closed WS",
            "Request rejected",
            "Provider unavailable",
        ]
        .iter()
        .any(|p| e.starts_with(p))
        {
            &e
        } else {
            "Session error"
        };
        let _ = send(&out, json!({"error":msg}));
        event(&a.db, "live", msg, &model, &id).await;
    }
    let _ = story.checkpoint(&a.db).await;
    listener.abort();
    drop(out);
    let _ = sender.await;
    event(&a.db, "live", "ended", &model, &id).await;
}
#[derive(Default)]
struct Story {
    model: String,
    precise: bool,
    retry: u8,
    replay: Option<Replay>,
    id: String,
    n: i64,
    waiting: Option<Value>,
    script: String,
    pcm: Vec<u8>,
    words: String,
    suffix: Option<String>,
    generation: u64,
    discard: bool,
    interrupted: bool,
    playing_story: bool,
    muted: bool,
    seq: u64,
    done: bool,
}
impl Story {
    // Close a nonblocking section wait without requesting a spoken reaction.
    fn take_floor(&mut self, priority: &mpsc::Sender<Message>) -> anyhow::Result<()> {
        self.interrupted = true;
        if let Some(f) = self.waiting.take() {
            let mut ack = response(&f, json!({"paused":true}));
            ack["toolResponse"]["functionResponses"][0]["scheduling"] = json!("SILENT");
            priority.try_send(wire(ack))?;
        }
        Ok(())
    }
    fn invalidate(&mut self) {
        self.replay = None;
        self.playing_story = false;
        self.retry = 0;
        self.generation += 1;
        self.script.clear();
        self.pcm.clear();
        self.words.clear();
        self.suffix = None;
        self.waiting = None;
        self.done = false
    }
    async fn finish(&mut self, d: &SqlitePool, out: &Out) -> anyhow::Result<()> {
        if self.waiting.is_some() && !self.script.is_empty() && !self.discard && !self.interrupted {
            let count = self.script.split_whitespace().count();
            // Even at 480 wpm this cannot be a full reading. A model can close a
            // turn after a short acknowledgement or return no audio at all.
            if self.pcm.is_empty()
                || (count >= 12
                    && self.pcm.len() / 2 < count * 3000
                    && !timing::matches(&self.script, &self.words)
                    && timing::remaining(&self.script, &self.words).is_none())
            {
                self.script.clear();
                self.words.clear();
                self.pcm.clear();
                self.suffix = None;
                if self.retry == 0 {
                    self.retry = 1;
                    event(d, "audio", "retry short reading", &self.model, &self.id).await;
                    send(
                        out,
                        json!({"notice":"Incomplete reading. Retrying the same passage."}),
                    )?;
                } else {
                    sqlx::query("UPDATE jobs SET paused=1 WHERE id=? AND status!='cancelled'")
                        .bind(&self.id)
                        .execute(d)
                        .await?;
                    self.retry = 0;
                    send(
                        out,
                        json!({"state":"Paused","notice":"Reading incomplete after retry. Resume to try this passage again."}),
                    )?;
                }
                return Ok(());
            }
        }
        if !self.script.is_empty() && !self.pcm.is_empty() {
            let pcm = std::mem::take(&mut self.pcm);
            let script = std::mem::take(&mut self.script);
            let words = std::mem::take(&mut self.words);
            let (ok, tail, words) = tokio::task::spawn_blocking(move || {
                let ok = timing::matches(&script, &words);
                let tail = if !ok {
                    timing::remaining(&script, &words)
                } else {
                    None
                };
                (ok, tail, words)
            })
            .await?;
            if !self.precise
                && self.retry == 0
                && self.waiting.is_some()
                && let Some(rest) = tail
            {
                self.retry = 1;
                self.pcm = pcm;
                self.words = words + " ";
                self.suffix = Some(rest);
                event(d, "audio", "repair missing tail", &self.model, &self.id).await;
                return Ok(());
            }

            let len = pcm.len() / 2;
            if self.precise && !ok && self.retry < 1 {
                self.retry += 1;
                send(
                    out,
                    json!({"notice":"Transcript mismatch. Retrying this section once."}),
                )?;
                return Ok(());
            }
            self.retry = 0;
            sqlx::query("UPDATE parts SET samples=?,pcm=?,verified=?,voice=?,prefix_pcm=NULL,prefix_voice=NULL,prefix_words=NULL WHERE job=? AND n=?")
                .bind(len as i64)
                .bind((ok || self.precise).then_some(pcm))
                .bind(ok)
                .bind(&self.model)
                .bind(&self.id)
                .bind(self.n)
                .execute(d)
                .await?;
            send(out, json!({"verified":ok,"samples":len,"section":self.n}))?;
            self.n += 1;
            self.done = true;
            if self.precise {
                let target: i64 = sqlx::query_scalar("SELECT minutes FROM jobs WHERE id=?")
                    .bind(&self.id)
                    .fetch_one(d)
                    .await?;
                if self.n == target {
                    self.render_complete(d, out).await?;
                }
            }
        }
        Ok(())
    }
    async fn tool(
        &mut self,
        f: &Value,
        d: &SqlitePool,
        out: &Out,
        call: &str,
    ) -> anyhow::Result<Option<Value>> {
        let name = f["name"].as_str().unwrap_or("");
        let args = &f["args"];
        if matches!(name, "start_story" | "replace_story") {
            if args["minutes"]
                .as_i64()
                .is_none_or(|v| !(1..=120).contains(&v))
            {
                return Ok(Some(
                    json!({"needs_duration":true,"ask":"Ask how many minutes, between 1 and 120, in the listener's language. Keep the topic and wait."}),
                ));
            }
            let nonce = format!("{}:{}", call, f["id"].as_str().unwrap_or("missing"));
            match jobs::enqueue(d, &nonce, args).await {
                Ok(id) => {
                    self.invalidate();
                    self.interrupted = false;
                    self.id = id;
                    self.n = 0;
                    self.precise = sqlx::query_scalar("SELECT precise FROM jobs WHERE id=?")
                        .bind(&self.id)
                        .fetch_one(d)
                        .await?;
                    event(d, "story", "handoff", "", call).await;
                    send(
                        out,
                        json!({"job":self.id,"flush":true,"working":false,"state":"Preparing"}),
                    )?;
                    self.waiting = Some(f.clone());
                    return Ok(Some(
                        json!({"accepted":self.id,"delivery":"script follows automatically"}),
                    ));
                }
                Err(e) => return Ok(Some(json!({"error":e}))),
            }
        }
        if self.id.is_empty() {
            self.id = sqlx::query_scalar(
                "SELECT id FROM jobs WHERE status!='cancelled' ORDER BY created DESC LIMIT 1",
            )
            .fetch_optional(d)
            .await?
            .unwrap_or_default()
        }
        let Some(row) = sqlx::query("SELECT * FROM jobs WHERE id=? AND status!='cancelled'")
            .bind(&self.id)
            .fetch_optional(d)
            .await?
        else {
            return Ok(Some(json!({"error":"No active story"})));
        };
        let section: i64 = row.get("section");
        match name {
            "next_section" | "resume_story" | "seek_story" => {
                if name != "next_section" {
                    self.interrupted = false;
                    self.invalidate();
                    self.n = section;
                    self.precise = row.get("precise");
                    if name == "seek_story" {
                        let shift = args["seconds"].as_i64().unwrap_or(0).clamp(-7200, 7200);
                        self.n = args["chapter"]
                            .as_i64()
                            .map(|x| x.saturating_sub(1))
                            .unwrap_or(section + shift / 60)
                            .clamp(0, row.get::<i64, _>("minutes") - 1);
                    }
                    sqlx::query("UPDATE jobs SET paused=0 WHERE id=?")
                        .bind(&self.id)
                        .execute(d)
                        .await?;
                    let offset = if name == "resume_story" {
                        row.get("offset")
                    } else {
                        0
                    };
                    if self.restore_prefix(d, out, offset).await? {
                        self.waiting = Some(f.clone());
                        return Ok(None);
                    }
                    if self.replay(d, out, self.n, offset, false).await? {
                        if self.replay.is_some() {
                            self.waiting = Some(f.clone());
                            return Ok(None);
                        }
                        return Ok(Some(json!({"paused":true,"stay_silent":true})));
                    }
                    send(
                        out,
                        json!({"flush":true,"working":false,"state":"Preparing","notice":"Restarting at the closest section boundary"}),
                    )?;
                } else if self.interrupted || row.get::<bool, _>("paused") {
                    return Ok(Some(json!({"paused":true})));
                }
                if self.waiting.is_some() {
                    return Ok(Some(json!({"pending":true})));
                }
                self.waiting = Some(f.clone());
                return Ok(None);
            }
            "cancel_story" | "pause_story" => {
                self.invalidate();
                sqlx::query(if name == "pause_story" {
                    "UPDATE jobs SET paused=1 WHERE id=?"
                } else {
                    "UPDATE jobs SET status='cancelled',paused=1 WHERE id=?"
                })
                .bind(&self.id)
                .execute(d)
                .await?;
                send(out, json!({"flush":true,"working":false,"state":"Paused"}))?;
            }
            "source_question" => {
                let heard: Vec<String> = sqlx::query_scalar(
                    "SELECT script FROM parts WHERE job=? AND n<? ORDER BY n DESC LIMIT 3",
                )
                .bind(&self.id)
                .bind(section)
                .fetch_all(d)
                .await?;
                return Ok(Some(json!({"lastCompleted":heard})));
            }
            "inspect_story" => {
                return Ok(Some(
                    json!({"status":row.get::<String,_>("status"),"section":section+1}),
                ));
            }
            _ => return Ok(Some(json!({"error":"Unknown action"}))),
        }
        Ok(Some(json!({"ok":true})))
    }
}
#[allow(clippy::too_many_arguments)]
async fn connect(
    a: &App,
    t: &str,
    out: &Out,
    ctrl: &mut mpsc::Receiver<Value>,
    audio: &mut mpsc::Receiver<axum::body::Bytes>,
    incoming: &mut mpsc::Receiver<Value>,
    id: &str,
    model: &str,
    key: &str,
    handle: &mut String,
    s: &mut Story,
) -> anyhow::Result<()> {
    send(out, json!({"state":"Connecting","model":model}))?;
    let (ws, _) = timeout(
        Duration::from_secs(12),
        tokio_tungstenite::connect_async(request(key)?),
    )
    .await
    .map_err(|_| anyhow::anyhow!("Network"))?
    .map_err(|e| match e {
        tokio_tungstenite::tungstenite::Error::Http(r) => {
            anyhow::anyhow!(classify(r.status().as_u16(), ""))
        }
        _ => anyhow::anyhow!("Network"),
    })?;
    session(ws, a, t, out, ctrl, audio, incoming, id, model, handle, s).await
}
#[allow(clippy::too_many_arguments)]
async fn session<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin>(
    ws: tokio_tungstenite::WebSocketStream<T>,
    a: &App,
    t: &str,
    out: &Out,
    ctrl: &mut mpsc::Receiver<Value>,
    audio: &mut mpsc::Receiver<axum::body::Bytes>,
    incoming: &mut mpsc::Receiver<Value>,
    id: &str,
    model: &str,
    handle: &mut String,
    s: &mut Story,
) -> anyhow::Result<()> {
    let d = &a.db;
    let (mut sink, mut source) = ws.split();
    let (priority, mut high) = mpsc::channel(16);
    let (frames, mut low) = mpsc::channel(12);
    let (flush, mut clear) = mpsc::channel::<()>(2);
    let writer = async move {
        loop {
            let m = tokio::select! {biased;Some(())=clear.recv()=>{while low.try_recv().is_ok(){}continue},x=high.recv()=>x,x=low.recv()=>x};
            let Some(m) = m else { break };
            if !matches!(
                timeout(Duration::from_secs(4), sink.send(m)).await,
                Ok(Ok(()))
            ) {
                break;
            }
        }
    };
    tokio::pin!(writer);
    priority.try_send(wire(setup(model, handle)))?;
    let mut tick = tokio::time::interval(Duration::from_millis(200));
    let start = Instant::now();
    let mut count = 0;
    let mut ready = false;
    let mut first = true;
    let mut lookup = None;
    let mut captions = false;
    let mut seen = std::collections::HashSet::new();
    s.discard = false;
    loop {
        tokio::select! {
        biased;
        v=ctrl.recv()=>{let Some(v)=v else{return Ok(())};
        if let Some(m)=v["mute"].as_bool(){s.muted=m;while audio.try_recv().is_ok(){} if m&&ready{let _=flush.try_send(());priority.try_send(wire(json!({"realtimeInput":{"audioStreamEnd":true}})))?;}}
        if v["cut"]==true{
        let cur=&v["cursor"];
        if cur["job"]==s.id && let (Some(n),Some(pos))=(cur["section"].as_i64(),cur["played"].as_i64()){cursor(d,&s.id,n,pos).await?;}
        s.checkpoint(d).await?;
        // Provider interruption or turn completion can win the race with
        // the device. A late cut must never discard a new conversational reply.
        let current=v["gen"].as_u64().is_none_or(|g|g==s.generation);
        let cached=s.replay.is_some();
        if !current&&!cached&&!s.playing_story{
          Lookup::cancel(&mut lookup,&priority)?;s.take_floor(&priority)?;
          continue
        }
        Lookup::cancel(&mut lookup,&priority)?;s.take_floor(&priority)?;
        s.discard= !cached && (s.playing_story||current&&v["generating"]==true);
        s.playing_story=false;
        s.invalidate();
        send(out,json!({"flush":true,"working":false,"gen":s.generation,"state":"Listening"}))?;
        event(d,"audio","interruption",model,id).await;
        }}
        _=&mut writer=>anyhow::bail!("Disconnected"),
        found=Lookup::poll(&mut lookup)=>{
            if let Some(job)=lookup.take(){
            let (result,view,code)=match found{
                Ok((data,links))=>(data,links,"delegation complete"),
                Err(reason)=>(json!({"error":reason}),Value::Null,"delegation failed")
            };
            let notice=result["error"].as_str().unwrap_or("").to_owned();
            if !notice.is_empty(){event(d,"task",&notice,model,id).await;}
            priority.try_send(job.answer(result))?;
            send(out,json!({"discovery":view,"notice":notice,"working":false,"delegated":code=="delegation complete"}))?;
            event(d,"research",code,model,id).await;
            }
        },
        v=incoming.recv()=>{let Some(v)=v else{return Ok(())};
        if v["stopTask"]==true{Lookup::cancel(&mut lookup,&priority)?;send(out,json!({"working":false,"notice":""}))?;}
        if let Some(flag)=v["captions"].as_bool(){captions=flag}
        if let Some(text)=v["text"].as_str()&&ready&&!text.trim().is_empty(){Lookup::cancel(&mut lookup,&priority)?;s.checkpoint(d).await?;s.take_floor(&priority)?;s.invalidate();send(out,json!({"flush":true,"working":false,"gen":s.generation}))?;priority.try_send(wire(json!({"realtimeInput":{"text":text}})))?;}
        if let Some(job)=v["resume"].as_str(){s.checkpoint(d).await?;s.take_floor(&priority)?;s.invalidate();s.id=job.to_string();
        if let Some((n,off,precise))=sqlx::query_as::<_,(i64,i64,bool)>("SELECT section,offset,precise FROM jobs WHERE id=? AND status!='cancelled'").bind(job).fetch_optional(d).await?{
        let (n,off)=if v["bookmark"]==true{
        let mark:Option<String>=sqlx::query_scalar("SELECT bookmark FROM jobs WHERE id=?").bind(job).fetch_one(d).await?;
        mark.and_then(|m|{let (n,o)=m.split_once(':')?;Some((n.parse().ok()?,o.parse().ok()?))}).unwrap_or((n,off))
        }else{(n,off)};
        s.n=n;s.precise=precise;s.interrupted=false;
        if !s.replay(d,out,n,off,v["accepted"]==true).await?{send(out,json!({"notice":"No verified audio. Ask Katha to resume at the section start.","boundary":true}))?}}
        }
        if let (Some(job),Some(n),Some(pos))=(v["job"].as_str(),v["section"].as_i64(),v["played"].as_i64())&&job==s.id{cursor(d,job,n,pos).await?;}
        if let Some(e)=v["event"].as_str()&&matches!(e,"capture"|"echo"|"first played"|"drop"|"underrun"|"overrun"){event(d,"audio",e,model,id).await;}
        }
        _=tick.tick()=>{
        count+=1;s.pump(d,out).await?;
        if !ready&&start.elapsed()>Duration::from_secs(15){anyhow::bail!("Setup timeout")}
        if count%5==0{
        if !valid(d,t).await{return Ok(())}
        if !s.id.is_empty()&&!sqlx::query_scalar::<_,bool>("SELECT status!='cancelled' FROM jobs WHERE id=?").bind(&s.id).fetch_optional(d).await?.unwrap_or(false){
        s.take_floor(&priority)?;s.discard= !s.script.is_empty();s.invalidate();s.id.clear();send(out,json!({"flush":true,"working":false,"state":"Listening"}))?;}
        }
        if let Some(f)=s.waiting.clone()&&s.script.is_empty()&&s.replay.is_none(){
        let r=sqlx::query("SELECT status,error,minutes,paused,script,target_wpm,(SELECT coalesce(sum(CASE WHEN prior.samples>0 THEN prior.samples/24000.0 ELSE 60.0 END),0.0) FROM parts prior WHERE prior.job=jobs.id AND prior.n<parts.n) AS before_seconds FROM jobs LEFT JOIN parts ON job=id AND n=? WHERE id=?").bind(s.n).bind(&s.id).fetch_optional(d).await?;
        if let Some(r)=r{
        let result=if r.get::<&str,_>("status")=="cancelled" || r.get::<bool,_>("paused"){json!({"paused":true})}
        else if s.n>=r.get::<i64,_>("minutes"){json!({"finished":true})}
        else if let Some(script)=r.get::<Option<String>,_>("script"){s.playing_story=true;s.script=script;
        let reading=if let Some(rest)=s.suffix.take(){rest}else{s.words.clear();s.pcm.clear();s.script.clone()};
        s.discard=false;
        send(out,json!({"job":s.id,"title":format!("Section {}",s.n+1),"startSeconds":r.get::<f64,_>("before_seconds"),"startSection":s.n,"wpm":r.get::<i64,_>("target_wpm"),"minutes":r.get::<i64,_>("minutes")}))?;
        json!({"script":reading,"retryReading":s.retry>0,"targetWpm":r.get::<i64,_>("target_wpm"),"last":s.n+1==r.get::<i64,_>("minutes")})}
        else if r.get::<&str,_>("status")=="failed"{
        send(out,json!({"notice":r.get::<Option<String>,_>("error").unwrap_or_else(||"Story writing failed".into()),"state":"Listening"}))?;
        json!({"error":r.get::<Option<String>,_>("error")})}
        else{continue};
        let more=result["script"].is_string();
        let finished=result["finished"]==true;
        let mut reply=response(&f,result);
        reply["toolResponse"]["functionResponses"][0]["willContinue"]=json!(more);
        if !more{s.waiting=None;if finished{reply["toolResponse"]["functionResponses"][0]["scheduling"]=json!("SILENT");}}
        priority.try_send(wire(reply))?;
        }}
        }
        m=source.next()=>{
        let Some(Ok(msg))=m else{anyhow::bail!("Disconnected")};
        if let Message::Close(frame)=msg{if let Some(f)=frame{let code=u16::from(f.code);if !matches!(code,1000|1001|1011){anyhow::bail!("Live closed WS {code}")}}anyhow::bail!("Disconnected")}
        if !msg.is_text()&&!msg.is_binary(){continue}
        let v:Value=serde_json::from_slice(&msg.into_data())?;
        if let Some(code)=v["error"]["code"].as_u64(){anyhow::bail!(classify(code as u16,""))}
        if v.get("setupComplete").is_some(){ready=true;send(out,json!({"state":"Listening","ready":true}))?;event(d,"live","connected",model,id).await;}
        if v["sessionResumptionUpdate"]["resumable"]==false{handle.clear()}
        if v["sessionResumptionUpdate"]["resumable"]==true{*handle=v["sessionResumptionUpdate"]["newHandle"].as_str().unwrap_or("").into()}
        if let Some(ids)=v["toolCallCancellation"]["ids"].as_array() && s.waiting.as_ref().is_some_and(|f|ids.contains(&f["id"])){s.waiting=None;}
        if v.get("goAway").is_some(){anyhow::bail!("GoAway")}
        let sc=&v["serverContent"];
        if sc["interrupted"]==true{s.checkpoint(d).await?;Lookup::cancel(&mut lookup,&priority)?;s.take_floor(&priority)?;s.playing_story=false;s.invalidate();s.discard=false;send(out,json!({"flush":true,"working":false,"state":"Listening","notice":"","gen":s.generation}))?;}
        if !s.discard&&s.replay.is_none(){ if captions&&let Some(line)=sc["outputTranscription"]["text"].as_str(){send(out,json!({"caption":line}))?;}
        if let Some(x)=sc["outputTranscription"]["text"].as_str()&&!s.script.is_empty()&&s.words.len()<64000{s.words.push_str(x)}
        if let Some(parts)=sc["modelTurn"]["parts"].as_array(){for p in parts{
        if let Some(b)=p["inlineData"]["data"].as_str(){
        s.playing_story= !s.script.is_empty();
        if first{event(d,"live","first generated",model,id).await;first=false}
        if !s.script.is_empty()&&s.pcm.len()<8500000{s.pcm.extend(B64.decode(b)?)}
        s.seq+=1;
        if !s.precise||s.script.is_empty(){send(out,json!({"pcm":b,"seq":s.seq,"gen":s.generation,"ms":start.elapsed().as_millis(),"job":if s.script.is_empty(){""}else{&s.id},"section":s.n}))?;}
        }}}}
        if sc["turnComplete"]==true{s.playing_story=false;s.discard=false;s.finish(d,out).await?;s.generation+=1;send(out,json!({"turnEnd":true}))?;}
        if let Some(fs)=v["toolCall"]["functionCalls"].as_array(){for f in fs{
        let Some(fid)=f["id"].as_str() else{continue};
        if !seen.insert(fid.to_owned()){continue}
        if f["name"]=="stop_task"||matches!(f["name"].as_str(),Some("replace_story"|"start_story"|"resume_story"|"seek_story"|"cancel_story")){
          Lookup::cancel(&mut lookup,&priority)?;
          send(out,json!({"working":false,"notice":""}))?;
          if f["name"]=="stop_task"{priority.try_send(wire(response(f,json!({"stopped":true}))))?;continue}
        }
        if f["name"]=="list_scripture_stories"||f["name"]=="delegate_task"||f["name"]=="source_question"{
          let mut request=f.clone();
          if f["name"]=="source_question"{
              let data=s.tool(f,d,out,id).await?.unwrap_or(Value::Null);
              request["heard"]=data["lastCompleted"].clone();
          }
          Lookup::cancel(&mut lookup,&priority)?;
          s.take_floor(&priority)?;
          if s.replay.is_some()||s.playing_story{s.checkpoint(d).await?;s.invalidate();send(out,json!({"flush":true,"working":false,"gen":s.generation}))?;}
          lookup=Some(Lookup::start(&request,a,id));
          send(out,json!({"notice":"Working with NVIDIA…","discovery":null,"working":true}))?;
          continue
        }
        if matches!(f["name"].as_str(),Some("pause_story"|"seek_story"|"replace_story"|"start_story")){s.checkpoint(d).await?;}
        if let Some(result)=s.tool(f,d,out,id).await?{
        let accepted=result["accepted"].is_string();
        let pending=result["pending"]==true;
        let mut answer=response(f,result);
        if accepted{answer["toolResponse"]["functionResponses"][0]["willContinue"]=json!(true);}
        if pending{answer["toolResponse"]["functionResponses"][0]["scheduling"]=json!("SILENT");}
        if f["name"]=="next_section"&&s.interrupted{answer["toolResponse"]["functionResponses"][0]["scheduling"]=json!("SILENT");}
        priority.try_send(wire(answer))?;}
        }}
        }
        Some(b)=audio.recv()=>{if ready&&!s.muted&&frames.try_send(wire(json!({"realtimeInput":{"audio":{"data":B64.encode(b),"mimeType":"audio/pcm;rate=16000"}}}))).is_err(){event(d,"audio","drop",model,id).await;}}
        }
    }
}
#[derive(Default)]
struct Replay {
    section: i64,
    offset: usize,
    chunk: Vec<u8>,
    due: Option<Instant>,
    allow_unverified: bool,
    ratio: f64,
}
impl Story {
    async fn replay(
        &mut self,
        d: &SqlitePool,
        out: &Out,
        section: i64,
        offset: i64,
        accepted: bool,
    ) -> anyhow::Result<bool> {
        let Some((voice,ok,ratio,available))=sqlx::query_as::<_,(Option<String>,bool,f64,bool)>("SELECT voice,verified,ratio,pcm IS NOT NULL FROM parts JOIN jobs ON job=id WHERE job=? AND n=? AND status!='cancelled'").bind(&self.id).bind(section).fetch_optional(d).await? else{return Ok(false)};
        if !available || voice.as_deref() != Some(self.model.as_str()) {
            return Ok(false);
        }
        if !accepted && !ok {
            send(
                out,
                json!({"notice":"Transcript mismatch. Accept an unverified replay?","accept":self.id}),
            )?;
            return Ok(true);
        }
        self.generation += 1;
        self.replay = Some(Replay {
            section,
            offset: offset.max(0) as usize,
            allow_unverified: accepted,
            ratio,
            ..Default::default()
        });
        send(
            out,
            json!({"state":"Preparing","flush":true,"working":false,"job":self.id,"gen":self.generation,"base":offset,"accept":""}),
        )?;
        Ok(true)
    }
    async fn pump(&mut self, d: &SqlitePool, out: &Out) -> anyhow::Result<()> {
        let Some(r) = self.replay.as_mut() else {
            return Ok(());
        };
        if r.due.is_some_and(|x| x > Instant::now()) {
            return Ok(());
        }
        if r.chunk.is_empty() {
            let part=sqlx::query_as::<_,(Vec<u8>,bool)>("SELECT pcm,verified FROM parts JOIN jobs ON job=id WHERE job=? AND n=? AND voice=? AND pcm IS NOT NULL AND status!='cancelled'").bind(&self.id).bind(r.section).bind(&self.model).fetch_optional(d).await?;
            if let Some((pcm, ok)) = part
                && (ok || r.allow_unverified)
            {
                let ratio = r.ratio;
                r.chunk = tokio::task::spawn_blocking(move || timing::fit(pcm, ratio)).await?;
                self.generation += 1;
            } else {
                self.n = r.section;
                self.replay = None;
                if self.waiting.is_some() {
                    return Ok(());
                }
                send(
                    out,
                    json!({"turnEnd":true,"notice":"Saved audio ends here."}),
                )?;
                return Ok(());
            }
        }
        let start = (r.offset * 2).min(r.chunk.len());
        let end = (start + 14400).min(r.chunk.len());
        if end > start {
            self.seq += 1;
            send(
                out,
                json!({"pcm":B64.encode(&r.chunk[start..end]),"gen":self.generation,"seq":self.seq,"job":self.id,"section":r.section,"cached":true}),
            )?;
            r.due = Some(
                r.due
                    .unwrap_or_else(|| Instant::now() - Duration::from_millis(600))
                    + Duration::from_secs_f64((end - start) as f64 / 48000.),
            );
        }
        if end == r.chunk.len() {
            r.chunk.clear();
            r.offset = 0;
            r.section += 1;
        } else {
            r.offset = end / 2
        }
        Ok(())
    }
    async fn render_complete(&mut self, d: &SqlitePool, out: &Out) -> anyhow::Result<()> {
        let (total,count,bad,minutes):(i64,i64,i64,i64)=sqlx::query_as("SELECT coalesce(sum(samples),0),count(*),coalesce(sum(1-verified),0),minutes FROM parts JOIN jobs ON job=id WHERE id=? AND voice=? AND pcm IS NOT NULL").bind(&self.id).bind(&self.model).fetch_one(d).await?;
        if count < minutes || total == 0 {
            return Ok(());
        }
        let ratio = minutes as f64 * 1440000. / total as f64;
        let fit = if (0.95..=1.05).contains(&ratio) {
            ratio
        } else {
            1.0
        };
        sqlx::query("UPDATE jobs SET ratio=? WHERE id=?")
            .bind(fit)
            .bind(&self.id)
            .execute(d)
            .await?;
        let duration = total as f64 * fit / 24000.;
        let msg = format!(
            "Measured {:.1}s • target {}s • {} unverified sections",
            duration,
            minutes * 60,
            bad
        );
        if bad > 0 || (ratio - fit).abs() > 0.02 {
            send(out, json!({"state":"Paused","notice":msg,"accept":self.id}))?;
        } else {
            self.replay(d, out, 0, 0, false).await?;
            send(out, json!({"notice":msg}))?
        }
        Ok(())
    }
}
#[cfg(test)]
#[path = "session_tests.rs"]
mod session_tests;
