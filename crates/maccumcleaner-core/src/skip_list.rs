//! User-managed exclusion list. Every scanner and remover must consult this
//! before flagging or touching a path. See docs/SPEC.md §5.10.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default)]
pub struct SkipList {
    paths: Vec<PathBuf>,
}

impl SkipList {
    pub fn add(&mut self, path: impl Into<PathBuf>) {
        self.paths.push(path.into());
    }

    pub fn contains(&self, path: &Path) -> bool {
        self.paths.iter().any(|p| path.starts_with(p))
    }

    // TODO: persist to/load from app-support storage (e.g. a JSON file under
    // `~/Library/Application Support/<bundle id>/skip_list.json`).
}
