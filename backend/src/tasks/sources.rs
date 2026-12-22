use std::{
    collections::{BTreeMap, HashMap},
    io,
    path::{Path, PathBuf},
};

use serde::Serialize;

use super::{Task, TaskError, Tasks, TasksDocument, parse_tasks};
use crate::{
    files::{FileAccess, FileStore, PublishMode},
    suites::valid_id,
    docks::browse::is_link_like,
};

struct Source {
    path: PathBuf,
    original: Option<Vec<u8>>,
    document: TasksDocument,
}

#[derive(Debug, Serialize)]
pub struct Origin {
    path: PathBuf,
    name: String,
    index: usize,
}

#[derive(Debug, Serialize)]
#[serde(tag = "code")]
pub enum Issue {
    #[serde(rename = "tasks-corrupt")]
    Corrupt { path: PathBuf, message: String },
    #[serde(rename = "tasks-unreadable")]
    Unreadable { path: PathBuf, message: String },
    #[serde(rename = "task-id-conflict")]
    Conflict { id: String, sources: Vec<Origin> },
}

#[derive(Debug, Serialize)]
pub struct TaskList {
    pub tasks: Vec<Task>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub issues: Vec<Issue>,
}

#[derive(Clone, Copy)]
enum Identity {
    Unique { file: usize, index: usize },
    Conflict,
}

#[derive(Default)]
pub(crate) struct Snapshot {
    files: Vec<Source>,
    ids: HashMap<String, Identity>,
    failures: Vec<(PathBuf, TaskError)>,
}

impl Tasks {
    pub(crate) fn snapshot(&self) -> Result<Snapshot, TaskError> {
        self.files
            .with(&[self.storage_file.clone(), self.suites.directory.clone()], |access| self.read(access))
            .map_err(TaskError::Unreadable)
    }

    pub(crate) fn read(&self, access: &FileAccess) -> Snapshot {
        Snapshot::scan(access, Some(&self.storage_file), Some(&self.suites.directory))
    }
}

impl Snapshot {
    pub(crate) fn diagnostics(root: Option<&Path>, directory: Option<&Path>) -> Vec<Issue> {
        let paths: Vec<_> = root.into_iter().chain(directory).map(Path::to_owned).collect();
        match FileStore.with(&paths, |access| Self::scan(access, root, directory)) {
            Ok(snapshot) => snapshot.collect_issues(drop),
            Err(_) => paths
                .into_iter()
                .map(|path| Issue::Unreadable {
                    path, message: "无法访问 Task 来源，请检查路径与权限。".into()
                })
                .collect(),
        }
    }

    fn scan(access: &FileAccess, root: Option<&Path>, directory: Option<&Path>) -> Self {
        let mut snapshot = Self::default();
        if let Some(path) = root {
            snapshot.load(access, path.to_owned(), true);
        }
        let Some(directory) = directory else { return snapshot };
        let entries = access.check_directory_path(directory).and_then(|()| access.read_dir(directory));
        let mut entries = match entries {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return snapshot,
            Err(e) => {
                snapshot.failures.push((directory.to_owned(), TaskError::Unreadable(e)));
                return snapshot;
            }
        };
        entries.sort_by_cached_key(|entry| entry.file_name());
        for entry in entries {
            let Ok(id) = entry.file_name().into_string() else { continue };
            if valid_id(&id).is_err() {
                continue;
            }
            let dir = entry.path();
            let path = dir.join("tasks.json");
            if root == Some(path.as_path()) {
                continue;
            }
            let package = access.symlink_metadata(&dir).and_then(|meta| {
                if is_link_like(&meta) {
                    return Err(io::Error::other("Suite 目录不能是链接或重解析点"));
                }
                if !meta.is_dir() {
                    return Ok(false);
                }
                regular_file(access, &dir.join("suite.json"))
            });
            match package {
                Ok(true) => snapshot.load(access, path, false),
                Ok(false) => (),
                Err(e) => snapshot.failures.push((path, TaskError::Unreadable(e))),
            }
        }
        snapshot
    }
}

impl Tasks {
    pub(super) fn change(
        &self,
        change: impl FnOnce(&FileAccess, &mut Snapshot) -> Result<usize, TaskError>,
    ) -> Result<TaskList, TaskError> {
        self.files
            .with(&[self.storage_file.clone(), self.suites.directory.clone()], |access| {
                let mut snapshot = self.read(access);
                let file = change(access, &mut snapshot)?;
                snapshot.files[file].publish(access)?;
                Ok(snapshot.into_list())
            })
            .map_err(TaskError::Unreadable)?
    }
}

fn regular_file(access: &FileAccess, path: &Path) -> io::Result<bool> {
    match access.symlink_metadata(path) {
        Ok(meta) if meta.is_file() && !is_link_like(&meta) => Ok(true),
        Ok(_) => Err(io::Error::other("必须是普通文件，不能是链接或重解析点")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

impl Source {
    fn publish(&self, access: &FileAccess) -> Result<(), TaskError> {
        let bytes =
            serde_json::to_vec_pretty(&self.document).map_err(|e| TaskError::WriteFailed(io::Error::other(e)))?;
        let mode = if self.original.is_some() { PublishMode::Replace } else { PublishMode::Create };
        access
            .publish_checked(
                &self.path,
                &bytes,
                mode,
                |access| {
                    if let Some(parent) = self.path.parent() {
                        access.check_directory_path(parent)?;
                    }
                    let exists = regular_file(access, &self.path)?;
                    if exists != self.original.is_some()
                        || matches!(&self.original, Some(raw) if access.read(&self.path)? != *raw)
                    {
                        return Err(io::Error::other("Task 文件已变化，请重新读取后再保存"));
                    }
                    Ok(())
                },
                |e| e,
            )
            .map_err(TaskError::WriteFailed)
    }
}

impl Snapshot {
    fn load(&mut self, access: &FileAccess, path: PathBuf, root: bool) {
        let read = || -> Result<_, TaskError> {
            if root && let Some(parent) = path.parent() {
                access.check_directory_path(parent).map_err(TaskError::Unreadable)?;
            }
            if !regular_file(access, &path).map_err(TaskError::Unreadable)? {
                return Ok(root.then(|| (None, TasksDocument { tasks: Vec::new() })));
            }
            let raw = access.read(&path).map_err(TaskError::Unreadable)?;
            let document = parse_tasks(&raw)?;
            Ok(Some((Some(raw), document)))
        };
        match read() {
            Ok(Some((original, document))) => {
                let file = self.files.len();
                for (index, task) in document.tasks.iter().enumerate() {
                    self.ids
                        .entry(task.id.clone())
                        .and_modify(|v| *v = Identity::Conflict)
                        .or_insert(Identity::Unique { file, index });
                }
                self.files.push(Source { path, original, document });
            }
            Ok(None) => (),
            Err(e) => self.failures.push((path, e)),
        }
    }

    pub(crate) fn all(&self) -> impl Iterator<Item = (&Path, usize, &Task)> {
        self.files.iter().flat_map(|file| {
            file.document.tasks.iter().enumerate().map(|(index, task)| (file.path.as_path(), index, task))
        })
    }

    pub(crate) fn original(&self, path: &Path) -> Option<&[u8]> {
        self.files.iter().find(|file| file.path == path)?.original.as_deref()
    }

    pub(crate) fn unreadable(&self) -> impl Iterator<Item = &Path> {
        self.failures.iter().map(|(path, _)| path.as_path())
    }

    fn check_complete(&self) -> Result<(), TaskError> {
        if let Some((path, error)) = self.failures.first() {
            return Err(match error {
                TaskError::Corrupt(detail) => TaskError::Corrupt(format!("{}：{detail}", path.display())),
                _ => TaskError::Unreadable(io::Error::other(format!("{}：{}", path.display(), error.message()))),
            });
        }
        Ok(())
    }

    fn locate(&self, id: &str) -> Result<(usize, usize), TaskError> {
        match self.ids.get(id) {
            Some(Identity::Unique { file, index }) => Ok((*file, *index)),
            Some(Identity::Conflict) => {
                let sources = self
                    .all()
                    .filter(|(_, _, task)| task.id == id)
                    .map(|(path, _, task)| format!("{}（{}）", task.name, path.display()))
                    .collect::<Vec<_>>();
                Err(TaskError::Conflict(format!("Task ID「{id}」冲突：{}。请修复重复定义。", sources.join("、"))))
            }
            None => {
                self.check_complete()?;
                Err(TaskError::NotFound)
            }
        }
    }

    pub(crate) fn get(&self, id: &str) -> Result<&Task, TaskError> {
        let (file, index) = self.locate(id)?;
        Ok(&self.files[file].document.tasks[index])
    }

    pub(super) fn create(&mut self, root: &Path, make: impl FnOnce(String) -> Task) -> Result<usize, TaskError> {
        let Some(file) = self.files.first_mut().filter(|file| file.path == root) else {
            return Err(self.failures.remove(0).1);
        };
        let id = super::next_id(|id| self.ids.contains_key(id));
        file.document.tasks.push(make(id));
        Ok(0)
    }

    pub(super) fn modify(
        &mut self,
        id: &str,
        edit: impl FnOnce(&mut Task) -> Result<(), TaskError>,
    ) -> Result<usize, TaskError> {
        let (file, index) = self.locate(id)?;
        edit(&mut self.files[file].document.tasks[index])?;
        Ok(file)
    }

    pub(super) fn delete(&mut self, id: &str) -> Result<usize, TaskError> {
        let (file, index) = self.locate(id)?;
        self.files[file].document.tasks.remove(index);
        Ok(file)
    }

    pub(super) fn into_list(self) -> TaskList {
        let mut tasks = Vec::with_capacity(self.ids.len());
        let issues = self.collect_issues(|task| tasks.push(task));
        TaskList { tasks, issues }
    }

    fn collect_issues(self, mut available: impl FnMut(Task)) -> Vec<Issue> {
        let mut issues: Vec<_> = self
            .failures
            .into_iter()
            .map(|(path, error)| match error {
                TaskError::Corrupt(message) => Issue::Corrupt { path, message },
                _ => Issue::Unreadable { path, message: error.message() },
            })
            .collect();
        let mut conflicts = BTreeMap::<_, Vec<_>>::new();
        for file in self.files {
            for (index, task) in file.document.tasks.into_iter().enumerate() {
                if matches!(self.ids.get(&task.id), Some(Identity::Conflict)) {
                    conflicts.entry(task.id).or_default().push(Origin {
                        path: file.path.clone(),
                        name: task.name,
                        index,
                    });
                } else {
                    available(task);
                }
            }
        }
        issues.extend(conflicts.into_iter().map(|(id, sources)| Issue::Conflict { id, sources }));
        issues
    }
}
