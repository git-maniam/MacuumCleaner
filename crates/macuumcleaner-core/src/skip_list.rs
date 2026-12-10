//! User-managed exclusion list. Every scanner and remover must consult this
//! before flagging or touching a path. See docs/SPEC.md §5.10.
//!
//! Persistence format: one UTF-8 path per line, `\n` separated. Paths that
//! contain a newline cannot be represented and are rejected.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default)]
pub struct SkipList {
    paths: Vec<PathBuf>,
}

fn validate(path: &Path) -> io::Result<&str> {
    let s = path.to_str().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "skip-list path is not valid UTF-8")
    })?;
    if s.is_empty() || s.contains('\n') || s.contains('\r') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "skip-list path is empty or contains a newline",
        ));
    }
    Ok(s)
}

impl SkipList {
    /// Adds a path. Paths that cannot be persisted (empty, non-UTF-8, or
    /// containing a newline) are rejected. Duplicates are ignored.
    pub fn add(&mut self, path: impl Into<PathBuf>) -> io::Result<()> {
        let path = path.into();
        validate(&path)?;
        if !self.paths.contains(&path) {
            self.paths.push(path);
        }
        Ok(())
    }

    /// Removes an exact entry. Returns whether it was present.
    pub fn remove(&mut self, path: &Path) -> bool {
        let before = self.paths.len();
        self.paths.retain(|p| p != path);
        self.paths.len() != before
    }

    /// Component-wise prefix match: `/a/b` covers `/a/b/c` but not `/a/bc`.
    pub fn contains(&self, path: &Path) -> bool {
        self.paths.iter().any(|p| path.starts_with(p))
    }

    pub fn paths(&self) -> &[PathBuf] {
        &self.paths
    }

    /// `<home>/Library/Application Support/MacuumCleaner/skip_list.txt`
    pub fn default_path(home: &Path) -> PathBuf {
        home.join("Library/Application Support/MacuumCleaner/skip_list.txt")
    }

    /// Atomically writes the list (temp file + rename), creating parent dirs.
    pub fn save(&self, file: &Path) -> io::Result<()> {
        let mut out = String::new();
        for p in &self.paths {
            out.push_str(validate(p)?);
            out.push('\n');
        }
        let parent = match file.parent() {
            Some(p) if !p.as_os_str().is_empty() => p,
            _ => Path::new("."),
        };
        fs::create_dir_all(parent)?;
        let mut tmp_name = file
            .file_name()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?
            .to_os_string();
        tmp_name.push(format!(".tmp{}", std::process::id()));
        let tmp = parent.join(tmp_name);
        let res = (|| {
            let mut f = fs::File::create(&tmp)?;
            f.write_all(out.as_bytes())?;
            f.sync_all()?;
            fs::rename(&tmp, file)
        })();
        if res.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        res
    }

    /// Loads a list; a missing file yields an empty list.
    pub fn load(file: &Path) -> io::Result<SkipList> {
        let text = match fs::read_to_string(file) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(SkipList::default()),
            Err(e) => return Err(e),
        };
        let mut list = SkipList::default();
        for line in text.lines().filter(|l| !l.is_empty()) {
            list.add(line)?;
        }
        Ok(list)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefix_is_component_wise() {
        let mut l = SkipList::default();
        l.add("/a/b").unwrap();
        assert!(l.contains(Path::new("/a/b")));
        assert!(l.contains(Path::new("/a/b/c")));
        assert!(!l.contains(Path::new("/a/bc")));
    }

    #[test]
    fn add_remove_paths() {
        let mut l = SkipList::default();
        l.add("/x").unwrap();
        l.add("/x").unwrap();
        assert_eq!(l.paths().len(), 1);
        assert!(l.remove(Path::new("/x")));
        assert!(!l.remove(Path::new("/x")));
        assert!(l.paths().is_empty());
    }

    #[test]
    fn rejects_newline() {
        let mut l = SkipList::default();
        assert!(l.add("/a\nb").is_err());
    }

    #[test]
    fn roundtrip_creates_parents() {
        let dir = tempfile::tempdir().unwrap();
        let file = SkipList::default_path(dir.path());
        let mut l = SkipList::default();
        l.add("/a/b").unwrap();
        l.add("/c d/é").unwrap();
        l.save(&file).unwrap();
        let loaded = SkipList::load(&file).unwrap();
        assert_eq!(loaded.paths(), l.paths());
        // no leftover temp files
        let n = fs::read_dir(file.parent().unwrap()).unwrap().count();
        assert_eq!(n, 1);
    }

    #[test]
    fn missing_file_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        let l = SkipList::load(&dir.path().join("nope.txt")).unwrap();
        assert!(l.paths().is_empty());
    }
}
