//! Filesystem-backed [`Remover`]: moves items to a trash directory or deletes
//! them permanently. See docs/SPEC.md §4.3.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::fsutil::dir_size;
use crate::skip_list::SkipList;
use crate::{RemoveError, RemoveOptions, RemoveReport, Remover, ScanItem};

pub struct FsRemover {
    skip_list: SkipList,
    trash_dir: PathBuf,
}

fn io_err(path: &Path, source: io::Error) -> RemoveError {
    RemoveError::Io {
        path: path.to_path_buf(),
        source,
    }
}

fn refuse(path: &Path, why: &str) -> RemoveError {
    io_err(path, io::Error::new(io::ErrorKind::PermissionDenied, why.to_string()))
}

impl FsRemover {
    /// `trash_dir` is `<home>/.Trash` in production, a tempdir in tests.
    pub fn new(skip_list: SkipList, trash_dir: PathBuf) -> Self {
        Self { skip_list, trash_dir }
    }

    fn check_target(&self, path: &Path) -> Result<(), RemoveError> {
        if path.parent().is_none() {
            return Err(refuse(path, "refusing to remove filesystem root"));
        }
        if path == self.trash_dir {
            return Err(refuse(path, "refusing to remove the trash directory itself"));
        }
        Ok(())
    }

    /// Pick a non-colliding destination name inside the trash dir.
    fn unique_dest(&self, src: &Path) -> PathBuf {
        let name = src.file_name().map(|n| n.to_os_string()).unwrap_or_default();
        let first = self.trash_dir.join(&name);
        if fs::symlink_metadata(&first).is_err() {
            return first;
        }
        let p = Path::new(&name);
        let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let ext = p.extension().map(|e| e.to_string_lossy().into_owned());
        for n in 2u64.. {
            let candidate = match &ext {
                Some(e) => format!("{stem} {n}.{e}"),
                None => format!("{stem} {n}"),
            };
            let dest = self.trash_dir.join(candidate);
            if fs::symlink_metadata(&dest).is_err() {
                return dest;
            }
        }
        unreachable!()
    }

    fn move_to_trash(&self, src: &Path) -> Result<(), RemoveError> {
        fs::create_dir_all(&self.trash_dir).map_err(|e| io_err(&self.trash_dir, e))?;
        let dest = self.unique_dest(src);
        match fs::rename(src, &dest) {
            Ok(()) => return Ok(()),
            // Copy+delete only for cross-device moves; anything else (e.g.
            // permission denied) must not leave a partial copy behind.
            Err(e) if e.raw_os_error() != Some(libc::EXDEV) => return Err(io_err(src, e)),
            Err(_) => {}
        }
        if let Err(e) = copy_recursive(src, &dest) {
            let _ = delete_path(&dest);
            return Err(io_err(src, e));
        }
        delete_path(src).map_err(|e| io_err(src, e))
    }
}

/// Copies files, directories and symlinks (links are recreated, never followed).
fn copy_recursive(src: &Path, dest: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(src)?;
    let ft = meta.file_type();
    if ft.is_symlink() {
        std::os::unix::fs::symlink(fs::read_link(src)?, dest)
    } else if ft.is_dir() {
        fs::create_dir(dest)?;
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            copy_recursive(&entry.path(), &dest.join(entry.file_name()))?;
        }
        fs::set_permissions(dest, meta.permissions())
    } else {
        fs::copy(src, dest).map(|_| ())
    }
}

/// Deletes without following symlinks.
fn delete_path(path: &Path) -> io::Result<()> {
    if fs::symlink_metadata(path)?.file_type().is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

impl Remover for FsRemover {
    fn remove(
        &self,
        items: &[ScanItem],
        opts: &RemoveOptions,
    ) -> Result<RemoveReport, RemoveError> {
        self.remove_impl(items, opts, false)
    }
}

impl FsRemover {
    /// Like `remove`, but items macOS refuses to touch (permission denied /
    /// operation not permitted, e.g. protected app containers) are reported
    /// in `skipped` instead of aborting the whole batch. Other errors still abort.
    pub fn remove_lenient(
        &self,
        items: &[ScanItem],
        opts: &RemoveOptions,
    ) -> Result<RemoveReport, RemoveError> {
        self.remove_impl(items, opts, true)
    }

    fn remove_impl(
        &self,
        items: &[ScanItem],
        opts: &RemoveOptions,
        lenient: bool,
    ) -> Result<RemoveReport, RemoveError> {
        // Validate everything up front so a refusal leaves the disk untouched.
        for item in items {
            if self.skip_list.contains(&item.path) {
                return Err(RemoveError::SkipListed(item.path.clone()));
            }
            self.check_target(&item.path)?;
        }

        let mut report = RemoveReport {
            removed: Vec::new(),
            skipped: Vec::new(),
            freed_bytes: 0,
        };
        for item in items {
            let path = &item.path;
            let Ok(meta) = fs::symlink_metadata(path) else {
                report.skipped.push(path.clone());
                continue;
            };
            // dir_size follows a root symlink, so count links as zero.
            let size = if meta.file_type().is_symlink() { 0 } else { dir_size(path) };
            let res = if opts.move_to_trash {
                self.move_to_trash(path)
            } else {
                delete_path(path).map_err(|e| io_err(path, e))
            };
            match res {
                Ok(()) => {}
                Err(RemoveError::Io { ref source, .. })
                    if lenient && source.kind() == std::io::ErrorKind::PermissionDenied =>
                {
                    report.skipped.push(path.clone());
                    continue;
                }
                Err(e) => return Err(e),
            }
            report.removed.push(path.clone());
            report.freed_bytes += size;
        }
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ItemKind;
    use std::time::SystemTime;
    use tempfile::TempDir;

    fn item(path: &Path) -> ScanItem {
        ScanItem {
            path: path.to_path_buf(),
            size_bytes: 0,
            kind: ItemKind::Cache,
            modified_at: SystemTime::now(),
            reason: "test".into(),
            safe_to_remove: true,
        }
    }

    fn setup() -> (TempDir, PathBuf, PathBuf) {
        let td = TempDir::new().unwrap();
        let root = td.path().join("home");
        let trash = td.path().join("trash");
        fs::create_dir_all(&root).unwrap();
        (td, root, trash)
    }

    fn trash_opts() -> RemoveOptions {
        RemoveOptions { move_to_trash: true }
    }
    fn perm_opts() -> RemoveOptions {
        RemoveOptions { move_to_trash: false }
    }

    #[test]
    fn skip_listed_refuses_everything() {
        let (_td, root, trash) = setup();
        let a = root.join("a.txt");
        let keep = root.join("keep");
        fs::write(&a, "aaa").unwrap();
        fs::create_dir(&keep).unwrap();
        fs::write(keep.join("k.txt"), "k").unwrap();
        let mut sl = SkipList::default();
        sl.add(&keep).unwrap();
        let r = FsRemover::new(sl, trash.clone());
        let err = r
            .remove(&[item(&a), item(&keep.join("k.txt"))], &perm_opts())
            .unwrap_err();
        assert!(matches!(err, RemoveError::SkipListed(_)));
        assert!(a.exists());
        assert!(keep.join("k.txt").exists());
        assert!(!trash.exists());
    }

    #[test]
    fn moves_file_and_dir_to_trash() {
        let (_td, root, trash) = setup();
        let f = root.join("f.txt");
        let d = root.join("d");
        fs::write(&f, "12345").unwrap();
        fs::create_dir(&d).unwrap();
        fs::write(d.join("x"), "123").unwrap();
        let r = FsRemover::new(SkipList::default(), trash.clone());
        let rep = r.remove(&[item(&f), item(&d)], &trash_opts()).unwrap();
        assert_eq!(rep.removed.len(), 2);
        assert_eq!(rep.freed_bytes, 8);
        assert!(!f.exists() && !d.exists());
        assert!(trash.join("f.txt").exists());
        assert!(trash.join("d/x").exists());
    }

    #[test]
    fn permanent_delete() {
        let (_td, root, trash) = setup();
        let d = root.join("d");
        fs::create_dir(&d).unwrap();
        fs::write(d.join("x"), "1234").unwrap();
        let r = FsRemover::new(SkipList::default(), trash.clone());
        let rep = r.remove(&[item(&d)], &perm_opts()).unwrap();
        assert_eq!(rep.freed_bytes, 4);
        assert!(!d.exists());
        assert!(!trash.exists());
    }

    #[test]
    fn name_collisions_are_uniquified() {
        let (_td, root, trash) = setup();
        fs::create_dir(&trash).unwrap();
        fs::write(trash.join("a.txt"), "old").unwrap();
        let sub = root.join("sub");
        fs::create_dir(&sub).unwrap();
        let a1 = root.join("a.txt");
        let a2 = sub.join("a.txt");
        fs::write(&a1, "1").unwrap();
        fs::write(&a2, "2").unwrap();
        let r = FsRemover::new(SkipList::default(), trash.clone());
        r.remove(&[item(&a1), item(&a2)], &trash_opts()).unwrap();
        assert_eq!(fs::read_to_string(trash.join("a.txt")).unwrap(), "old");
        assert_eq!(fs::read_to_string(trash.join("a 2.txt")).unwrap(), "1");
        assert_eq!(fs::read_to_string(trash.join("a 3.txt")).unwrap(), "2");
    }

    #[test]
    fn missing_item_is_skipped() {
        let (_td, root, trash) = setup();
        let real = root.join("r");
        fs::write(&real, "x").unwrap();
        let ghost = root.join("ghost");
        let r = FsRemover::new(SkipList::default(), trash);
        let rep = r.remove(&[item(&ghost), item(&real)], &trash_opts()).unwrap();
        assert_eq!(rep.skipped, vec![ghost]);
        assert_eq!(rep.removed, vec![real]);
    }

    #[test]
    fn symlink_is_not_followed() {
        let (_td, root, trash) = setup();
        let target = root.join("target");
        fs::create_dir(&target).unwrap();
        fs::write(target.join("t"), "t").unwrap();
        let link = root.join("link");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let r = FsRemover::new(SkipList::default(), trash);
        let rep = r.remove(&[item(&link)], &perm_opts()).unwrap();
        assert_eq!(rep.freed_bytes, 0);
        assert!(fs::symlink_metadata(&link).is_err());
        assert!(target.join("t").exists());
    }

    #[test]
    fn refuses_root_and_trash_dir() {
        let (_td, _root, trash) = setup();
        fs::create_dir(&trash).unwrap();
        let r = FsRemover::new(SkipList::default(), trash.clone());
        assert!(r.remove(&[item(Path::new("/"))], &perm_opts()).is_err());
        assert!(r.remove(&[item(&trash)], &perm_opts()).is_err());
        assert!(trash.exists());
    }

    #[test]
    fn copy_fallback_copies_tree_and_symlinks() {
        let (_td, root, trash) = setup();
        let d = root.join("d");
        fs::create_dir_all(d.join("n")).unwrap();
        fs::write(d.join("n/f"), "hi").unwrap();
        std::os::unix::fs::symlink("n/f", d.join("l")).unwrap();
        fs::create_dir(&trash).unwrap();
        let dest = trash.join("d");
        copy_recursive(&d, &dest).unwrap();
        assert_eq!(fs::read_to_string(dest.join("n/f")).unwrap(), "hi");
        assert_eq!(fs::read_link(dest.join("l")).unwrap(), PathBuf::from("n/f"));
    }

    #[test]
    #[cfg(unix)]
    fn lenient_skips_permission_denied_but_strict_errors() {
        use std::os::unix::fs::PermissionsExt;
        let (_td, root, trash) = setup();
        let locked = root.join("locked");
        fs::create_dir_all(&locked).unwrap();
        let protected = locked.join("p");
        fs::write(&protected, b"x").unwrap();
        let free = root.join("free");
        fs::write(&free, b"y").unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
        let r = FsRemover::new(SkipList::default(), trash);
        let items = [item(&protected), item(&free)];
        if fs::remove_file(root.join("locked/__probe")).is_err() && fs::write(locked.join("__probe"), b"").is_ok() {
            // running as root: permissions not enforced, nothing to test
            fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
            return;
        }
        assert!(r.remove(&items[..1], &trash_opts()).is_err());
        let rep = r.remove_lenient(&items, &trash_opts()).unwrap();
        assert_eq!(rep.skipped, vec![protected.clone()]);
        assert_eq!(rep.removed, vec![free.clone()]);
        assert!(protected.exists());
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    }
}
