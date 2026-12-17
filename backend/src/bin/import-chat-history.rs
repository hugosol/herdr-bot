//! Offline, one-way import of the final ordinary Chat catalog. Stop the server first.
use std::{
    env,
    path::{Path, PathBuf},
    time::SystemTime,
};

use anyhow::{Context, Result, bail, ensure};
use chrono::{DateTime, Utc};
use herdr_bot::{
    chats::validate_launch_options,
    database,
    files::{FileStore, PublishMode},
};
use rusqlite::{Transaction, TransactionBehavior, params};
use serde::{Deserialize, de::IgnoredAny};
use serde_json::value::RawValue;

const USAGE: &str = "Usage: import-chat-history --data-directory <dir> (stop the server first)";

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let flag = args.next().context(USAGE)?;
    if flag == "--help" || flag == "-h" {
        println!("{USAGE}");
        return Ok(());
    }
    let directory = PathBuf::from(args.next().context(USAGE)?);
    ensure!(flag == "--data-directory" && !directory.as_os_str().is_empty() && args.next().is_none(), USAGE);

    let source = directory.join("session-history.json");
    let bytes = FileStore
        .with(std::slice::from_ref(&directory), |access| access.read(&source))
        .and_then(|result| result)
        .with_context(|| format!("read {}", source.display()))?;
    let catalog: Catalog<'_> = object(&bytes).with_context(|| format!("parse {}", source.display()))?;
    ensure!(catalog.version == 1, "unsupported ordinary history version {}", catalog.version);
    let imported = import(&directory, &catalog).context("history import failed; no history committed")?;

    let archive = archive(&directory, &source, &bytes).with_context(|| {
        format!(
            "history committed, but archival failed; keep {} and archive it manually, do not import again",
            source.display()
        )
    })?;
    println!(
        "Imported chats={}, sessions={}, skipped={}. Archived {}",
        catalog.chats.len(),
        imported,
        catalog.sessions.len() - imported,
        archive.display()
    );
    Ok(())
}

// Borrow each row from the source; parse it only when inserting it. In particular,
// validate launch options with the runtime reader, but never reserialize its defaults.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalog<'a> {
    version: u64,
    #[serde(borrow)]
    chats: Vec<&'a RawValue>,
    #[serde(borrow)]
    sessions: Vec<&'a RawValue>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Chat<'a> {
    chat_id: String,
    title: Option<String>,
    memo: Option<String>,
    #[serde(borrow)]
    root: Option<&'a RawValue>,
    first_recorded_at: u64,
    #[serde(rename = "agentType")]
    _agent_type: Option<IgnoredAny>,
    #[serde(rename = "cwd")]
    _cwd: Option<IgnoredAny>,
    #[serde(rename = "sourceTaskId")]
    _source_task_id: Option<IgnoredAny>,
    #[serde(rename = "launchOptions")]
    _launch_options: Option<IgnoredAny>,
    #[serde(rename = "nameFromZone")]
    _name_from_zone: Option<IgnoredAny>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Root {
    agent_type: String,
    session_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Session<'a> {
    agent_type: String,
    session_id: String,
    chat_id: Option<String>,
    cwd: Option<String>,
    session_name: Option<String>,
    launch_title: Option<String>,
    session_file: Option<String>,
    startup_identity_path: Option<String>,
    source_task_id: Option<String>,
    #[serde(borrow)]
    launch_options: Option<&'a RawValue>,
    first_recorded_at: u64,
}

// Serde also accepts positional arrays for a struct. Only named fields establish ownership.
fn object<'a, T: Deserialize<'a>>(bytes: &'a [u8]) -> Result<T> {
    ensure!(bytes.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{'), "expected a JSON object");
    Ok(serde_json::from_slice(bytes)?)
}

fn validate_identity(agent: &str, id: &str) -> Result<()> {
    ensure!(!agent.trim().is_empty() && !id.trim().is_empty(), "blank agentType or sessionId");
    Ok(())
}

fn import(directory: &Path, catalog: &Catalog<'_>) -> Result<usize> {
    let mut db = database::open(directory)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let occupied: bool =
        tx.query_row("SELECT EXISTS(SELECT 1 FROM chats) OR EXISTS(SELECT 1 FROM sessions)", [], |row| row.get(0))?;
    ensure!(!occupied, "chats and sessions must both be empty; refusing to merge or overwrite history");
    insert_chats(&tx, &catalog.chats)?;
    let imported = insert_sessions(&tx, &catalog.sessions)?;
    ensure!(catalog.sessions.is_empty() || imported != 0, "no compatible sessions; review the source");
    let conflict: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM chats c JOIN sessions s
            ON s.agent_type = c.root_agent_type AND s.session_id = c.root_session_id
            WHERE s.chat_id <> c.chat_id)",
        [],
        |row| row.get(0),
    )?;
    ensure!(!conflict, "a root session belongs to a different Chat");
    tx.commit()?;
    Ok(imported)
}

fn insert_chats(tx: &Transaction<'_>, rows: &[&RawValue]) -> Result<()> {
    let mut insert = tx.prepare(
        "INSERT INTO chats
        (chat_id, title, memo, root_agent_type, root_session_id, first_recorded_at)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?;
    for (index, row) in rows.iter().enumerate() {
        let chat: Chat<'_> = object(row.get().as_bytes()).with_context(|| format!("chats[{index}]"))?;
        ensure!(!chat.chat_id.trim().is_empty(), "chats[{index}]: blank chatId");
        let root = chat
            .root
            .map(|raw| object::<Root>(raw.get().as_bytes()))
            .transpose()
            .with_context(|| format!("chats[{index}].root"))?;
        if let Some(root) = &root {
            validate_identity(&root.agent_type, &root.session_id).with_context(|| format!("chats[{index}].root"))?;
        }
        let count = insert
            .execute(params![
                chat.chat_id,
                chat.title,
                chat.memo,
                root.as_ref().map(|r| &r.agent_type),
                root.as_ref().map(|r| &r.session_id),
                chat.first_recorded_at
            ])
            .with_context(|| format!("insert chats[{index}]"))?;
        ensure!(count == 1, "chats[{index}] not inserted");
    }
    Ok(())
}

fn insert_sessions(tx: &Transaction<'_>, rows: &[&RawValue]) -> Result<usize> {
    let mut imported = 0;
    let mut insert = tx.prepare(
        "INSERT INTO sessions
        (agent_type, session_id, chat_id, cwd, session_name, launch_title, session_file,
         startup_identity_path, source_task_id, launch_options, first_recorded_at)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
    )?;
    for (index, row) in rows.iter().enumerate() {
        let session: Session<'_> = object(row.get().as_bytes()).with_context(|| format!("sessions[{index}]"))?;
        validate_identity(&session.agent_type, &session.session_id).with_context(|| format!("sessions[{index}]"))?;
        let options = session.launch_options.map(RawValue::get);
        if let Some(json) = options && (!json.starts_with('{') || validate_launch_options(json).is_err()) {
            eprintln!("Skipped sessions[{index}]: incompatible launchOptions");
            continue;
        }
        let count = insert
            .execute(params![
                session.agent_type,
                session.session_id,
                session.chat_id,
                session.cwd,
                session.session_name,
                session.launch_title,
                session.session_file,
                session.startup_identity_path,
                session.source_task_id,
                options,
                session.first_recorded_at
            ])
            .with_context(|| format!("insert sessions[{index}]"))?;
        ensure!(count == 1, "sessions[{index}] not inserted");
        imported += 1;
    }
    Ok(imported)
}

fn archive(directory: &PathBuf, source: &Path, bytes: &[u8]) -> Result<PathBuf> {
    let archive = directory.join("archive");
    let now = DateTime::<Utc>::from(SystemTime::now());
    let target = archive.join(format!("session-history.{}.json", now.format("%Y%m%d-%H%M%S")));
    FileStore.with(std::slice::from_ref(directory), |access| {
        if access.read(source)? != bytes {
            bail!("source changed during import");
        }
        access.create_dir_all(&archive)?;
        access
            .publish_checked(&target, bytes, PublishMode::Create, |_| Ok(()), |e| e)
            .with_context(|| format!("archive without overwriting {}", target.display()))?;
        access.remove_file(source)?;
        Ok(target)
    })?
}
