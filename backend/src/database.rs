use std::path::Path;

use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OpenFlags};

use crate::files::FileStore;

const SCHEMA: &str = include_str!("../database/schema.sql");
const VERSION: i64 = 4;

/// Open before binding the listener. Only a new database gets initialized;
/// opening a damaged or incompatible database must never recreate its tables.
pub fn open(directory: &Path) -> Result<Connection> {
    let path = directory.join("pi-argonauts.db");
    FileStore
        .with(&[directory.to_owned()], |files| -> Result<Connection> {
            files.check_directory_path(directory)?;
            files.create_dir_all(directory)?;
            ensure!(
                !files.try_exists(&directory.join("herdr-bot.db"))?,
                "发现旧数据库 herdr-bot.db。请停服备份，在安装目录预览 python scripts/migrate-pi-argonauts.py --root .，核对后追加 --apply。"
            );
            let existing = files.try_exists(&path)?;
            let mut flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
            if existing {
                let metadata = files.symlink_metadata(&path)?;
                ensure!(
                    metadata.is_file() && !crate::docks::browse::is_link_like(&metadata),
                    "数据库必须是普通文件，不能是链接或重解析点"
                );
            } else {
                flags |= OpenFlags::SQLITE_OPEN_CREATE;
            }
            let mut db = Connection::open_with_flags(&path, flags)?;
            db.pragma_update(None, "foreign_keys", true)?;
            if !existing {
                let transaction = db.transaction()?;
                transaction.execute_batch(SCHEMA)?;
                transaction.commit()?;
            }
            let version: i64 = db.pragma_query_value(None, "user_version", |row| row.get(0))?;
            ensure!(!(1..VERSION).contains(&version), "数据库结构版本为 {version}，请停服备份，按源码提交 7865239f 的 docs/usage.md 升级到版本 {VERSION} 后再迁移。");
            ensure!(version == VERSION, "不支持的数据库结构版本 {version}，需要版本 {VERSION}");
            db.prepare("SELECT agents.agent_id, sessions.session_id FROM agents, sessions LIMIT 0")?;
            db.prepare("SELECT agent_id, conversation_id, name, dock_id, first_recorded_at FROM inner_agents LIMIT 0")?;
            Ok(db)
        })?
        .with_context(|| format!("打开运行数据库失败：{}", path.display()))
}
