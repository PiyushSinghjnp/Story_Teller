mod agent;
mod delegate;
mod jobs;
mod live;
mod protocol;
mod providers;
mod research;
mod routes;
mod storage;
mod timing;
mod workflow;
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use providers::*;
use serde_json::{Value, json};
use sqlx::{Row, SqlitePool};
use std::{sync::Arc, time::Duration};
use storage::*;
use tokio::sync::Mutex;
fn uid() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}
#[derive(Clone)]
struct App {
    db: SqlitePool,
    c: reqwest::Client,
    pair: Arc<Mutex<String>>,
    remote: String,
    call: Arc<tokio::sync::Semaphore>,
}
#[derive(rust_embed::RustEmbed)]
#[folder = "web/dist/"]
struct Assets;
async fn page(uri: axum::http::Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let file = if path.is_empty() { "index.html" } else { path };
    match Assets::get(file){
Some(a)=>([("content-type",mime_guess::from_path(file).first_or_octet_stream().as_ref()),("content-security-policy","default-src 'self'; connect-src 'self'; frame-ancestors 'none'; object-src 'none'; style-src 'self' 'unsafe-inline'"),("cache-control","no-store")],a.data.into_owned()).into_response(),
None=>StatusCode::NOT_FOUND.into_response()}
}
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--read-pdf")
    {
        return research::pdf::worker();
    }
    let home = std::env::var_os("KATHA_DATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_else(|| ".".into()))
                .join("Katha")
        });
    std::fs::create_dir_all(&home)?;
    std::env::set_current_dir(home)?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:9147").await?;
    let db = open("katha.sqlite").await?;
    sqlx::query("UPDATE jobs SET lease=0 WHERE status='writing'")
        .execute(&db)
        .await?;
    let code = uid()[..12].to_owned();
    let app = App {
        db,
        c: reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(50))
            .user_agent("Katha/0.1 (personal storytelling companion)")
            .build()?,
        pair: Arc::new(Mutex::new(code.clone())),
        remote: std::env::var("KATHA_ORIGIN").unwrap_or_default(),
        call: Arc::new(tokio::sync::Semaphore::new(1)),
    };
    tokio::spawn(jobs::worker(app.clone()));
    println!("Katha http://localhost:9147   Pair device: {code}");
    let api = Router::new()
        .route("/api", post(routes::api))
        .route("/live", get(routes::socket))
        .fallback(get(page))
        .with_state(app);
    axum::serve(listener, api).await?;
    Ok(())
}
mod lookup;
#[cfg(test)]
mod tests;
