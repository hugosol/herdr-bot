use std::path::{Path, PathBuf};

use serde::Serialize;

use super::{GitCommand, GitError, command_failed, head_oid, worktree_root};

const LOG: &[&str] = &[
    "log", "--no-show-signature", "--no-notes", "--no-decorate", "--no-color", "--encoding=UTF-8",
];
const RECORD_PAGE_SIZE: usize = 20;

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

fn history_root(registered_root: &str, command: GitCommand<'_>) -> Result<PathBuf, GitError> {
    worktree_root(registered_root, command)?
        .ok_or_else(|| GitError::Failed("该 Dock 不是 Git 工作树。".to_string()))
}

pub(crate) fn history(
    registered_root: &str,
    branch: Option<&str>,
    query: &str,
    offset: usize,
    command: GitCommand<'_>,
) -> Result<History, GitError> {
    let root = history_root(registered_root, command)?;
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
    let mut args = LOG.to_vec();
    args.extend(["--format=%H%x00%an%x00%aI%x00%s", &limit, &skip]);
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

#[derive(Serialize)]
pub(crate) struct Revision {
    id: String,
    parent: Option<String>,
}

pub(crate) fn revision(
    registered_root: &str,
    id: &str,
    command: GitCommand<'_>,
) -> Result<Revision, GitError> {
    let root = history_root(registered_root, command)?;
    let id = resolve_revision(&root, id, command)?;
    let parent = parents(&root, &id, command)?.into_iter().next();
    Ok(Revision { id, parent })
}

pub(super) fn resolve_revision(
    root: &Path,
    id: &str,
    command: GitCommand<'_>,
) -> Result<String, GitError> {
    if id == "HEAD" {
        return head_oid(root, command)?.ok_or_else(|| {
            GitError::InvalidRevision("当前工作树还没有 HEAD 提交，无法比较所选版本。".into())
        });
    }
    fixed_commit(root, id, command)
}

fn fixed_commit(root: &Path, id: &str, command: GitCommand<'_>) -> Result<String, GitError> {
    let invalid = || GitError::InvalidRevision("请选择完整的本地提交 ID。".into());
    if !matches!(id.len(), 40 | 64) || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(invalid());
    }
    let oid = resolve_commit(root, id, command)?;
    // 在 SHA-256 仓库中，40 位仍可能只是一个唯一前缀。
    if !oid.eq_ignore_ascii_case(id) {
        return Err(invalid());
    }
    Ok(oid)
}

pub(super) fn root_commit(root: &Path, id: &str, command: GitCommand<'_>) -> Result<String, GitError> {
    let id = fixed_commit(root, id, command)?;
    if !parents(root, &id, command)?.is_empty() {
        return Err(GitError::InvalidRevision("只有根提交可以与空树比较。".into()));
    }
    Ok(id)
}

// 浅克隆边界的日志会省略父提交，只有原始提交头能区分边界与真正的根提交。
fn parents(root: &Path, id: &str, command: GitCommand<'_>) -> Result<Vec<String>, GitError> {
    let raw = git(root, command, &["cat-file", "commit", id])?;
    raw.split(|&b| b == b'\n')
        .skip(1) // tree
        .map_while(|line| line.strip_prefix(b"parent "))
        .map(|oid| std::str::from_utf8(oid).map(str::to_owned).map_err(|_| invalid_record()))
        .collect()
}

/// 只在本地分支可达的提交中判断短 ID 是否唯一。分支名、标签及其指向的提交不能替代对象本身。
fn resolve_commit(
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

pub(crate) enum RecordRange {
    Mainline { source: String, target: String },
    Merge(String),
}

#[derive(Default, Serialize)]
pub(crate) struct Records {
    commits: Vec<Record>,
    total: usize,
}

#[derive(Serialize)]
struct Record {
    #[serde(flatten)]
    commit: Commit,
    parents: Vec<String>,
    body: String,
}

pub(crate) fn records(
    registered_root: &str,
    range: RecordRange,
    offset: usize,
    command: GitCommand<'_>,
) -> Result<Records, GitError> {
    if offset > i32::MAX as usize {
        return Err(GitError::InvalidRevision("提交记录的分页位置无效。".into()));
    }
    let root = history_root(registered_root, command)?;
    match range {
        RecordRange::Mainline { source, target } if source == "empty" => {
            let target = root_commit(&root, &target, command)?;
            record_page(&root, &[&target], 1, offset, command)
        }
        RecordRange::Mainline { source, target } => {
            let target = fixed_commit(&root, &target, command)?;
            if source.eq_ignore_ascii_case(&target) {
                return Ok(Records::default());
            }
            let source = fixed_commit(&root, &source, command)?;
            let range = format!("{source}..{target}");
            let total = record_count(&root, &[&range], command)?;
            if total == 0 {
                return Ok(Records::default());
            }
            // A..B 也能列出分叉后的提交。沿 B 的第一父链恰好走 total 步必须到达 A。
            let boundary = git(&root, command, &[
                "rev-list", "--first-parent", "-1", &format!("--skip={total}"), &target, "--",
            ])?;
            if boundary.trim_ascii() != source.as_bytes() {
                return Ok(Records::default());
            }
            record_page(&root, &[&range], total, offset, command)
        }
        RecordRange::Merge(id) => {
            let id = fixed_commit(&root, &id, command)?;
            if parents(&root, &id, command)?.len() < 2 {
                return Ok(Records::default());
            }
            // 一次遍历所有父提交的第一父链，同层去重。排除第一父提交的全部可达历史。
            let tips = format!("{id}^@");
            let exclude = format!("^{id}^1");
            let range = ["--topo-order", tips.as_str(), exclude.as_str()];
            let total = record_count(&root, &range, command)?;
            record_page(&root, &range, total, offset, command)
        }
    }
}

fn invalid_record() -> GitError {
    GitError::Failed("无法解析 Git 的提交记录。".into())
}

fn record_count(root: &Path, range: &[&str], command: GitCommand<'_>) -> Result<usize, GitError> {
    let mut args = vec!["rev-list", "--first-parent", "--count"];
    args.extend_from_slice(range);
    args.push("--");
    let bytes = git(root, command, &args)?;
    std::str::from_utf8(&bytes).map_err(|_| invalid_record())?
        .trim().parse().map_err(|_| invalid_record())
}

fn record_page(
    root: &Path,
    range: &[&str],
    total: usize,
    offset: usize,
    command: GitCommand<'_>,
) -> Result<Records, GitError> {
    let size = total.saturating_sub(offset).min(RECORD_PAGE_SIZE);
    if size == 0 {
        return Ok(Records { commits: Vec::new(), total });
    }
    let mut args = LOG.to_vec();
    let limit = format!("--max-count={size}");
    let skip = format!("--skip={offset}");
    args.extend([
        "--first-parent", "-z", "--format=%H%x00%P%x00%an%x00%aI%x00%B", &limit, &skip,
    ]);
    args.extend_from_slice(range);
    args.push("--");
    let log = git(root, command, &args)?;
    let text = String::from_utf8_lossy(&log);
    let mut fields = text.split_terminator('\0');
    let mut commits = Vec::with_capacity(size);
    for _ in 0..size {
        let id = fields.next().ok_or_else(invalid_record)?;
        let parent_ids = fields.next().ok_or_else(invalid_record)?;
        let author = fields.next().ok_or_else(invalid_record)?;
        let date = fields.next().ok_or_else(invalid_record)?;
        let message = fields.next().ok_or_else(invalid_record)?;
        let (subject, body) = message.split_once('\n').unwrap_or((message, ""));
        let body = body.strip_prefix('\n').unwrap_or(body);
        commits.push(Record {
            commit: Commit {
                id: id.to_owned(),
                subject: subject.to_owned(),
                author: author.to_owned(),
                date: date.to_owned(),
            },
            parents: if parent_ids.is_empty() {
                parents(root, id, command)?
            } else {
                parent_ids.split_ascii_whitespace().map(str::to_owned).collect()
            },
            body: body.strip_suffix('\n').unwrap_or(body).to_owned(),
        });
    }
    commits.reverse();
    Ok(Records { commits, total })
}

fn git(root: &Path, command: GitCommand<'_>, args: &[&str]) -> Result<Vec<u8>, GitError> {
    let output = command.run(root, args)?;
    if !output.status.success() {
        return Err(command_failed(&format!("git {}", args[0]), &output));
    }
    Ok(output.stdout)
}
