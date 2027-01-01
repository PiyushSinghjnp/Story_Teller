#![allow(dead_code)]
use serde_json::{Value, json};
use std::time::Duration;
#[path = "../src/research.rs"]
mod research;
#[tokio::test]
async fn pdf_worker_roundtrip() {
    use tokio::io::AsyncWriteExt;
    let words = "The traveller arrived at the mountain lake and raised a lamp.";
    let stream = format!("BT /F1 12 Tf 20 730 Td ({words}) Tj ET");
    let objects=[
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        format!("<< /Length {} >>\nstream\n{stream}\nendstream",stream.len()),
    ];
    let mut pdf = "%PDF-1.4\n".to_string();
    let mut offsets = String::new();
    for (i, obj) in objects.iter().enumerate() {
        offsets.push_str(&format!("{:010} 00000 n \n", pdf.len()));
        pdf.push_str(&format!("{} 0 obj\n{obj}\nendobj\n", i + 1));
    }
    let xref = pdf.len();
    pdf.push_str(&format!("xref\n0 6\n0000000000 65535 f \n{offsets}trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n"));
    for (data, valid) in [(pdf.as_bytes(), true), (b"not a pdf".as_slice(), false)] {
        let mut cmd = tokio::process::Command::new(env!("CARGO_BIN_EXE_katha"));
        #[cfg(windows)]
        cmd.creation_flags(0x08000000);
        let mut child = cmd
            .arg("--read-pdf")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(data).await.unwrap();
        let out = tokio::time::timeout(Duration::from_secs(10), child.wait_with_output())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            out.status.success(),
            valid,
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        if valid {
            let row: Value = serde_json::from_slice(&out.stdout).unwrap();
            assert_eq!(row[0], 1);
            assert!(row[1].as_str().unwrap().contains("mountain lake"));
        }
    }
}

#[tokio::test]
#[ignore = "public network, checks the two missing chapter transitions on a real publisher"]
async fn public_web_chapter() {
    let page = json!({"url":"https://www.bhairavaaradhyaa.com/shiv/shiva-purana/vidyeshvara/07-the-column-of-fire"});
    let pages = research::open_pages(
        vec![(
            1,
            page,
            "Shiva Purana Brahma Vishnu column of fire".to_owned(),
        )],
        research::PageUse::Story { minimum_words: 0 },
        std::sync::Arc::new(tokio::sync::Semaphore::new(1)),
    )
    .await;
    let body = pages[0].1.as_ref().unwrap().0["evidence"].as_str().unwrap();
    let text = body.split_whitespace().collect::<Vec<_>>().join(" ");
    let start = text.find("Amba's husband").unwrap();
    let return_scene = text.find("When they arrived").unwrap();
    assert!(start < return_scene && text.split_whitespace().count() >= 800);
    assert!(!text.contains("Questions people ask"));
    assert!(!text.contains("Shiva travels to the battlefield"));
    println!(
        "{} words, both transitions present",
        text.split_whitespace().count()
    );
}

#[tokio::test]
#[ignore = "public network"]
async fn public_web() {
    for q in [
        "Chandrayaan-3 mission launch landing",
        "Shiva Purana stories chapters",
        "Shiva Purana Brahma Vishnu infinite pillar of fire Lingodbhava",
    ] {
        let (mut candidates, broad) = tokio::join!(
            research::discover(q, false, false, vec![]),
            research::discover(q, false, true, vec![])
        );
        println!("semantic {} broad {}", candidates.len(), broad.len());
        candidates.extend(broad);
        let mut seen = std::collections::HashSet::new();
        let batch = candidates
            .into_iter()
            .filter(|r| seen.insert(r["url"].clone()))
            .take(8)
            .enumerate()
            .map(|(id, r)| (id, r, q.to_owned()))
            .collect();
        let pages = research::open_pages(
            batch,
            research::PageUse::Lookup,
            std::sync::Arc::new(tokio::sync::Semaphore::new(1)),
        )
        .await;
        let rows = Value::Array(
            pages
                .into_iter()
                .filter_map(|(_, r)| r.map(|(row, _)| row))
                .filter(|r| r["evidence"].is_string())
                .collect(),
        );
        for r in rows.as_array().unwrap() {
            let u = reqwest::Url::parse(r["url"].as_str().unwrap()).unwrap();
            println!(
                "{} {} {} {}",
                r["engine"],
                u.domain().unwrap(),
                r["edition"],
                r["title"]
                    .as_str()
                    .unwrap()
                    .chars()
                    .take(65)
                    .collect::<String>()
            );
            assert!(!u.domain().unwrap().contains("wikipedia"));
        }
        let sources = rows.as_array().unwrap();
        assert!(sources.len() >= 2);
        if q.contains("Lingodbhava") {
            assert!(
                sources.iter().any(|r| {
                    let body = r["evidence"].as_str().unwrap().to_lowercase();
                    r["edition"] != "Web search excerpt"
                        && body.contains("brahma")
                        && body.contains("vishnu")
                        && body.contains("pillar")
                }),
                "no readable page about the requested episode"
            );
        }
    }
}
