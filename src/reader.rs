//! A disposable Chromium page. Browser networking is blackholed; only
//! intercepted read requests approved and fetched by Rust can succeed.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::SinkExt;
use std::{path::PathBuf, process::Stdio};
use tokio::{
    process::Command,
    time::{Instant, sleep, timeout},
};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, tungstenite::Message};

type Socket = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;
static SLOT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

fn binary() -> Option<PathBuf> {
    let mut candidates = vec![];
    for dir in ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"] {
        if let Some(d) = std::env::var_os(dir) {
            for path in [
                "Microsoft/Edge/Application/msedge.exe",
                "Google/Chrome/Application/chrome.exe",
            ] {
                candidates.push(PathBuf::from(&d).join(path));
            }
        }
    }
    #[cfg(not(windows))]
    candidates.extend(["/usr/bin/chromium", "/usr/bin/google-chrome"].map(PathBuf::from));
    candidates.into_iter().find(|p| p.is_file())
}

async fn send(ws: &mut Socket, id: u64, method: &str, params: Value) -> Option<()> {
    ws.send(Message::Text(
        json!({"id":id,"method":method,"params":params})
            .to_string()
            .into(),
    ))
    .await
    .ok()
}

async fn connect(profile: &std::path::Path) -> Option<Socket> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .ok()?;
    loop {
        sleep(Duration::from_millis(80)).await;
        let Ok(file) = tokio::fs::read_to_string(profile.join("DevToolsActivePort")).await else {
            continue;
        };
        let Some(port) = file.lines().next().and_then(|s| s.parse::<u16>().ok()) else {
            continue;
        };
        let Ok(r) = client
            .get(format!("http://127.0.0.1:{port}/json/list"))
            .send()
            .await
        else {
            continue;
        };
        let targets: Value = r.json().await.ok()?;
        let Some(t) = targets
            .as_array()?
            .iter()
            .find(|v| v["type"] == "page" && v["url"] == "about:blank")
        else {
            continue;
        };
        let id = t["id"].as_str()?;
        if !id.bytes().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let config = tokio_tungstenite::tungstenite::protocol::WebSocketConfig::default()
            .max_message_size(Some(8_000_000));
        return Some(
            tokio_tungstenite::connect_async_with_config(
                format!("ws://127.0.0.1:{port}/devtools/page/{id}"),
                Some(config),
                true,
            )
            .await
            .ok()?
            .0,
        );
    }
}
fn permitted(base: &Url, url: &Url, kind: &str, method: &str) -> bool {
    method == "GET"
        && url.origin() == base.origin()
        && publisher(url).is_some()
        && url.as_str().len() <= 1600
        && matches!(kind, "Script" | "Fetch" | "XHR" | "Stylesheet")
        && ![
            "logout",
            "login",
            "delete",
            "checkout",
            "account",
            "subscribe",
        ]
        .iter()
        .any(|s| url.path().to_lowercase().contains(s))
}
pub(super) fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
fn accessible(nodes: &[Value]) -> String {
    let mut html = String::new();
    for node in nodes.iter().take(12000) {
        if node["ignored"] == true {
            continue;
        }
        let Some(name) = node["name"]["value"].as_str() else {
            continue;
        };
        if name.is_empty() || name.len() > 40000 {
            continue;
        }
        let name = escape(name);
        match node["role"]["value"].as_str() {
            Some("StaticText") => html.push_str(&format!("<p>{name}</p>")),
            Some("link") => {
                if let Some(u) = node["properties"]
                    .as_array()
                    .and_then(|p| p.iter().find(|v| v["name"] == "url"))
                    .and_then(|v| v["value"]["value"].as_str())
                    && u.len() < 1800
                {
                    html.push_str(&format!("<a href=\"{}\">{name}</a>", escape(u)));
                }
            }
            _ => {}
        }
        if html.len() > 500_000 {
            break;
        }
    }
    html
}

async fn snapshot(profile: &std::path::Path, base: &Url, html: String) -> Option<String> {
    let mut ws = connect(profile).await?;
    send(
        &mut ws,
        1,
        "Fetch.enable",
        json!({"patterns":[{"urlPattern":"*"}]}),
    )
    .await?;
    send(&mut ws, 2, "Accessibility.enable", json!({})).await?;
    send(&mut ws, 3, "Page.enable", json!({})).await?;
    let mut document = Some(html);
    let mut idle = None;
    let mut seq = 10;
    let mut requests = 0;
    let mut remaining = 4_000_000;
    let mut scrolled = false;
    loop {
        let event = tokio::select! {
            value=ws.next()=>value?.ok()?,
            _=tokio::time::sleep_until(idle.unwrap_or_else(|| Instant::now()+Duration::from_secs(15))),if idle.is_some()=>{
                if !scrolled {
                    scrolled=true;
                    send(&mut ws,6,"Input.dispatchMouseEvent",json!({"type":"mouseWheel","x":250,"y":300,"deltaX":0,"deltaY":650})).await?;
                    idle=Some(Instant::now()+Duration::from_millis(400));
                }else{
                    send(&mut ws,7,"Accessibility.getFullAXTree",json!({})).await?;
                    idle=None;
                }
                continue
            }
        };
        if !event.is_text() {
            continue;
        }
        let v: Value = serde_json::from_slice(&event.into_data()).ok()?;
        if v["id"] == 1 {
            if v["error"].is_object() {
                return None;
            }
            send(&mut ws, 4, "Page.navigate", json!({"url":base.as_str()})).await?;
        }
        if v["id"] == 7 {
            return Some(accessible(v["result"]["nodes"].as_array()?));
        }
        if v["method"] == "Page.domContentEventFired" && document.is_none() {
            idle = Some(Instant::now() + Duration::from_millis(950));
        }
        if v["method"] != "Fetch.requestPaused" {
            continue;
        }
        let p = &v["params"];
        let rid = &p["requestId"];
        let url = Url::parse(p["request"]["url"].as_str()?).ok()?;
        let kind = p["resourceType"].as_str()?;
        seq += 1;
        if seq > 160 {
            return None;
        }
        let resource = if kind == "Document" && url == *base {
            document
                .take()
                .map(|s| ("text/html".to_string(), s.into_bytes()))
        } else if requests < 12
            && remaining > 0
            && permitted(base, &url, kind, p["request"]["method"].as_str()?)
        {
            requests += 1;
            let data = timeout(Duration::from_secs(2), download(url, true))
                .await
                .ok()
                .flatten();
            data.filter(|(_, bytes)| bytes.len() <= remaining)
        } else {
            None
        };
        if let Some((mime, bytes)) = resource {
            remaining = remaining.saturating_sub(bytes.len());
            let csp = "default-src 'none'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; connect-src 'self'; worker-src 'none'; frame-src 'none'; base-uri 'none'; form-action 'none'; sandbox allow-scripts allow-same-origin";
            let mut headers =
                vec![json!({"name":"Content-Type","value":format!("{mime}; charset=utf-8")})];
            if kind == "Document" {
                headers.push(json!({"name":"Content-Security-Policy","value":csp}));
            }
            send(&mut ws,seq,"Fetch.fulfillRequest",json!({"requestId":rid,"responseCode":200,"responseHeaders":headers,"body":STANDARD.encode(bytes)})).await?;
            if idle.is_some() {
                idle = Some(Instant::now() + Duration::from_millis(600));
            }
        } else {
            send(
                &mut ws,
                seq,
                "Fetch.failRequest",
                json!({"requestId":rid,"errorReason":"BlockedByClient"}),
            )
            .await?;
        }
    }
}
pub(super) async fn render(base: &Url, html: String) -> Option<String> {
    publisher(base)?;
    if std::env::var("KATHA_BROWSER").as_deref() == Ok("0") {
        return None;
    }
    let permit = SLOT.try_acquire().ok()?;
    // The owner task kills the process and disposes the profile even when
    // the lookup is cancelled while a CDP command is pending.
    let (mut tx, rx) = tokio::sync::oneshot::channel();
    let base = base.clone();
    tokio::spawn(async move {
        let _permit = permit;
        let result = run_browser(&base, html, &mut tx).await;
        let _ = tx.send(result);
    });
    rx.await.ok()?
}
async fn run_browser(
    base: &Url,
    html: String,
    tx: &mut tokio::sync::oneshot::Sender<Option<String>>,
) -> Option<String> {
    let profile = tempfile::Builder::new()
        .prefix("katha-reader-")
        .tempdir()
        .ok()?;
    let mut cmd = Command::new(binary()?);
    cmd.kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .arg(format!("--user-data-dir={}", profile.path().display()))
        .args([
            "--headless=new",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-background-networking",
            "--disable-sync",
            "--disable-extensions",
            "--mute-audio",
            "--disable-quic",
            "--disable-component-update",
            "--disable-features=Translate",
            "--disable-breakpad",
            "--proxy-server=http://127.0.0.1:1",
            "--proxy-bypass-list=<-loopback>",
            "--host-resolver-rules=MAP * ~NOTFOUND",
            "--force-webrtc-ip-handling-policy=disable_non_proxied_udp",
            "--remote-debugging-address=127.0.0.1",
            "--remote-debugging-port=0",
            "about:blank",
        ]);
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    let mut child = cmd.spawn().ok()?;
    let result = tokio::select! {
        _=tx.closed()=>None,
        _=child.wait()=>None,
        value=timeout(Duration::from_secs(11),snapshot(profile.path(),base,html))=>value.ok().flatten()
    };
    let _ = child.kill().await;
    sleep(Duration::from_millis(200)).await;
    result
}

#[test]
fn broker_restricts_requests() {
    let base = Url::parse("https://example.org/book").unwrap();
    assert!(permitted(
        &base,
        &base.join("chapter.js").unwrap(),
        "Script",
        "GET"
    ));
    for u in [
        "https://localhost/api",
        "https://127.0.0.1/",
        "https://other.example.org/data",
        "https://example.org/logout",
        "file:///private",
    ] {
        assert!(!permitted(&base, &Url::parse(u).unwrap(), "Fetch", "GET"));
    }
    assert!(!permitted(&base, &base, "Fetch", "POST"));
}
#[tokio::test]
#[ignore = "launches installed Chromium with a disposable profile"]
async fn rendered_chapter() {
    let u = Url::parse("https://example.org/book").unwrap();
    let html = r#"<html><body><main></main><script>setTimeout(()=>document.querySelector("main").innerHTML='<p>Vishnu and Brahma discover a luminous pillar of fire.</p><a href="/chapter7">Chapter 7 Brahma and Vishnu</a>',100)</script></body></html>"#;
    let result = render(&u, html.into())
        .await
        .expect("no accessibility snapshot");
    assert!(
        result.contains("luminous pillar"),
        "missing rendered paragraph"
    );
    assert!(
        result.contains("https://example.org/chapter7"),
        "missing dynamic chapter"
    );
}
