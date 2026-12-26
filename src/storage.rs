use crate::*;
use sha2::{Digest, Sha256};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
pub fn digest(s: &str) -> String {
    format!("{:x}", Sha256::digest(s))
}
pub async fn open(path: &str) -> anyhow::Result<SqlitePool> {
    let options = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .foreign_keys(true)
        .journal_mode(SqliteJournalMode::Wal)
        .busy_timeout(Duration::from_secs(5));
    let db = SqlitePoolOptions::new()
        .max_connections(5)
        .connect_with(options)
        .await?;
    sqlx::migrate!().run(&db).await?;
    Ok(db)
}
pub async fn event(db: &SqlitePool, component: &str, code: &str, model: &str, id: &str) {
    let _ = sqlx::query("INSERT INTO events(component,code,model,ref) VALUES(?,?,?,?)")
        .bind(component)
        .bind(code)
        .bind(model)
        .bind(id)
        .execute(db)
        .await;
}
pub async fn valid(db: &SqlitePool, key: &str) -> bool {
    sqlx::query_scalar::<_, i32>(
        "SELECT 1 FROM devices WHERE token=? AND created>unixepoch()-2592000",
    )
    .bind(key)
    .fetch_optional(db)
    .await
    .ok()
    .flatten()
    .is_some()
}
pub async fn secret(provider: &str, change: Option<String>) -> Result<String, String> {
    if !matches!(provider, "google" | "nvidia") {
        return Err("Unknown provider".into());
    }
    if !cfg!(windows) {
        static VAULT: std::sync::OnceLock<Mutex<std::collections::HashMap<String, String>>> =
            std::sync::OnceLock::new();
        let mut keys = VAULT.get_or_init(Default::default).lock().await;
        if let Some(new) = change {
            keys.insert(provider.into(), new);
            return Ok(String::new());
        }
        return Ok(keys.get(provider).cloned().unwrap_or_default());
    }
    static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _guard = SERIAL.lock().await;
    vault(format!("{provider}.dpapi"), change).await
}
pub async fn vault(path: String, change: Option<String>) -> Result<String, String> {
    tokio::task::spawn_blocking(move||->anyhow::Result<String>{
use std::{fs,io::Write,process::{Command,Stdio}};
if matches!(change.as_deref(),Some("")){
if std::path::Path::new(&path).exists(){fs::remove_file(path)?}return Ok(String::new())}
if !cfg!(windows){anyhow::bail!("Use the development session vault")}
let write=change.is_some();
let input=match change{Some(x)=>x.into_bytes(),None=>{if !std::path::Path::new(&path).exists(){return Ok(String::new())}fs::read(&path)?}};
let action=if write{"Protect"}else{"Unprotect"};
let script=format!("$ErrorActionPreference='Stop'; Add-Type -AssemblyName System.Security; $b=[IO.MemoryStream]::new(); [Console]::OpenStandardInput().CopyTo($b); $r=[Security.Cryptography.ProtectedData]::{action}($b.ToArray(),$null,'CurrentUser'); [Console]::OpenStandardOutput().Write($r,0,$r.Length)");
let mut child=Command::new("C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe").args(["-NoProfile","-NonInteractive","-Command",&script]).stdin(Stdio::piped()).stderr(Stdio::null()).stdout(Stdio::piped()).spawn()?;
child.stdin.take().unwrap().write_all(&input)?;
let out=child.wait_with_output()?;
anyhow::ensure!(out.status.success()&&!out.stdout.is_empty());
if write{fs::write(format!("{path}.tmp"),out.stdout)?;fs::rename(format!("{path}.tmp"),path)?;Ok(String::new())}else{Ok(String::from_utf8(out.stdout)?)}
}).await.ok().and_then(Result::ok).ok_or("Key vault unavailable".into())
}
pub async fn claim(db: &SqlitePool, owner: &str) -> sqlx::Result<Option<sqlx::sqlite::SqliteRow>> {
    sqlx::query("UPDATE jobs SET status='writing',owner=?,lease=unixepoch()+120 WHERE id=(SELECT id FROM jobs WHERE status='queued' OR (status='writing' AND lease<unixepoch()) ORDER BY created DESC LIMIT 1) RETURNING *").bind(owner).fetch_optional(db).await
}
pub async fn cursor(db: &SqlitePool, id: &str, n: i64, s: i64) -> sqlx::Result<()> {
    sqlx::query("UPDATE jobs SET section=?,offset=? WHERE id=? AND status!='cancelled' AND EXISTS(SELECT 1 FROM parts WHERE job=? AND n=?)").bind(n).bind(s.clamp(0,86400000)).bind(id).bind(id).bind(n).execute(db).await?;
    Ok(())
}
