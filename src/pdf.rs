//! Parse untrusted PDF data in a time-limited child of the same executable.
use super::*;
use std::io::{Read, Write};
use tokio::io::AsyncWriteExt;

const MAX_OUTPUT: usize = 2_000_000;
pub(super) const LIMIT: usize = 12_000_000;
static SLOT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

#[cfg(windows)]
fn limit_memory() -> anyhow::Result<()> {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::{JobObjects::*, Threading::GetCurrentProcess},
    };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_PROCESS_MEMORY;
    limits.ProcessMemoryLimit = 384 * 1024 * 1024;
    // SAFETY: anonymous job with no inherited handle. The input structure
    // remains live for the synchronous call and only this child joins it.
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        anyhow::ensure!(!job.is_null());
        let ok = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of_val(&limits) as u32,
        ) != 0
            && AssignProcessToJobObject(job, GetCurrentProcess()) != 0;
        CloseHandle(job);
        anyhow::ensure!(ok);
    }
    Ok(())
}
pub fn worker() -> anyhow::Result<()> {
    #[cfg(windows)]
    limit_memory()?;
    let mut bytes = Vec::new();
    std::io::stdin()
        .take((LIMIT + 1) as u64)
        .read_to_end(&mut bytes)?;
    anyhow::ensure!(bytes.len() <= LIMIT && bytes.starts_with(b"%PDF-"));
    let pages = pdf_extract::extract_text_from_mem_by_pages(&bytes)?;
    let mut output = std::io::stdout().lock();
    let mut size = 0;
    for (n, page) in pages.into_iter().take(300).enumerate() {
        let line = serde_json::to_string(&(n + 1, page))?;
        size += line.len() + 1;
        if size > MAX_OUTPUT {
            break;
        }
        writeln!(output, "{line}")?;
    }
    Ok(())
}

pub(super) async fn read(bytes: Vec<u8>, keys: &[String], budget: usize) -> Option<String> {
    let _slot = SLOT.acquire().await.ok()?;
    let exe = option_env!("CARGO_BIN_EXE_katha")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::current_exe().ok())?;
    let mut cmd = tokio::process::Command::new(exe);
    use std::process::Stdio;
    cmd.arg("--read-pdf")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    let result = tokio::time::timeout(Duration::from_secs(7), async {
        let mut child = cmd.spawn().ok()?;
        let mut input = child.stdin.take()?;
        input.write_all(&bytes).await.ok()?;
        drop(input);
        let result = child.wait_with_output().await.ok()?;
        if !result.status.success() || result.stdout.len() > MAX_OUTPUT {
            return None;
        }
        Some(result.stdout)
    })
    .await
    .ok()??;
    let keys = keys.to_owned();
    tokio::task::spawn_blocking(move || {
        let mut lines = vec![];
        for line in std::str::from_utf8(&result).ok()?.lines() {
            let (n, page): (usize, String) = serde_json::from_str(line).ok()?;
            let words = page
                .split_whitespace()
                .filter(|w| w.len() < 500)
                .collect::<Vec<_>>();
            for chunk in words.chunks(50) {
                lines.push(format!("[PDF p. {n}] {}", chunk.join(" ")));
            }
        }
        let selected = rank_lines(lines, &keys, budget);
        (selected.chars().count() >= 120).then_some(selected)
    })
    .await
    .ok()?
}
