//! Offline upgrade only. The service never scans old Chat directories.
#[cfg(windows)]
use {
    anyhow::{Context, Result, bail, ensure},
    herdr_bot::{InnerAgentImport, files::{FileAccess, FileStore}},
    rusqlite::{Connection, OpenFlags, TransactionBehavior},
    std::{os::windows::fs::MetadataExt, path::{Path, PathBuf}, time::UNIX_EPOCH},
};

#[cfg(not(windows))]
fn main() -> anyhow::Result<()> {
    anyhow::bail!("Orchestrate 历史迁移需要 Windows")
}

#[cfg(windows)]
fn main() -> Result<()> {
    const USAGE: &str = "migrate-orchestrate-history --data <core.roots.data> [--apply]\n停服后运行。默认只预览，--apply 备份并升级版本 1，导入 Orchestrate 历史。";
    let mut args = std::env::args_os().skip(1);
    let mut data = None;
    let mut apply = false;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--data") if data.is_none() => data = Some(PathBuf::from(args.next().context(USAGE)?)),
            Some("--apply") => apply = true,
            Some("--help" | "-h") => { println!("{USAGE}"); return Ok(()); }
            _ => bail!(USAGE),
        }
    }
    let data = data.context(USAGE)?;
    let counts = migrate(&data, apply).with_context(|| format!("迁移失败：{}", data.display()))?;
    let action = if apply { "已导入" } else { "仅预览，待导入" };
    println!("{action} {} 条，重复 {} 条，格式无效 {} 条。", counts.imported, counts.duplicate, counts.invalid);
    Ok(())
}

#[cfg(windows)]
#[derive(Default, Debug, PartialEq)]
struct Counts {
    imported: usize,
    duplicate: usize,
    invalid: usize,
}

#[cfg(windows)]
fn migrate(data: &Path, apply: bool) -> Result<Counts> {
    let data = std::path::absolute(data)?;
    FileStore.with(std::slice::from_ref(&data), |files| -> Result<_> {
        files.check_directory_path(&data)?;
        let path = data.join("herdr-bot.db");
        let root = data.join("pi-durable-native");
        files.check_directory_path(&root)?;
        let exists = files.try_exists(&path)?;
        let mut db = if exists {
            let meta = files.symlink_metadata(&path)?;
            ensure!(meta.is_file() && meta.file_attributes() & 0x400 == 0, "数据库不能是链接或重解析点");
            let flags = if apply { OpenFlags::SQLITE_OPEN_READ_WRITE } else { OpenFlags::SQLITE_OPEN_READ_ONLY };
            Connection::open_with_flags(&path, flags)?
        } else {
            ensure!(files.try_exists(&root)?, "未找到 herdr-bot.db 或 pi-durable-native，请检查 --data");
            let db = Connection::open_in_memory()?;
            db.execute_batch(include_str!("migrate-orchestrate-history/schema-v2.sql"))?;
            db
        };
        let version: i64 = db.pragma_query_value(None, "user_version", |row| row.get(0))?;
        ensure!(matches!(version, 1 | 2), "不支持的数据库结构版本 {version}");
        db.prepare("SELECT chats.chat_id, sessions.session_id FROM chats, sessions LIMIT 0")?;
        if version == 2 {
            db.prepare("SELECT chat_id FROM inner_chats LIMIT 0")?;
        }
        if !apply {
            println!("{}", match (exists, version) {
                (false, _) => "将新建版本 2 数据库。",
                (_, 1) => "将备份并升级数据库版本 1 到版本 2。",
                _ => "当前数据库已是版本 2。",
            });
            return import(files, &root, &db, false, version);
        }
        if version == 1 {
            let backup = data.join(format!("herdr-bot.v1.{}.db", herdr_bot::agents::new_launch_id()));
            db.execute("VACUUM INTO ?", [backup.to_str().context("备份路径无效")?])?;
            println!("版本 1 备份：{}", backup.display());
        }
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if version == 1 {
            tx.execute_batch(include_str!("../../database/001_to_002_inner_chats.sql"))?;
        }
        let counts = import(files, &root, &tx, true, version)?;
        tx.commit()?;
        if !exists {
            db.execute("VACUUM INTO ?", [path.to_str().context("数据库路径无效")?])?;
        }
        Ok(counts)
    })?
}

#[cfg(windows)]
fn import(files: &FileAccess, root: &Path, db: &Connection, apply: bool, version: i64) -> Result<Counts> {
    let mut counts = Counts::default();
    if !files.try_exists(root)? { return Ok(counts); }
    for entry in files.read_dir(root)? {
        if !entry.file_type()?.is_dir() { continue; }
        let dir = entry.path();
        files.check_directory_path(&dir)?;
        let path = dir.join("chat.json");
        if !files.try_exists(&path)? { continue; }
        let meta = files.symlink_metadata(&path)?;
        ensure!(meta.is_file() && meta.file_attributes() & 0x400 == 0, "不是普通文件：{}", path.display());
        let id = entry.file_name();
        let id = id.to_str().unwrap_or_default();
        let bytes = files.read(&path).with_context(|| format!("无法读取 {}", path.display()))?;
        let Some(chat) = InnerAgentImport::parse(id, &bytes) else {
            counts.invalid += 1;
            continue;
        };
        let inserted = if apply {
            let recorded = meta.modified()?.duration_since(UNIX_EPOCH)?.as_millis() as u64;
            chat.insert(db, recorded)?
        } else {
            version == 1 || !db.prepare_cached("SELECT 1 FROM inner_chats WHERE chat_id=?")?.exists([id])?
        };
        if inserted { counts.imported += 1; } else { counts.duplicate += 1; }
    }
    Ok(counts)
}

#[cfg(all(windows, test))]
#[path = "migrate-orchestrate-history/tests.rs"]
mod tests;
