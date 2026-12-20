use std::path::Path;

use serde::Serialize;

use super::{GitCommand, GitError, command_failed, worktree_root};

const PAGE_SIZE: usize = 30;
const MIN_PREFIX: usize = 4;

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct History {
    branches: Vec<String>,
    branch: Option<String>,
    commits: Vec<Commit>,
    has_more: bool,
}

#[derive(Serialize)]
struct Commit {
    id: String,
    subject: String,
    author: String,
    date: String,
}

pub(crate) fn history(
    registered_root: &str,
    branch: Option<&str>,
    query: &str,
    offset: usize,
    command: GitCommand<'_>,
) -> Result<History, GitError> {
    let root = worktree_root(registered_root, command)?
        .ok_or_else(|| GitError::Failed("该 zone 不是 Git 工作树。".to_string()))?;
    let refs = git(
        &root,
        command,
        &[
            "for-each-ref",
            "--sort=refname",
            "--format=%(refname:lstrip=2)%09%(objectname)%09%(HEAD)",
            "refs/heads/",
        ],
    )?;
    let refs = std::str::from_utf8(&refs)
        .map_err(|_| GitError::Failed("无法读取本地分支名。".to_string()))?;
    let mut page = History::default();
    let mut tip = None;
    for line in refs.lines() {
        let mut fields = line.split('\t');
        let (Some(name), Some(oid), Some(current)) = (fields.next(), fields.next(), fields.next())
        else {
            return Err(GitError::Failed("无法解析 Git 的本地分支记录。".to_string()));
        };
        let selected = match branch {
            Some(requested) => name == requested,
            None => tip.is_none() || current == "*",
        };
        if selected {
            page.branch = Some(name.to_string());
            tip = Some(oid);
        }
        page.branches.push(name.to_string());
    }
    if branch.is_some() && tip.is_none() {
        return Err(GitError::InvalidRevision("找不到所选的本地分支，请重新选择。".to_string()));
    }
    if offset > i32::MAX as usize || query.contains(['\0', '\n', '\r']) {
        return Err(GitError::InvalidRevision("提交历史的搜索词或分页位置无效。".to_string()));
    }

    let limit = format!("--max-count={}", PAGE_SIZE + 1);
    let skip = format!("--skip={offset}");
    let mut args = vec![
        "log",
        "--no-show-signature",
        "--no-notes",
        "--no-decorate",
        "--no-color",
        "--encoding=UTF-8",
        "--format=%H%x00%an%x00%aI%x00%s",
        &limit,
        &skip,
    ];
    let id;
    let grep;
    if query.len() >= MIN_PREFIX && query.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        id = resolve_commit(&root, query, command)?;
        if offset != 0 {
            return Ok(page);
        }
        args.extend(["--no-walk", id.as_str()]);
    } else if let Some(oid) = tip {
        if !query.is_empty() {
            grep = format!("--grep={query}");
            args.extend(["--fixed-strings", "--regexp-ignore-case", grep.as_str()]);
        }
        args.push(oid);
    } else {
        return Ok(page);
    }
    args.push("--");
    let log = git(&root, command, &args)?;
    for line in String::from_utf8_lossy(&log).lines() {
        if page.commits.len() == PAGE_SIZE {
            page.has_more = true;
            break;
        }
        let mut fields = line.splitn(4, '\0');
        let (Some(id), Some(author), Some(date), Some(subject)) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            return Err(GitError::Failed("无法解析 Git 的提交记录。".to_string()));
        };
        page.commits.push(Commit {
            id: id.to_string(),
            subject: subject.to_string(),
            author: author.to_string(),
            date: date.to_string(),
        });
    }
    Ok(page)
}

/// 只在本地分支可达的提交中判断短 ID 是否唯一。分支名、标签及其指向的提交不能替代对象本身。
pub(super) fn resolve_commit(
    root: &Path,
    id: &str,
    command: GitCommand<'_>,
) -> Result<String, GitError> {
    if !(MIN_PREFIX..=64).contains(&id.len()) || !id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(GitError::InvalidRevision("请输入至少 4 位的十六进制提交 ID。".to_string()));
    }
    let prefix = id.to_ascii_lowercase();
    let candidates = git(root, command, &["rev-parse", &format!("--disambiguate={prefix}")])?;
    let candidates = String::from_utf8_lossy(&candidates);
    let mut found = None;
    for oid in candidates.lines() {
        if !oid.starts_with(&prefix) || git(root, command, &["cat-file", "-t", oid])? != b"commit\n" {
            continue;
        }
        let heads = git(
            root,
            command,
            &[
                "for-each-ref",
                "--count=1",
                "--format=%(refname)",
                &format!("--contains={oid}"),
                "refs/heads/",
            ],
        )?;
        if heads.is_empty() {
            continue;
        }
        if found.replace(oid).is_some() {
            return Err(GitError::InvalidRevision(
                "该提交 ID 匹配多个本地提交，请补全 ID。".to_string(),
            ));
        }
    }
    found.map(str::to_owned).ok_or_else(|| {
        GitError::InvalidRevision("在本地分支历史中找不到该提交，请重新选择。".to_string())
    })
}

fn git(root: &Path, command: GitCommand<'_>, args: &[&str]) -> Result<Vec<u8>, GitError> {
    let output = command.run(root, args)?;
    if !output.status.success() {
        return Err(command_failed(&format!("git {}", args[0]), &output));
    }
    Ok(output.stdout)
}
