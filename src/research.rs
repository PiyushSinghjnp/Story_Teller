use crate::*;
use futures_util::StreamExt;
use reqwest::Url;
use scraper::{Html, Selector};

fn publisher(url: &Url) -> Option<&str> {
    let host = url.domain()?;
    let domain = psl::domain_str(host)?;
    (url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && !host.ends_with('.')
        && !host.split('.').any(|part| {
            matches!(
                part,
                "wikipedia"
                    | "wikimedia"
                    | "duckduckgo"
                    | "localhost"
                    | "internal"
                    | "local"
                    | "onion"
                    | "bing"
            )
        }))
    .then_some(domain)
}
async fn fetch(url: Url) -> Option<String> {
    let host = url.domain()?;
    let addr = tokio::net::lookup_host((host, 443))
        .await
        .ok()?
        .find(|a| match a.ip() {
            std::net::IpAddr::V4(ip) => {
                !ip.is_private()
                    && !ip.is_loopback()
                    && !ip.is_link_local()
                    && !ip.is_documentation()
                    && !matches!(
                        ip.octets(),
                        [0 | 224..=255, ..]
                            | [100, 64..=127, ..]
                            | [192, 0, ..]
                            | [192, 88, 99, ..]
                            | [198, 18..=19, ..]
                    )
            }
            _ => false,
        })?;
    let client = reqwest::Client::builder()
        .no_proxy()
        .resolve(host, addr)
        .https_only(true)
        .user_agent("Katha/0.1 (personal reading assistant; Windows)")
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(8))
        .build()
        .ok()?;
    let mut r = client.get(url).send().await.ok()?;
    if r.status() != 200
        || !r
            .headers()
            .get("content-type")?
            .to_str()
            .ok()?
            .starts_with("text/")
    {
        return None;
    }
    let mut bytes = vec![];
    while let Some(chunk) = r.chunk().await.ok()? {
        if bytes.len() + chunk.len() > 1_500_000 {
            return None;
        }
        bytes.extend_from_slice(&chunk)
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}
fn clean(el: scraper::ElementRef<'_>) -> String {
    el.text()
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ")
}
fn results(html: &str) -> Vec<Value> {
    let doc = Html::parse_document(html);
    let row = Selector::parse(".result").unwrap();
    let link = Selector::parse("a.result__a").unwrap();
    let snippet = Selector::parse(".result__snippet").unwrap();
    let mut seen = std::collections::HashSet::new();
    doc.select(&row).filter_map(|r|{
        let a=r.select(&link).next()?;
        let mut url=Url::parse("https://duckduckgo.com/").ok()?.join(a.attr("href")?).ok()?;
        if url.domain()==Some("duckduckgo.com"){
            url=Url::parse(&url.query_pairs().find(|(k,_)|k=="uddg")?.1).ok()?
        }
        url.set_fragment(None);
        let domain=publisher(&url)?;
        let title=clean(a);
        let text=clean(r.select(&snippet).next()?);
        if url.as_str().len()>1800 || title.is_empty() || title.len()>600 || text.len()<35 || !seen.insert(domain.to_string()){return None}
        Some(json!({"title":title,"url":url.as_str(),"evidence":text.chars().take(600).collect::<String>(),"edition":"Web search excerpt"}))
    }).take(6).collect()
}
async fn duck(q: &str, news: bool) -> Vec<Value> {
    let mut url = Url::parse("https://html.duckduckgo.com/html/").unwrap();
    url.query_pairs_mut()
        .append_pair("q", &format!("{q} -site:wikipedia.org"));
    if news {
        url.query_pairs_mut().append_pair("df", "w");
    }
    let Some(html) = fetch(url).await else {
        return vec![];
    };
    tokio::task::spawn_blocking(move || results(&html))
        .await
        .unwrap_or_default()
}
async fn enrich(mut row: Value) -> Value {
    if let Some(url) = row["url"]
        .as_str()
        .and_then(|s| Url::parse(s).ok())
        .filter(|u| publisher(u).is_some())
        && let Some(html) = fetch(url).await
        && let Ok(body) = tokio::task::spawn_blocking(move || {
            let doc = Html::parse_document(&html);
            let sel = Selector::parse("p,article li,main li,article h2,main h2").unwrap();
            doc.select(&sel)
                .filter(|e| {
                    !e.ancestors()
                        .filter_map(scraper::ElementRef::wrap)
                        .any(|x| {
                            matches!(
                                x.value().name(),
                                "nav" | "footer" | "aside" | "form" | "script" | "style"
                            )
                        })
                })
                .map(clean)
                .filter(|t| t.len() > 24)
                .collect::<Vec<_>>()
                .join("\n")
                .chars()
                .take(3200)
                .collect::<String>()
        })
        .await
        && body.len() > 160
    {
        row["evidence"] = json!(format!(
            "{}\n{}",
            row["evidence"].as_str().unwrap_or_default(),
            body
        ));
        row["edition"] = json!("Web search excerpt and page text");
    }
    row
}
pub async fn retrieve(q: &str, related: Option<&str>, news: bool) -> Result<Value, String> {
    let mut found = tokio::time::timeout(Duration::from_secs(10), search(q, news))
        .await
        .unwrap_or_default();
    if found.len() < 3
        && let Some(other) = related
    {
        found.extend(
            tokio::time::timeout(Duration::from_secs(10), search(other, news))
                .await
                .unwrap_or_default(),
        )
    }
    let mut domains = std::collections::HashSet::new();
    let rows = found
        .into_iter()
        .filter(|r| {
            r["url"]
                .as_str()
                .and_then(|s| Url::parse(s).ok())
                .and_then(|u| publisher(&u).map(String::from))
                .is_some_and(|d| domains.insert(d))
        })
        .take(4)
        .collect::<Vec<_>>();
    if rows.len() < 2 {
        return Err(
            "Web search could not find two usable publishers. Try a different search.".into(),
        );
    }
    let out = futures_util::stream::iter(rows.into_iter().map(|r| async {
        tokio::time::timeout(Duration::from_secs(5), enrich(r.clone()))
            .await
            .unwrap_or(r)
    }))
    .buffered(4)
    .collect::<Vec<_>>()
    .await;
    Ok(json!(out))
}

#[test]
fn diverse_sources() {
    let mut html = String::new();
    for u in [
        "https://hi.wikipedia.org/page",
        "https://wikipedia.org",
        "https://127.0.0.1",
        "http://example.org",
        "https://www.example.co.in/a",
        "https://blog.example.co.in/b",
        "//duckduckgo.com/l/?uddg=https%3A%2F%2Ftest.org%2Fc",
    ] {
        html.push_str(&format!(r#"<div class="result"><a class="result__a" href="{u}">Title</a><p class="result__snippet">A search result with enough evidence for this fixture.</p></div>"#));
    }
    let rows = results(&html);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1]["url"], "https://test.org/c");
}
fn rss(xml: &str) -> Vec<Value> {
    xml.split("<item>").skip(1).take(12).filter_map(|item|{
        let item=item.split_once("</item>")?.0;
        let field=|name:&str|{
            let raw=item.split_once(&format!("<{name}>"))?.1.split_once(&format!("</{name}>"))?.0;
            Some(clean(Html::parse_fragment(raw).root_element()))
        };
        let url=Url::parse(&field("link")?).ok()?;
        publisher(&url)?;
        let title=field("title")?;
        let text=field("description")?;
        if url.as_str().len()>1800 || title.is_empty() || title.len()>600 || text.len()<35{return None}
        Some(json!({"title":title,"url":url.as_str(),"evidence":text.chars().take(600).collect::<String>(),"edition":"Web search excerpt"}))
    }).collect()
}
async fn search(q: &str, news: bool) -> Vec<Value> {
    let mut rows = duck(q, news).await;
    if rows.len() < 3 {
        let mut url = Url::parse("https://www.bing.com/search").unwrap();
        url.query_pairs_mut()
            .append_pair("q", &format!("{q} -site:wikipedia.org"))
            .append_pair("format", "rss");
        if news {
            url.query_pairs_mut().append_pair("filters", "ex1:\"ez2\"");
        }
        if let Some(xml) = fetch(url).await {
            rows.extend(
                tokio::task::spawn_blocking(move || rss(&xml))
                    .await
                    .unwrap_or_default(),
            );
        }
    }
    rows
}
#[test]
fn rss_excludes_wikipedia() {
    let xml = "<item><title>A</title><link>https://en.wikipedia.org/wiki/A</link><description>A long enough description of an article</description></item>";
    assert!(rss(xml).is_empty());
    assert_eq!(
        rss(&xml.replace("en.wikipedia.org", "example.com")).len(),
        1
    );
}
