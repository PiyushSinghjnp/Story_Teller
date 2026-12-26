//! Keyless Exa MCP discovery. No agent credentials or raw speech are sent.
use super::*;

fn results(body: &str) -> Vec<Value> {
    let frame = body
        .lines()
        .filter_map(|s| s.strip_prefix("data:"))
        .find(|s| s.contains("\"result\""))
        .unwrap_or(body);
    let Ok(v) = serde_json::from_str::<Value>(frame) else {
        return vec![];
    };
    let mut out = vec![];
    if v["result"]["isError"] == true {
        return out;
    }
    for item in v["result"]["content"].as_array().into_iter().flatten() {
        let Some(text) = item["text"].as_str() else {
            continue;
        };
        for entry in text.split("Title: ").skip(1).take(8) {
            let mut lines = entry.lines();
            let Some(title) = lines.next().map(str::trim) else {
                continue;
            };
            let Some(mut url) = lines
                .next()
                .and_then(|s| s.strip_prefix("URL: "))
                .and_then(|s| Url::parse(s.trim()).ok())
            else {
                continue;
            };
            if title.is_empty()
                || title.len() > 600
                || publisher(&url).is_none()
                || url.as_str().len() > 1800
            {
                continue;
            }
            url.set_fragment(None);
            let evidence = lines
                .filter(|s| !s.starts_with("Published:") && !s.starts_with("Author:"))
                .flat_map(str::split_whitespace)
                .take(160)
                .collect::<Vec<_>>()
                .join(" ");
            out.push(json!({"title":title,"url":url.as_str(),"engine":"Exa","edition":"Web search excerpt","evidence":evidence.chars().take(850).collect::<String>()}));
        }
    }
    out
}

pub(super) async fn search(q: &str) -> Vec<Value> {
    if std::env::var("KATHA_EXA").as_deref() == Ok("0") {
        return vec![];
    }
    let result=tokio::time::timeout(Duration::from_secs(7),async {
        let mut r=reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).build().ok()?
            .post("https://mcp.exa.ai/mcp").header("Accept","application/json, text/event-stream")
            .json(&json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"web_search_exa","arguments":{"query":format!("{q} -site:wikipedia.org"),"numResults":5}}}))
            .send().await.ok()?.error_for_status().ok()?;
        let mut bytes=Vec::new();
        while let Some(chunk)=r.chunk().await.ok()?{
            if bytes.len()+chunk.len()>500_000{return None}
            bytes.extend_from_slice(&chunk);
        }
        Some(results(std::str::from_utf8(&bytes).ok()?))
    }).await;
    result.ok().flatten().unwrap_or_default()
}

#[test]
fn parses_search_frames() {
    let v = json!({"result":{"content":[{"text":"Title: A chapter\nURL: https://example.org/chapter\nHighlights: Source material\nTitle: Wikipedia\nURL: https://en.wikipedia.org/wiki/Test\nText: Test"}]}});
    for body in [v.to_string(), format!("event: message\ndata: {v}\n\n")] {
        let rows = results(&body);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["url"], "https://example.org/chapter");
    }
}
