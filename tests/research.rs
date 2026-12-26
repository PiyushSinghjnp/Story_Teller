#![allow(dead_code)]
use serde_json::{Value, json};
use std::time::Duration;
#[path = "../src/research.rs"]
mod research;
#[tokio::test]
#[ignore = "public network"]
async fn public_web() {
    for q in [
        "Chandrayaan-3 mission launch landing",
        "Shiva Purana stories chapters",
    ] {
        let rows = research::retrieve(q, None, false).await.unwrap();
        for r in rows.as_array().unwrap() {
            let u = reqwest::Url::parse(r["url"].as_str().unwrap()).unwrap();
            println!("{} {}", u.domain().unwrap(), r["edition"]);
            assert!(!u.domain().unwrap().contains("wikipedia"));
        }
        assert!(rows.as_array().unwrap().len() >= 2);
    }
}
