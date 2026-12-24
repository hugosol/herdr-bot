//! A launch only receives a complete tree. Never repair, replace or remove a tree
//! already handed to another process, even when its contents no longer match.
use std::{io, path::{Path, PathBuf}};
use sha2::{Digest, Sha256};
use crate::{agents::new_launch_id, files::{FileAccess, FileStore}};
use super::super::{Suites, mcp_paths::{MCP, uses_plugin_root}};

type Output = (&'static str, String);

pub(super) struct Assembly {
    pub path: PathBuf,
    files: Vec<Output>,
    private: bool,
}

impl Assembly {
    pub fn new(suites: &Suites, id: &str, files: Vec<Output>, publish: bool) -> Option<Self> {
        if files.is_empty() { return None; }
        // OMP expands these tokens inside arbitrary MCP values, including argv.
        // A server can use that directory for mutable per-launch state.
        let private = files.iter().any(|(name, text)| *name == MCP && uses_plugin_root(text));
        let key = if private && publish {
            new_launch_id()
        } else {
            let mut hash = Sha256::new();
            for (name, text) in &files {
                for part in [*name, text.as_str()] {
                    hash.update((part.len() as u64).to_be_bytes());
                    hash.update(part.as_bytes());
                }
            }
            format!("{:x}", hash.finalize())
        };
        Some(Self { path: suites.generated_directory.join(id).join(key), files, private })
    }

    pub fn publish(&self, store: &FileStore) -> io::Result<()> {
        let directory = self.path.parent().unwrap();
        store.with(&[directory.to_path_buf()], |access| {
            let mcp = self.files.iter().any(|(name, _)| *name == MCP);
            if mcp {
                access.check_directory_path(&self.path.join("mcp"))?;
            } else {
                access.check_directory_path(&self.path)?;
            }
            if access.try_exists(&self.path)? {
                return self.verify(access, mcp);
            }
            access.create_dir_all(directory)?;
            let staging = directory.join(format!(".tmp-{}", new_launch_id()));
            access.create_dir(&staging)?;
            let result = self.write(access, &staging, mcp);
            if let Err(error) = result {
                // Only the exclusively created staging directory belongs to us.
                if let Err(cleanup) = access.remove_dir_all(&staging) {
                    return Err(io::Error::other(format!("{error}；清理临时装配失败：{cleanup}")));
                }
                return Err(error);
            }
            Ok(())
        })?
    }

    fn write(&self, access: &FileAccess, staging: &Path, mcp: bool) -> io::Result<()> {
        if mcp { access.create_dir(staging.join("mcp"))?; }
        for (name, text) in &self.files {
            access.create(staging.join(name), text.as_bytes())?;
        }
        access.rename_directory(staging, &self.path)
    }

    fn verify(&self, access: &FileAccess, mcp: bool) -> io::Result<()> {
        if self.private {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "私有装配目录已存在"));
        }
        // Native discovery can load additional files, even if our own match.
        if access.read_dir(&self.path)?.len() != self.files.len()
            || (mcp && access.read_dir(self.path.join("mcp"))?.len() != 1)
        {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "缓存目录内容不匹配"));
        }
        for (name, text) in &self.files {
            let path = self.path.join(name);
            let metadata = access.symlink_metadata(&path)?;
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                if metadata.file_attributes() & 0x400 != 0 {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, format!("缓存文件是重解析点：{name}")));
                }
            }
            if !metadata.is_file() || metadata.len() != text.len() as u64 || access.read(&path)? != text.as_bytes() {
                return Err(io::Error::new(io::ErrorKind::InvalidData, format!("缓存文件内容不匹配：{name}")));
            }
        }
        Ok(())
    }
}
