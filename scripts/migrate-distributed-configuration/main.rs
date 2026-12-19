mod config;
mod definitions;
mod storage;

use std::{
    collections::BTreeMap,
    env,
    path::{Component, Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};
use herdr_bot::files::FileStore;
use storage::{Change, Copy};

const USAGE: &str = "migrate-distributed-configuration --root <副本绝对路径> --backup-directory <新备份绝对路径> [--apply <revision> | --restore <revision>] [--confirm-stopped]";

fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    if args == ["--help"] {
        println!("{USAGE}\n默认仅预览，写入必须显式确认已停服。仅处理按交付布局准备的独立副本。");
        return Ok(());
    }
    let [root_flag, root, backup_flag, backup, rest @ ..] = &args[..] else { bail!(USAGE) };
    ensure!(root_flag == "--root" && backup_flag == "--backup-directory", "{USAGE}");
    let (mode, revision) = match rest {
        [] => ("preview", None),
        [action, revision, stopped]
            if matches!(action.as_str(), "--apply" | "--restore") && stopped == "--confirm-stopped" =>
        {
            (action.as_str(), Some(revision.as_str()))
        }
        _ => bail!("写入须先停服再显式确认。{USAGE}"),
    };
    let root = Path::new(root);
    let backup = Path::new(backup);
    storage::location(root)?;
    storage::location(backup)?;
    ensure!(!backup.starts_with(root) && !root.starts_with(backup), "备份与副本必须位于互不包含的目录");
    FileStore.with(&[root.to_owned(), backup.to_owned()], |access| {
        let copy = Copy { root, backup, access };
        ensure!(copy.directory(root)?, "副本不存在");
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        ensure!(
            Some(access.canonicalize(root)?) != std::fs::canonicalize(source).ok(),
            "不能在当前源码仓库直接运行迁移"
        );
        if mode == "--restore" {
            ensure!(copy.directory(backup)?, "备份不存在");
            return copy.recover(revision, true);
        }
        let changes = inspect(&copy)?;
        copy.plan(&changes, revision)
    })?
}

fn valid_id(id: &str) -> bool {
    herdr_bot::suites::valid_id(id).is_ok()
}

fn managed(path: &Path) -> bool {
    let parts: Option<Vec<_>> = path
        .components()
        .map(|part| match part {
            Component::Normal(name) => name.to_str(),
            _ => None,
        })
        .collect();
    let Some(parts) = parts else { return false };
    match parts.as_slice() {
        ["herdr-bot.toml" | "config.toml" | "config.local.toml" | "setup.toml"] => true,
        ["meta-data", "tasks.json" | "task-options.toml"] => true,
        [
            "meta-data",
            "suites",
            id,
            "tasks.json" | "suite.json" | "mcp.json" | "lsp.json" | "dap.json" | "setup.toml",
        ] => valid_id(id),
        ["meta-data", "bots" | "workflow-maps", name] => {
            name.ends_with(".json") && !name.contains(':') && !name.eq_ignore_ascii_case("auth.json")
        }
        _ => false,
    }
}

fn text(raw: &[u8]) -> Result<&str> {
    std::str::from_utf8(raw).context("文件不是 UTF-8")
}

fn table(raw: &[u8]) -> Result<toml::Table> {
    toml::from_str(text(raw)?.trim_start_matches('\u{feff}')).map_err(|_| anyhow::anyhow!("TOML 格式无效"))
}

fn field<'a>(table: &'a toml::Table, key: &str) -> Option<&'a toml::Value> {
    let mut parts = key.split('.');
    let mut item = table.get(parts.next()?)?;
    for part in parts {
        item = item.get(part)?;
    }
    Some(item)
}

fn inspect(copy: &Copy<'_>) -> Result<Vec<Change>> {
    let mut changes = Vec::new();
    let mut problems = Vec::new();
    let mut tasks = BTreeMap::new();
    let mut inspect_file = |path: PathBuf, kind: &str| -> Result<Option<toml::Table>> {
        ensure!(managed(&path), "不是允许迁移的定义：{}", path.display());
        let before = copy.read(&copy.root.join(&path))?;
        if kind == "tasks" {
            tasks.insert(path, before);
            return Ok(None);
        }
        let Some(before) = before else { return Ok(None) };
        let mut parsed = None;
        let result = (|| -> Result<Option<Vec<u8>>> {
            let raw = text(&before)?;
            if kind == "toml" {
                if path.parent() == Some(Path::new("")) {
                    parsed = Some(table(&before)?);
                }
                let after = config::migrate(raw)?;
                Ok((after != raw).then(|| after.into_bytes()))
            } else {
                definitions::rewrite(raw, kind)
            }
        })();
        match result {
            Ok(Some(after)) => changes.push(Change { path, before: Some(before), after }),
            Ok(None) => (),
            Err(e) => problems.push(format!("{}：{e}", path.display())),
        }
        Ok(parsed)
    };
    let main = inspect_file("herdr-bot.toml".into(), "toml")?.context("需要有效的 herdr-bot.toml")?;
    let local = match main.get("local_file").and_then(toml::Value::as_str) {
        Some(name @ ("config.local.toml" | "config.toml")) => inspect_file(name.into(), "toml")?,
        _ => bail!("副本的 local_file 必须为 config.local.toml 或 config.toml"),
    };
    inspect_file("setup.toml".into(), "toml")?;
    inspect_file("meta-data/task-options.toml".into(), "toml")?;
    inspect_file("meta-data/tasks.json".into(), "tasks")?;
    for folder in ["suites", "bots", "workflow-maps"] {
        let relative = Path::new("meta-data").join(folder);
        let absolute = copy.root.join(&relative);
        if !copy.directory(&absolute)? {
            continue;
        }
        let mut entries = copy.access.read_dir(&absolute)?;
        entries.sort_by_cached_key(|entry| entry.file_name());
        for entry in entries {
            let name = entry.file_name().into_string().map_err(|_| anyhow::anyhow!("定义文件名不是 UTF-8"))?;
            let path = relative.join(&name);
            if folder != "suites" {
                if name.ends_with(".json") {
                    inspect_file(path, if folder == "bots" { "bot" } else { "map" })?;
                }
            } else if valid_id(&name) && !entry.file_type()?.is_file() && copy.directory(&entry.path())? {
                if !copy.access.try_exists(entry.path().join("suite.json"))? {
                    continue;
                }
                for file in ["suite.json", "mcp.json", "lsp.json", "dap.json"] {
                    inspect_file(path.join(file), file)?;
                }
                inspect_file(path.join("setup.toml"), "toml")?;
                inspect_file(path.join("tasks.json"), "tasks")?;
            }
        }
    }
    if let Some(local) = local {
        for (old, new) in config::MOVES {
            for (a, b) in [(&main, &local), (&local, &main)] {
                if let (Some(x), Some(y)) = (field(a, old), field(b, new))
                    && x != y
                {
                    problems.push(format!("主配置与本机配置的 {old} 和 {new} 值不同"));
                }
            }
        }
    }
    if let Err(error) = definitions::tasks(tasks, &mut changes) {
        problems.push(format!("{error:#}"));
    }
    if !problems.is_empty() {
        for change in changes {
            eprintln!("待变更：{}", change.path.display());
        }
        bail!("冲突，未写入文件或备份 {}：\n{}", copy.backup.display(), problems.join("\n"));
    }
    Ok(changes)
}
