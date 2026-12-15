//! Native session identity acquisition and exact-file metadata reading.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{HerdrError, client::{QUERY_TIMEOUT, nonempty}};

/// Identity supplied by the official integration for the exact queried agent.
#[derive(Debug)]
pub struct NativeSession {
    pub session_id: String,
    pub cwd: String,
    pub session_file: Option<String>,
    pub(crate) startup_identity_path: Option<String>,
}

pub(super) async fn native_from_agent(agent: &Value, kind: &str, deadline: tokio::time::Instant) -> Result<NativeSession, HerdrError> {
        let reference = agent.get("agent_session").filter(|value| !value.is_null())
            .ok_or_else(|| native_error("native identity is not available"))?;
        if !matches!(kind, "pi" | "omp")
            || reference.get("agent").and_then(Value::as_str) != Some(kind)
            || reference.get("source").and_then(Value::as_str) != Some(if kind == "omp" { "herdr:omp" } else { "herdr:pi" })
        {
            return Err(native_error("native reference agent/source does not match this creation"));
        }
        let reference_value = nonempty(reference.get("value"))
            .ok_or_else(|| native_error("native reference has no value"))?;
        match reference.get("kind").and_then(Value::as_str) {
            Some("id") => {
                let cwd = nonempty(agent.get("foreground_cwd")).or_else(|| nonempty(agent.get("cwd")))
                    .ok_or_else(|| native_error("native ID has no reported cwd"))?;
                Ok(NativeSession { session_id: reference_value.to_owned(), cwd: cwd.to_owned(), session_file: None, startup_identity_path: None })
            }
            Some("path") => {
                let path = PathBuf::from(reference_value);
                if !path.is_absolute() { return Err(native_error("native reference path is not absolute")); }
                let allow_title_metadata = kind == "omp";
                let cwd = nonempty(agent.get("foreground_cwd")).or_else(|| nonempty(agent.get("cwd")))
                    .ok_or_else(|| native_error("process has no reported cwd"))?;
                let pending = pending_native_session(&path, Some(cwd));
                let mut native = tokio::task::spawn_blocking(move || native_header_or_pending(path, allow_title_metadata, deadline, pending)).await
                    .map_err(|error| native_error(&format!("native header reader failed: {error}")))??;
                if native.cwd != cwd { native.cwd = cwd.to_owned(); }
                Ok(native)
            }
            _ => Err(native_error("unsupported native reference kind")),
        }
}

pub(crate) async fn read_existing_native(path: &str, kind: &str) -> Result<Option<NativeSession>, HerdrError> {
    Ok(match read_native_file(path, kind).await? {
        NativeHeader::Present(native) => Some(native),
        NativeHeader::Missing(_) => None,
    })
}

/// Only OMP's explicit continuation links can change a restore's native target.
/// Read metadata in the observed file's directory, never transcripts or global history.
pub(super) async fn omp_continues(selected_id: &str, selected_file: Option<&str>, actual: &NativeSession) -> bool {
    let Some(actual_file) = actual.session_file.as_deref() else { return false; };
    let selected_id = selected_id.to_owned();
    let selected_file = selected_file.map(PathBuf::from);
    let actual_id = actual.session_id.clone();
    let actual_file = PathBuf::from(actual_file);
    let deadline = tokio::time::Instant::now() + QUERY_TIMEOUT;
    tokio::task::spawn_blocking(move || {
        use std::collections::{HashMap, HashSet};
        let actual_file = actual_file.canonicalize().ok()?;
        let directory = actual_file.parent()?;
        let selected_file = match selected_file {
            Some(file) => {
                let file = file.canonicalize().ok()?;
                if file.parent() != Some(directory) { return None; }
                Some(file)
            }
            None => None,
        };
        let mut headers = HashMap::new();
        for entry in std::fs::read_dir(directory).ok()? {
            if tokio::time::Instant::now() >= deadline { return None; }
            let entry = entry.ok()?;
            if !entry.file_type().ok()?.is_file() || entry.path().extension().is_none_or(|ext| ext != "jsonl") { continue; }
            let Ok((NativeHeader::Present(native), parent)) = read_native_metadata(entry.path(), true, deadline) else { continue; };
            // Duplicate IDs cannot establish which native file a link refers to.
            headers.entry(native.session_id).and_modify(|header| *header = None)
                .or_insert(Some((entry.path(), parent)));
        }
        let mut current = actual_id;
        let mut visited = HashSet::new();
        for _ in 0..64 {
            if tokio::time::Instant::now() >= deadline || !visited.insert(current.clone()) { return None; }
            let (file, parent) = headers.get(&current)?.as_ref()?;
            if visited.len() == 1 && file != &actual_file { return None; }
            if current == selected_id {
                if parent.as_ref().is_some_and(|id| visited.contains(id)) { return None; }
                return selected_file.as_ref().is_none_or(|selected| selected == file).then_some(());
            }
            current = parent.as_ref()?.clone();
        }
        None
    }).await.is_ok_and(|result| result.is_some())
}

async fn read_native_file(path: &str, kind: &str) -> Result<NativeHeader, HerdrError> {
    let path = PathBuf::from(path);
    if !path.is_absolute() { return Err(native_error("native reference path is not absolute")); }
    let allow_title = kind == "omp";
    let deadline = tokio::time::Instant::now() + QUERY_TIMEOUT;
    tokio::task::spawn_blocking(move || read_native_header(path, allow_title, deadline)).await
        .map_err(|error| native_error(&format!("native identity reader failed: {error}")))?
}

/// OMP and Pi default native filenames embed the already-minted session ID. This
/// is evidence for a new live session, not for restoring a history file.
fn pending_native_session(path: &Path, cwd: Option<&str>) -> Option<NativeSession> {
    if !path.is_absolute() { return None; }
    let cwd = cwd.filter(|cwd| Path::new(cwd).is_absolute())?;
    let name = path.file_name()?.to_str()?.strip_suffix(".jsonl")?;
    let (timestamp, id) = name.split_once('_')?;
    let stamp = timestamp.as_bytes();
    if stamp.len() != 24 || !stamp.iter().enumerate().all(|(index, byte)| match index {
        4 | 7 | 13 | 16 | 19 => *byte == b'-',
        10 => *byte == b'T',
        23 => *byte == b'Z',
        _ => byte.is_ascii_digit(),
    }) { return None; }
    let number = |range: std::ops::Range<usize>| timestamp.get(range)?.parse::<u32>().ok();
    let year = number(0..4)?;
    let month = number(5..7)?;
    let day = number(8..10)?;
    let days = match month {
        4 | 6 | 9 | 11 => 30,
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        _ => return None,
    };
    if !(1..=days).contains(&day) || number(11..13)? > 23 || number(14..16)? > 59 || number(17..19)? > 59 {
        return None;
    }
    if id.len() != 36 || !id.bytes().enumerate().all(|(index, byte)| match index {
        8 | 13 | 18 | 23 => byte == b'-',
        _ => byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte),
    }) { return None; }
    let file = path.to_str()?.to_owned();
    Some(NativeSession { session_id: id.to_owned(), cwd: cwd.to_owned(), session_file: Some(file.clone()), startup_identity_path: Some(file) })
}

pub(super) fn native_error(detail: &str) -> HerdrError {
    HerdrError::UnexpectedResponse { command: "agent get native identity", detail: detail.to_owned() }
}

/// Read only the metadata prefix of this exact file. OMP reserves a title line
/// before the session header; Pi starts with the session header. Neither agent
/// is inferred from the JSON shape, and conversation entries are never imported.
pub(super) fn native_header_or_pending(path: PathBuf, allow_title_metadata: bool, deadline: tokio::time::Instant, pending: Option<NativeSession>) -> Result<NativeSession, HerdrError> {
    read_native_header(path, allow_title_metadata, deadline)?.require(pending)
}

enum NativeHeader {
    Present(NativeSession),
    Missing(std::io::Error),
}

impl NativeHeader {
    fn require(self, pending: Option<NativeSession>) -> Result<NativeSession, HerdrError> {
        match self {
            Self::Present(native) => Ok(native),
            Self::Missing(error) => pending.ok_or_else(|| native_error(&format!("native header unavailable: {error}"))),
        }
    }
}

fn read_native_header(path: PathBuf, allow_title_metadata: bool, deadline: tokio::time::Instant) -> Result<NativeHeader, HerdrError> {
    read_native_metadata(path, allow_title_metadata, deadline).map(|(header, _)| header)
}

fn read_native_metadata(path: PathBuf, allow_title_metadata: bool, deadline: tokio::time::Instant) -> Result<(NativeHeader, Option<String>), HerdrError> {
    use std::io::Read;
    if tokio::time::Instant::now() >= deadline {
        return Err(native_error("native identity acquisition deadline expired"));
    }
    let mut file = match std::fs::File::open(&path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok((NativeHeader::Missing(error), None)),
        Err(error) => return Err(native_error(&format!("native header unavailable: {error}"))),
    };
    let mut line = Vec::with_capacity(512);
    let mut remaining = 64 * 1024;
    loop {
        line.clear();
        loop {
            // In-flight kernel I/O is not forcibly cancellable, but a completed
            // operation must not initiate further reads after the total budget.
            if tokio::time::Instant::now() >= deadline {
                return Err(native_error("native identity acquisition deadline expired"));
            }
            if remaining == 0 { return Err(native_error("native metadata prefix exceeds 64 KiB")); }
            remaining -= 1;
            // No read-ahead into conversation content; only identity metadata is needed.
            let mut byte = [0];
            if file.read(&mut byte).map_err(|error| native_error(&format!("native header read failed: {error}")))? == 0 {
                return Err(native_error("native header is not complete yet"));
            }
            if byte[0] == b'\n' { break; }
            line.push(byte[0]);
        }
        if line.iter().all(u8::is_ascii_whitespace) { continue; }
        let metadata: Value = serde_json::from_slice(&line)
            .map_err(|error| native_error(&format!("native metadata is not valid JSON: {error}")))?;
        match metadata.get("type").and_then(Value::as_str) {
            Some("title") if allow_title_metadata => continue,
            Some("session") => {
                let id = nonempty(metadata.get("id")).ok_or_else(|| native_error("native header has no ID"))?;
                let cwd = nonempty(metadata.get("cwd")).ok_or_else(|| native_error("native header has no cwd"))?;
                let continuation = allow_title_metadata.then(|| nonempty(metadata.get("continuationOf"))).flatten().map(str::to_owned);
                return Ok((NativeHeader::Present(NativeSession { session_id: id.to_owned(), cwd: cwd.to_owned(), session_file: Some(path.to_string_lossy().into_owned()), startup_identity_path: None }), continuation));
            }
            _ => return Err(native_error("expected native session header, not conversation content")),
        }
    }
}

