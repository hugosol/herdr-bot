use std::{ffi::{OsStr, OsString}, path::{Path, PathBuf}};

pub(crate) fn resolve_node(node: &Path) -> Option<PathBuf> {
    if node.is_absolute() { return Some(node.to_path_buf()); }
    let mut name = OsString::from(node.as_os_str());
    if node.extension().is_none() { name.push(OsStr::new(".exe")); }
    std::env::split_paths(&std::env::var_os("PATH")?)
        .filter(|directory| directory.is_absolute())
        .map(|directory| directory.join(&name)).find(|candidate| candidate.is_file())
}
