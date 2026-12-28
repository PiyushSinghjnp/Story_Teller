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
#[cfg(windows)]
fn dpapi(mut bytes: Vec<u8>, protect: bool) -> anyhow::Result<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    };
    anyhow::ensure!(!bytes.is_empty());
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len().try_into()?,
        pbData: bytes.as_mut_ptr(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // SAFETY: input owns its bytes throughout this synchronous call. The
    // current-user scope and absent entropy match the original .NET vault.
    let success = unsafe {
        if protect {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
    };
    anyhow::ensure!(success != 0 && !output.pbData.is_null());
    // SAFETY: DPAPI returned cbData bytes allocated with LocalAlloc. Copy
    // before freeing and clear the native plaintext before releasing it.
    let result = unsafe {
        let buf = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let copy = buf.to_vec();
        if !protect {
            for b in buf {
                std::ptr::write_volatile(b, 0);
            }
        }
        LocalFree(output.pbData.cast());
        copy
    };
    anyhow::ensure!(!result.is_empty());
    Ok(result)
}

#[cfg(windows)]
pub async fn vault(path: String, change: Option<String>) -> Result<String, String> {
    tokio::task::spawn_blocking(move || -> anyhow::Result<String> {
        use std::{fs, path::Path};
        match change {
            Some(key) if key.is_empty() => {
                if Path::new(&path).exists() {
                    fs::remove_file(path)?;
                }
            }
            Some(key) => {
                let tmp = format!("{path}.tmp");
                fs::write(&tmp, dpapi(key.into_bytes(), true)?)?;
                fs::rename(tmp, path)?;
            }
            None if Path::new(&path).exists() => {
                return Ok(String::from_utf8(dpapi(fs::read(path)?, false)?)?);
            }
            None => {}
        }
        Ok(String::new())
    })
    .await
    .ok()
    .and_then(Result::ok)
    .ok_or("Key vault unavailable".into())
}
#[cfg(not(windows))]
pub async fn vault(_: String, _: Option<String>) -> Result<String, String> {
    Err("Use the development session vault".into())
}
pub async fn claim(db: &SqlitePool, owner: &str) -> sqlx::Result<Option<sqlx::sqlite::SqliteRow>> {
    sqlx::query("UPDATE jobs SET status='writing',owner=?,lease=unixepoch()+120 WHERE id=(SELECT id FROM jobs WHERE (status='queued' AND lease<=unixepoch()) OR (status='writing' AND lease<unixepoch()) ORDER BY created DESC,rowid DESC LIMIT 1) RETURNING *").bind(owner).fetch_optional(db).await
}
// Compare in SQLite so a late packet can never undo a newer observation.
// Only an explicit navigation command can use the unrestricted cursor setter.
pub async fn advance_cursor(db: &SqlitePool, id: &str, n: i64, s: i64) -> sqlx::Result<()> {
    sqlx::query("UPDATE jobs SET section=?1,offset=?2 WHERE id=?3 AND status!='cancelled' AND (section<?1 OR (section=?1 AND offset<?2)) AND EXISTS(SELECT 1 FROM parts WHERE job=?3 AND n=?1)").bind(n).bind(s.clamp(0,86400000)).bind(id).execute(db).await?;
    Ok(())
}
#[cfg(test)]
pub async fn cursor(db: &SqlitePool, id: &str, n: i64, s: i64) -> sqlx::Result<()> {
    sqlx::query("UPDATE jobs SET section=?,offset=? WHERE id=? AND status!='cancelled' AND EXISTS(SELECT 1 FROM parts WHERE job=? AND n=?)").bind(n).bind(s.clamp(0,86400000)).bind(id).bind(id).bind(n).execute(db).await?;
    Ok(())
}
