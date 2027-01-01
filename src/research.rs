use crate::*;
use futures_util::StreamExt;
use reqwest::Url;
use scraper::{Html, Selector};
#[path = "discovery.rs"]
mod discovery;
#[path = "pdf.rs"]
pub mod pdf;
#[path = "reader.rs"]
mod reader;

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
                    | "yahoo"
                    | "google"
                    | "googleusercontent"
            )
        }))
    .then_some(domain)
}
async fn fetch(url: Url) -> Option<String> {
    let (_, bytes) = download(url, false).await?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}
fn public_ip(ip: std::net::IpAddr) -> bool {
    match ip {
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
        std::net::IpAddr::V6(ip) => {
            let [first, second, ..] = ip.segments();
            // Global unicast only. Exclude special use, 6to4 and documentation ranges.
            (0x2000..=0x3fff).contains(&first)
                && first != 0x2002
                && !(first == 0x2001 && (second < 0x200 || second == 0xdb8))
                && !(first == 0x3fff && second < 0x1000)
        }
    }
}
async fn download(url: Url, asset: bool) -> Option<(String, Vec<u8>)> {
    let (mime, bytes, _) = retrieve(url, asset).await?;
    Some((mime, bytes))
}
async fn retrieve(mut url: Url, asset: bool) -> Option<(String, Vec<u8>, Url)> {
    let mut hops = 0;
    let mut r = loop {
        let host = url.domain()?;
        let addr =
            tokio::time::timeout(Duration::from_secs(3), tokio::net::lookup_host((host, 443)))
                .await
                .ok()?
                .ok()?
                .find(|a| public_ip(a.ip()))?;
        let client = reqwest::Client::builder()
            .no_proxy()
            .resolve(host, addr)
            .https_only(true)
            .user_agent("Katha/0.1 (personal reading assistant; Windows)")
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(8))
            .build()
            .ok()?;

        let response = client.get(url.clone()).send().await.ok()?;
        if !matches!(response.status().as_u16(), 301 | 302 | 303 | 307 | 308) {
            break response;
        }
        if asset || hops >= 4 {
            return None;
        }
        let next = url
            .join(response.headers().get("location")?.to_str().ok()?)
            .ok()?;
        if next.as_str().len() > 2048 || publisher(&next)? != publisher(&url)? {
            return None;
        }
        hops += 1;
        url = next;
    };
    let mime = r
        .headers()
        .get("content-type")?
        .to_str()
        .ok()?
        .split(';')
        .next()?
        .trim()
        .to_ascii_lowercase();
    let js_asset = asset
        && matches!(
            mime.as_str(),
            "text/javascript" | "application/javascript" | "application/json" | "text/css"
        );
    if r.status() != 200
        || (!js_asset
            && !matches!(
                mime.as_str(),
                "text/html"
                    | "application/xhtml+xml"
                    | "text/plain"
                    | "text/xml"
                    | "application/xml"
                    | "application/rss+xml"
                    | "application/pdf"
            ))
    {
        return None;
    }
    let limit = if !asset && mime == "application/pdf" {
        pdf::LIMIT
    } else {
        1_500_000
    };
    if r.content_length().is_some_and(|n| n > limit as u64) {
        return None;
    }
    let mut bytes = vec![];
    while let Some(chunk) = r.chunk().await.ok()? {
        if bytes.len() + chunk.len() > limit {
            return None;
        }
        bytes.extend_from_slice(&chunk)
    }
    Some((mime, bytes, url))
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
use std::collections::HashSet;

fn terms(text: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric() && !('\u{0900}'..='\u{097f}').contains(&c))
        .filter(|x| {
            x.chars().count() > 2
                && !matches!(
                    *x,
                    "with"
                        | "from"
                        | "and"
                        | "the"
                        | "chapter"
                        | "chapters"
                        | "translation"
                        | "english"
                        | "hindi"
                        | "story"
                        | "stories"
                        | "कहानी"
                        | "कथा"
                        | "अनुसार"
                        | "हिंदी"
                        | "हिन्दी"
                        | "सुनाओ"
                        | "list"
                        | "text"
                        | "full"
                        | "about"
                        | "narrative"
                        | "episodes"
                        | "summary"
                        | "online"
                        | "read"
                        | "what"
                        | "how"
                        | "was"
                        | "are"
                )
        })
        .map(String::from)
        .filter(|x| seen.insert(x.clone()))
        .take(22)
        .collect()
}

fn score(text: &str, keys: &[String]) -> usize {
    let lower = text.to_lowercase();
    keys.iter().filter(|k| lower.contains(k.as_str())).count()
}

fn visible(el: &scraper::ElementRef<'_>) -> bool {
    !std::iter::once(*el)
        .chain(el.ancestors().filter_map(scraper::ElementRef::wrap))
        .any(|x| {
            matches!(
                x.value().name(),
                "nav" | "header" | "footer" | "aside" | "form" | "script" | "style" | "noscript"
            ) || matches!(
                x.attr("role"),
                Some("navigation" | "menu" | "menubar" | "complementary" | "contentinfo")
            ) || x.attr("hidden").is_some()
                || x.attr("aria-hidden") == Some("true")
        })
}

#[derive(Clone, Copy)]
pub(crate) enum PageUse {
    Lookup,
    Story { minimum_words: usize },
}
impl PageUse {
    fn budget(self) -> usize {
        match self {
            Self::Lookup => 3100,
            Self::Story { minimum_words } => minimum_words.saturating_mul(9).clamp(10800, 16000),
        }
    }
}

// A chapter often has an introductory synopsis and a question section
// that retells early events at the end. Remove those before scoring so
// repeated names there cannot displace the middle of the chapter.
#[derive(Default)]
struct Article {
    after_summary: bool,
    start: usize,
    appendix: Option<usize>,
}
impl Article {
    fn appendix_label(text: &str) -> bool {
        // Publisher boilerplate can use a paragraph with CSS styling
        // instead of a semantic heading. Match only a standalone label.
        text.len() < 90
            && matches!(
                text.trim_end_matches([':', '?', '।'])
                    .trim()
                    .to_lowercase()
                    .as_str(),
                "also on this day in history"
                    | "up and coming events"
                    | "upcoming events"
                    | "related articles"
                    | "about the author"
            )
    }
    fn heading(&mut self, text: &str, index: usize) {
        if self.after_summary {
            self.start = index;
            self.after_summary = false;
        }
        match text
            .trim_end_matches([':', '?', '।'])
            .trim()
            .to_lowercase()
            .as_str()
        {
            "in short"
            | "short summary"
            | "summary"
            | "synopsis"
            | "story summary"
            | "संक्षेप में"
            | "सारांश"
                if index <= 4 =>
            {
                self.after_summary = true
            }
            "faq"
            | "faqs"
            | "frequently asked questions"
            | "questions people ask"
            | "common questions"
            | "अक्सर पूछे जाने वाले प्रश्न"
            | "अक्सर पूछे जाने वाले सवाल" => {
                self.appendix.get_or_insert(index);
            }
            _ => {}
        }
    }
    fn body(self, lines: &mut Vec<String>) {
        let end = self.appendix.unwrap_or(lines.len());
        if self.start < end
            && lines[self.start..end]
                .iter()
                .flat_map(|s| s.split_whitespace())
                .nth(179)
                .is_some()
        {
            lines.truncate(end);
            lines.drain(..self.start);
        }
    }
}

// Keep relevant paragraphs with context, in reading order. A long contents
// page or preface should not crowd out the actual passage or its resolution.
fn passages(doc: &Html, keys: &[String], purpose: PageUse) -> String {
    // Some publishers use a plain div for the article and put each
    // action in a list. Keep those in document order, without menus and
    // link-only entries from the surrounding table of contents.
    let sel =
        Selector::parse("p,blockquote,li,h1,h2,h3,h4,td,pre,div.verse,div.translation").unwrap();
    let link = Selector::parse("a[href]").unwrap();
    let mut seen = HashSet::new();
    let mut lines = Vec::new();
    let mut article = Article::default();
    for element in doc.select(&sel).filter(visible).take(2500) {
        if element.select(&sel).next().is_some() {
            continue;
        }
        let text = clean(element);
        if matches!(purpose, PageUse::Story { .. })
            && matches!(element.value().name(), "h1" | "h2" | "h3" | "h4")
        {
            article.heading(&text, lines.len());
        }
        if matches!(purpose, PageUse::Story { .. }) && Article::appendix_label(&text) {
            article.appendix.get_or_insert(lines.len());
        }
        if text.len() < 14
            || (element.value().name() == "li" && element.select(&link).any(|a| clean(a) == text))
            || !seen.insert(text.clone())
        {
            continue;
        }
        let lead = matches!(purpose, PageUse::Story { .. })
            && lines.len() <= 4
            && element.value().name() == "p"
            && (matches!(element.attr("itemprop"), Some("abstract" | "description"))
                || element.attr("data-speakable") == Some("summary")
                || element.value().classes().any(|c| {
                    matches!(
                        c.rsplit(['-', '_']).next(),
                        Some("summary" | "synopsis" | "abstract")
                    )
                }));
        let mut buf = String::new();
        for word in text.split_whitespace().filter(|w| w.len() < 500) {
            if !buf.is_empty() {
                buf.push(' ');
            }
            buf.push_str(word);
            if buf.len() >= 540 {
                lines.push(std::mem::take(&mut buf));
            }
        }
        if !buf.is_empty() {
            lines.push(buf);
        }
        if lead {
            article.start = lines.len();
        }
    }
    if matches!(purpose, PageUse::Story { .. }) {
        article.body(&mut lines);
    }
    rank_lines(lines, keys, purpose.budget())
}
fn rank_lines(lines: Vec<String>, keys: &[String], mut budget: usize) -> String {
    if lines.iter().map(|s| s.chars().count() + 1).sum::<usize>() <= budget.saturating_add(1) {
        return lines.join(
            "
",
        );
    }
    let scores: Vec<_> = lines.iter().map(|s| score(s, keys)).collect();
    let mut order: Vec<_> = (0..lines.len()).collect();
    order.sort_by_key(|&i| {
        std::cmp::Reverse(
            4 * scores[i]
                + i.checked_sub(1).map_or(0, |j| scores[j])
                + scores.get(i + 1).copied().unwrap_or_default()
                + usize::from(i + 2 >= lines.len()),
        )
    });
    let mut selected = vec![];
    for i in order {
        let n = lines[i].chars().count() + 1;
        if n <= budget {
            selected.push(i);
            budget -= n;
        }
        if budget < 60 {
            break;
        }
    }
    selected.sort_unstable();
    selected
        .into_iter()
        .map(|i| lines[i].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

pub(crate) type Link = (usize, Url, String);
fn chapters(doc: &Html, base: &Url, keys: &[String]) -> Vec<Link> {
    let mut links = Vec::new();
    let sel = Selector::parse("a[href]").unwrap();
    let mut seen = HashSet::new();
    for a in doc.select(&sel).filter(visible).take(1200) {
        let Some(mut u) = a.attr("href").and_then(|s| base.join(s).ok()) else {
            continue;
        };
        u.set_fragment(None);
        if u == *base
            || u.as_str().len() > 1500
            || u.query().is_some()
            || publisher(&u).is_none()
            || publisher(&u) != publisher(base)
        {
            continue;
        }
        let path = u.path().to_lowercase();
        if [
            "login",
            "logout",
            "account",
            "subscribe",
            "download",
            "/tag/",
            "/category/",
            ".mp3",
            ".zip",
            "/search",
        ]
        .iter()
        .any(|s| path.contains(s))
        {
            continue;
        }
        let label = clean(a);
        if !(5..=450).contains(&label.len()) || !seen.insert(u.clone()) {
            continue;
        }
        let hits = score(&label, keys);
        let chapter = [
            "chapter",
            "section",
            "story",
            "translation",
            "adhyaya",
            "अध्याय",
            "कथा",
        ]
        .iter()
        .any(|k| label.to_lowercase().contains(k));
        if hits > 0 || chapter {
            links.push((hits * 3 + usize::from(chapter), u, label));
        }
    }
    links.sort_by_key(|l| std::cmp::Reverse(l.0));
    links.truncate(8);
    links
}

fn extract(
    html: &str,
    keys: &[String],
    url: &Url,
    purpose: PageUse,
) -> (String, Vec<Link>, Option<String>) {
    let doc = Html::parse_document(html);
    let links = chapters(&doc, url, keys);
    let title = doc
        .select(&Selector::parse("title").unwrap())
        .next()
        .map(clean)
        .filter(|t| !t.is_empty() && t.len() < 600);
    (passages(&doc, keys, purpose), links, title)
}
fn needs_render(html: &str, body: &str) -> bool {
    if body.chars().count() >= 240 {
        return false;
    }
    let lower = html.to_lowercase();
    lower.contains("<script")
        && ![
            "captcha",
            "unusual traffic",
            "verify you are human",
            "just a moment...",
            "access denied",
            "cf-chl-",
        ]
        .iter()
        .any(|t| lower.contains(t))
}
async fn read_page(
    mut row: Value,
    keys: Vec<String>,
    purpose: PageUse,
    slots: std::sync::Arc<tokio::sync::Semaphore>,
) -> Option<(Value, Vec<Link>)> {
    let mut url = Url::parse(row["url"].as_str()?).ok()?;
    url.set_fragment(None);
    publisher(&url)?;
    let (mime, bytes, url) = tokio::time::timeout(Duration::from_secs(7), retrieve(url, false))
        .await
        .ok()??;
    row["url"] = json!(url.as_str());
    if mime == "application/pdf" {
        row["evidence"] = json!(pdf::read(bytes, &keys, purpose.budget()).await?);
        row["edition"] = json!("PDF · page numbers in excerpts");
        return Some((row, vec![]));
    }
    let mut edition = if row["depth"].is_number() {
        "Linked page"
    } else {
        "Web page"
    };
    let html = if mime == "text/plain" {
        format!(
            "<pre>{}</pre>",
            reader::escape(&String::from_utf8_lossy(&bytes))
        )
    } else {
        String::from_utf8_lossy(&bytes).into_owned()
    };
    drop(bytes);
    let base = url.clone();
    let k = keys.clone();
    let ((mut body, mut links, title), dynamic) = tokio::task::spawn_blocking(move || {
        let data = extract(&html, &k, &base, purpose);
        let dynamic = (mime == "text/html" && needs_render(&html, &data.0)).then_some(html);
        (data, dynamic)
    })
    .await
    .ok()?;
    if let Some(html) = dynamic
        && let Ok(permit) = slots.try_acquire()
    {
        permit.forget();
        if let Some(rendered) = reader::render(&url, html).await {
            let (text, more, _) =
                tokio::task::spawn_blocking(move || extract(&rendered, &keys, &url, purpose))
                    .await
                    .ok()?;
            links.extend(more);
            if text.len() > body.len() {
                body = text;
                edition = "Rendered page";
            }
        }
    }
    if body.chars().count() >= 120 {
        if let Some(t) = title {
            row["title"] = json!(t)
        }
        row["edition"] = json!(edition);
        row["evidence"] = json!(body);
    }
    Some((row, links))
}

pub(crate) fn readable(row: &Value) -> bool {
    row["edition"] != "Web search excerpt"
        && row["evidence"]
            .as_str()
            .is_some_and(|s| s.chars().count() >= 35)
}
fn relevance(row: &Value, keys: &[String]) -> usize {
    let title = row["title"].as_str().unwrap_or("");
    let text = row["evidence"].as_str().unwrap_or("");
    let title_hits = score(title, keys);
    // A tangential "related articles" link can mention the same deity
    // without addressing the event. Require a closer match for a deep link.
    if (row["edition"] == "Linked page" || row["depth"].is_number())
        && keys.len() >= 5
        && title_hits < 2
        && score(text, keys) < keys.len().div_ceil(2).min(5)
    {
        return 0;
    }
    let hits = title_hits * 2 + score(text, keys);
    if (hits == 0 && !keys.is_empty())
        || (keys.len() >= 4 && score(&format!("{title} {text}"), keys) < 2)
    {
        return 0;
    }
    let host = row["url"]
        .as_str()
        .and_then(|url| Url::parse(url).ok())
        .and_then(|url| publisher(&url).map(String::from))
        .unwrap_or_default();
    let penalty = if matches!(
        host.as_str(),
        "instagram.com"
            | "youtube.com"
            | "facebook.com"
            | "pinterest.com"
            | "reddit.com"
            | "tiktok.com"
    ) {
        4
    } else {
        0
    };
    let bonus = if ["chapter", "translation", "samhita", "अध्याय", "verse"]
        .iter()
        .any(|x| title.to_lowercase().contains(x))
        || host.contains(".gov.")
        || host.ends_with(".gov")
    {
        2
    } else {
        0
    };
    (hits + bonus).saturating_sub(penalty)
        + if row["edition"] == "Web search excerpt" {
            0
        } else {
            3
        }
}

// Discovery never opens publisher pages. The agent selects IDs to read.
pub(crate) async fn discover(q: &str, news: bool, broad: bool, api: Vec<Value>) -> Vec<Value> {
    let keys = terms(q);
    let mut found = if broad {
        search(q, news).await
    } else {
        discovery::search(q).await
    };
    found.splice(..0, api);
    let mut urls = HashSet::new();
    // Deduplicate after ranking so an empty result never hides another
    // engine's useful snippet for the same URL.
    found.sort_by_cached_key(|r| std::cmp::Reverse(relevance(r, &keys)));
    found.retain(|r| {
        r["url"]
            .as_str()
            .and_then(|s| Url::parse(s).ok())
            .is_some_and(|u| publisher(&u).is_some())
            && urls.insert(r["url"].clone())
    });
    found.retain(|r| relevance(r, &keys) > 0);
    let mut sites = std::collections::HashMap::new();
    found.retain(|r| {
        let Some(u) = r["url"].as_str().and_then(|s| Url::parse(s).ok()) else {
            return false;
        };
        let Some(site) = publisher(&u) else {
            return false;
        };
        let count = sites.entry(site.to_owned()).or_insert(0);
        *count += 1;
        *count <= 2
    });
    found.truncate(8);
    found
}

pub(crate) fn limit(name: &str, default: usize, min: usize, max: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|x| x.parse::<usize>().ok())
        .unwrap_or(default)
        .clamp(min, max)
}
pub(crate) async fn open_pages(
    batch: Vec<(usize, Value, String)>,
    purpose: PageUse,
    slots: std::sync::Arc<tokio::sync::Semaphore>,
) -> Vec<(usize, Option<(Value, Vec<Link>)>)> {
    futures_util::stream::iter(batch.into_iter().map(|(id, mut row, focus)| {
        let slots = slots.clone();
        async move {
            // A blocked page must never promote the discovery snippet to evidence.
            row["evidence"] = Value::Null;
            let result = tokio::time::timeout(
                Duration::from_secs(limit("KATHA_FETCH_SECONDS", 14, 2, 20) as u64),
                read_page(row, terms(&focus), purpose, slots),
            )
            .await
            .ok()
            .flatten();
            (id, result)
        }
    }))
    .buffer_unordered(limit("KATHA_FETCH_CONCURRENCY", 4, 1, 4))
    .collect()
    .await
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
#[test]
fn plain_article_lists_preserve_actions_and_exclude_navigation() {
    let doc = Html::parse_document(
        r#"
        <div role="navigation"><ul><li>Open another biography here.</li></ul></div>
        <div><p>The travellers reached a fork.</p><ul>
            <li>The first took the <strong>upper</strong> road.</li>
            <li>The second crossed <a href="/river">the river</a> on foot.</li>
            <li hidden>An unpublished description.</li>
            <li><a href="/index">View all the other stories.</a></li>
            <li><p>They met again at dawn.</p></li>
        </ul><p>They returned together.</p></div>"#,
    );
    assert_eq!(
        passages(&doc, &[], PageUse::Lookup),
        "The travellers reached a fork.
The first took the upper road.
The second crossed the river on foot.
They met again at dawn.
They returned together."
    );
}

#[test]
fn story_extraction_keeps_the_complete_chapter_instead_of_a_synopsis_and_late_recaps() {
    let middle = (1..=1180)
        .map(|i| format!("word{i}"))
        .collect::<Vec<_>>()
        .join(" ");
    let html = format!(
        "<h1>The voyage of the explorers</h1><p>The voyagers returned safely to the harbour.</p>
         <h2>In short</h2><p>Here the whole ending is revealed.</p>
         <h2>Departure</h2><p>They boarded in the morning.</p><p>{middle}</p>
         <p>At last the lighthouse came into sight.</p>
         <h2>Questions people ask</h2><p>What time did the voyagers board?</p>"
    );
    let keys = terms("voyagers departure");
    let doc = Html::parse_document(&html);
    let story = passages(&doc, &keys, PageUse::Story { minimum_words: 0 });
    assert_eq!(
        story.split_whitespace().collect::<Vec<_>>().join(" "),
        format!("They boarded in the morning. {middle} At last the lighthouse came into sight.")
    );
    let tagged=Html::parse_document(&format!(
        "<h1>The voyage of the explorers</h1><p class='story-summary'>This is a preview of the ending.</p>
         <aside><h2>In short</h2></aside><p>They set sail from the harbour.</p><p>{middle}</p>"
    ));
    assert!(
        passages(&tagged, &keys, PageUse::Story { minimum_words: 0 }).starts_with("They set sail")
    );
    let lookup = passages(&doc, &keys, PageUse::Lookup);
    assert!(lookup.contains("What time did the voyagers board?"));
    for label in [
        "<h2>Up and Coming Events</h2>",
        "<p>Also on This Day in History</p>",
    ] {
        let page = Html::parse_document(&format!(
            "<main><p>{middle}</p><p>The ship finally entered the harbour.</p>{label}<p>A summer festival starts next week.</p></main>"
        ));
        let story = passages(&page, &keys, PageUse::Story { minimum_words: 0 });
        assert!(story.ends_with("entered the harbour."));
        assert!(!story.contains("festival"));
        assert!(passages(&page, &keys, PageUse::Lookup).contains("festival"));
    }
    let short = Html::parse_document(
        "<p>Read about the voyage.</p><h2>FAQ</h2><p>The ship returned to port at dawn.</p>",
    );
    assert!(passages(&short, &keys, PageUse::Story { minimum_words: 0 }).contains("at dawn"));
}

#[test]
fn crawler_guards_and_deep_passages() {
    let base = Url::parse("https://example.org/index").unwrap();
    let html = format!(
        r#"<main>{}<p>Vishnu and Brahma seek the end of the pillar of fire.</p>
    <a href="/chapter">Chapter 8 Brahma Vishnu</a><a href="https://127.0.0.1/test">Chapter Brahma</a>
    <a href="https://en.wikipedia.org/wiki/Shiva">Chapter Brahma</a>
    <a href="/logout">Chapter Brahma</a><a href="/test?delete=yes">Chapter Vishnu</a>
    <footer><p>Vishnu and Brahma tracking footer</p></footer></main>"#,
        (0..400)
            .map(|i| format!("<p>Long unrelated introduction {i}.</p>"))
            .collect::<String>()
    );
    let doc = Html::parse_document(&html);
    let k = terms("Brahma Vishnu pillar");
    let text = passages(&doc, &k, PageUse::Lookup);
    let longer = passages(&doc, &k, PageUse::Story { minimum_words: 0 });
    assert!(text.chars().count() <= 3100);
    assert!((9000..=10800).contains(&longer.chars().count()));
    assert!(longer.contains("pillar of fire") && !longer.contains("tracking footer"));
    assert!(text.contains("pillar of fire") && !text.contains("tracking footer"));
    let links = chapters(&doc, &base, &k);
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].1.path(), "/chapter");
}
#[test]
fn skip_tangential_links() {
    let keys = terms("Shiva Purana Brahma Vishnu infinite pillar fire");
    let mut row = json!({"title":"Shiva and Parvati","edition":"Linked page","evidence":"Shiva and Parvati in the Purana"});
    assert_eq!(relevance(&row, &keys), 0);
    row["title"] = json!("Brahma and Vishnu at the pillar of fire");
    assert!(relevance(&row, &keys) > 0);
}
#[test]
fn direct_search_links() {
    let html = r#"<div><a href="/url?q=https%3A%2F%2Fexample.org%2Fchapter"><h3>Chapter one</h3></a><div class="VwiC3b">A full search result excerpt the reader can verify.</div></div><a href="https://en.wikipedia.org"><h3>Wikipedia</h3></a>"#;
    let rows = html_links(html, true);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["url"], "https://example.org/chapter");
    assert!(!readable(&rows[0]));
    let mut page = rows[0].clone();
    page["edition"] = json!("Web page");
    assert!(readable(&page));
}
fn rss(xml: &str) -> Vec<Value> {
    let Ok(doc) = roxmltree::Document::parse(xml) else {
        return vec![];
    };
    doc.descendants().filter(|n|n.has_tag_name("item")).take(12).filter_map(|item|{
        let field=|name:&str|{
            let node=item.children().find(|n|n.has_tag_name(name))?;
            let raw=node.descendants().filter(|n|n.is_text()).filter_map(|n|n.text()).collect::<String>();
            if name=="link"{return Some(raw.trim().to_owned())}
            Some(clean(Html::parse_fragment(&raw).root_element()))
        };
        let url=Url::parse(&field("link")?).ok()?;
        publisher(&url)?;
        let title=field("title")?;
        let text=field("description")?;
        if url.as_str().len()>1800 || title.is_empty() || title.len()>600 || text.len()<35{return None}
        Some(json!({"title":title,"url":url.as_str(),"evidence":text.chars().take(600).collect::<String>(),"edition":"Web search excerpt"}))
    }).collect()
}
fn html_links(html: &str, google: bool) -> Vec<Value> {
    let doc = Html::parse_document(html);
    let selector = Selector::parse(if google {
        "a[href]"
    } else {
        "ol > li > a[href]"
    })
    .unwrap();
    let heading = Selector::parse("h3").unwrap();
    let block = Selector::parse(if google {
        ".VwiC3b, .BNeawe, [data-sncf]"
    } else {
        "div"
    })
    .unwrap();
    let mut seen = HashSet::new();
    doc.select(&selector).filter_map(|a|{
        let href=a.attr("href")?;
        let mut url=if google && href.starts_with("/url?"){
            let raw=Url::parse("https://www.google.com/").ok()?.join(href).ok()?;
            Url::parse(&raw.query_pairs().find(|(k,_)|k=="q"||k=="url")?.1).ok()?
        }else{Url::parse(href).ok()?};
        publisher(&url)?;
        url.set_fragment(None);
        if url.as_str().len()>1800 || !seen.insert(url.clone()){return None}
        let title=if google{
            if let Some(h)=a.select(&heading).next(){clean(h)}else if href.starts_with("/url?"){clean(a)}else{return None}
        }else{clean(a)};
        if title.len()<5 || title.len()>600{return None;}
        let excerpt=a.ancestors().filter_map(scraper::ElementRef::wrap).take(3)
            .flat_map(|node|node.select(&block)).map(clean)
            .find(|s|s.len()>=35 && !s.starts_with(&title)).unwrap_or_default();
        Some(json!({"url":url.as_str(),"title":title,"edition":"Web search excerpt","evidence":excerpt.chars().take(600).collect::<String>()}))
    }).take(10).collect()
}
async fn web_links(q: &str, news: bool, google: bool) -> Vec<Value> {
    let mut url = Url::parse(if google {
        "https://www.google.com/search"
    } else {
        "https://search.yahoo.co.jp/search"
    })
    .unwrap();
    url.query_pairs_mut().append_pair(
        if google { "q" } else { "p" },
        &format!("{q} -site:wikipedia.org"),
    );
    if google {
        url.query_pairs_mut().append_pair("safe", "active");
        if news {
            url.query_pairs_mut().append_pair("tbs", "qdr:w");
        }
    }
    let Some(html) = fetch(url).await else {
        return vec![];
    };
    tokio::task::spawn_blocking(move || html_links(&html, google))
        .await
        .unwrap_or_default()
}
fn merge(rows: &mut Vec<Value>, batch: Vec<Value>, engine: &str) {
    #[cfg(test)]
    eprintln!("{} returned {} candidates", engine, batch.len());
    for mut row in batch {
        row["engine"] = json!(engine);
        rows.push(row);
    }
}
async fn search(q: &str, news: bool) -> Vec<Value> {
    let bing = async {
        let mut url = Url::parse("https://www.bing.com/search").unwrap();
        url.query_pairs_mut()
            .append_pair("q", &format!("{q} -site:wikipedia.org"))
            .append_pair("format", "rss");
        if news {
            url.query_pairs_mut().append_pair("filters", "ex1:\"ez2\"");
        }
        if let Some(xml) = fetch(url).await {
            tokio::task::spawn_blocking(move || rss(&xml))
                .await
                .unwrap_or_default()
        } else {
            vec![]
        }
    };
    let deadline = Duration::from_secs(7);
    let (g, b, d) = tokio::join!(
        tokio::time::timeout(deadline, web_links(q, news, true)),
        tokio::time::timeout(deadline, bing),
        tokio::time::timeout(deadline, duck(q, news))
    );
    let mut rows = vec![];
    merge(&mut rows, g.unwrap_or_default(), "Google");
    merge(&mut rows, b.unwrap_or_default(), "Bing");
    merge(&mut rows, d.unwrap_or_default(), "DuckDuckGo");
    let keys = terms(q);
    let relevant = rows
        .iter()
        .filter(|r| relevance(r, &keys) >= keys.len().clamp(2, 4))
        .count();
    if relevant < 3 || rows.iter().all(|r| r["engine"] == "Bing") {
        merge(
            &mut rows,
            tokio::time::timeout(deadline, web_links(q, news, false))
                .await
                .unwrap_or_default(),
            "Yahoo Japan",
        );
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

#[test]
fn rss_and_ip_regressions() {
    let xml = r#"<rss><item id="1"><title lang="en"><![CDATA[A story]]></title><link>https://example.com/story</link><description><![CDATA[<b>A long enough description of the entire account</b>]]></description></item></rss>"#;
    assert_eq!(rss(xml)[0]["title"], "A story");
    for addr in [
        "::1",
        "::ffff:127.0.0.1",
        "fe80::1",
        "fc00::1",
        "2001:db8::1",
        "2002:7f00:1::",
        "127.0.0.1",
    ] {
        assert!(!public_ip(addr.parse().unwrap()));
    }
    assert!(public_ip("2606:4700:4700::1111".parse().unwrap()));
}
