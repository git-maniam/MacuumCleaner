//! Orphaned hidden files/folders not belonging to any currently-installed
//! app. Never auto-removed: flagged for manual review only.
//! See docs/SPEC.md §5.7.

use std::fs;
use std::time::{Instant, SystemTime};

use crate::{
    uninstaller, fsutil, ItemKind, ScanCategory, ScanContext, ScanError, ScanItem, ScanReport,
    Scanner,
};

/// Exact (lowercased) names that are never flagged.
const ALLOWLIST: &[&str] = &[
    ".ssh", ".gnupg", ".config", ".local", ".cache", ".trash", ".ds_store",
    ".cfusertextencoding", ".npm", ".npmrc", ".yarnrc", ".zshrc", ".zshenv",
    ".zprofile", ".zlogin", ".zlogout", ".zsh_history", ".zsh_sessions",
    ".bashrc", ".bash_profile", ".bash_history", ".bash_sessions", ".profile",
    ".inputrc", ".gitconfig", ".gitignore", ".gitignore_global", ".gitattributes",
    ".git-credentials", ".netrc", ".aws", ".azure", ".kube", ".docker", ".vimrc",
    ".vim", ".viminfo", ".lesshst", ".python_history", ".ssh_config", ".hushlogin",
    ".cargo", ".rustup", ".pki", ".password-store", ".gradle", ".m2",
    ".localized", ".spotlight-v100", ".fseventsd", ".documentrevisions-v100",
    ".temporaryitems", ".volumeicon.icns",
];

/// Name prefixes (lowercased) that are never flagged: shell, VCS, credentials.
const ALLOW_PREFIXES: &[&str] = &[
    ".zsh", ".bash", ".git", ".ssh", ".gnupg", ".gpg", ".hg", ".svn", ".netrc", ".aws",
    ".profile", ".cred", ".trash",
];

fn is_allowlisted(lower: &str) -> bool {
    ALLOWLIST.contains(&lower) || ALLOW_PREFIXES.iter().any(|p| lower.starts_with(p))
}

fn normalize(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Normalized tokens an installed app answers to: full name plus each
/// bundle-id component (generic vendor prefixes excluded).
fn app_tokens(app: &uninstaller::InstalledApp) -> Vec<String> {
    const GENERIC: &[&str] = &["com", "org", "net", "io", "app", "apple", "www"];
    let mut t = vec![normalize(&app.name)];
    t.extend(
        app.bundle_id
            .split('.')
            .filter(|c| !GENERIC.contains(&c.to_lowercase().as_str()))
            .map(normalize),
    );
    t.retain(|x| x.len() >= 3);
    t
}

fn fuzzy_match(name: &str, token: &str) -> bool {
    name == token || (name.len() >= 3 && (token.contains(name) || name.contains(token)))
}

pub struct HiddenOrphansScanner;

impl Scanner for HiddenOrphansScanner {
    fn id(&self) -> &'static str {
        "hidden_files"
    }

    fn scan(&self, ctx: &ScanContext) -> Result<ScanReport, ScanError> {
        let start = Instant::now();
        let tokens: Vec<String> = uninstaller::list_apps(ctx)?
            .iter()
            .flat_map(app_tokens)
            .collect();
        let mut category = ScanCategory::empty("hidden_files", "Hidden orphans");
        let mut scanned = 0usize;

        let rd = match fs::read_dir(&ctx.root) {
            Ok(rd) => rd,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(ScanReport { category, scanned_paths: 0, duration: start.elapsed() })
            }
            Err(source) => return Err(ScanError::Io { path: ctx.root.clone(), source }),
        };
        let mut entries: Vec<_> = rd.filter_map(Result::ok).collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let fname = entry.file_name().to_string_lossy().into_owned();
            if !fname.starts_with('.') || fname == "." || fname == ".." {
                continue;
            }
            scanned += 1;
            let path = entry.path();
            let lower = fname.to_lowercase();
            if is_allowlisted(&lower) || ctx.is_skipped(&path) {
                continue;
            }
            let key = normalize(&lower);
            if key.is_empty() || tokens.iter().any(|t| fuzzy_match(&key, t)) {
                continue;
            }
            let size = fsutil::dir_size(&path);
            let modified_at = entry
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            category.total_size_bytes += size;
            category.items.push(ScanItem {
                path,
                size_bytes: size,
                kind: ItemKind::HiddenOrphan,
                modified_at,
                reason: format!(
                    "Hidden item '{fname}' does not match any installed app; review manually before removing"
                ),
                safe_to_remove: false,
            });
        }
        Ok(ScanReport { category, scanned_paths: scanned, duration: start.elapsed() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn fake_app(root: &std::path::Path, name: &str, bundle_id: &str) {
        let c = root.join("Applications").join(format!("{name}.app/Contents"));
        fs::create_dir_all(&c).unwrap();
        fs::write(
            c.join("Info.plist"),
            format!(
                r#"<?xml version="1.0"?><plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>{bundle_id}</string>
<key>CFBundleName</key><string>{name}</string></dict></plist>"#
            ),
        )
        .unwrap();
    }

    #[test]
    fn flags_only_orphans() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        fake_app(r, "Visual Studio Code", "com.microsoft.VSCode");
        for n in [".ssh", ".zshrc", ".gitconfig", ".DS_Store", ".vscode", ".oldtool"] {
            fs::create_dir_all(r.join(n)).unwrap();
        }
        fs::write(r.join(".oldtool/data"), vec![0u8; 100]).unwrap();
        fs::write(r.join("visible"), "x").unwrap();
        let rep = HiddenOrphansScanner.scan(&ScanContext::new(r)).unwrap();
        let items = &rep.category.items;
        assert_eq!(items.len(), 1, "{items:?}");
        assert!(items[0].path.ends_with(".oldtool"));
        assert_eq!(items[0].kind, ItemKind::HiddenOrphan);
        assert!(!items[0].safe_to_remove);
        assert_eq!(items[0].size_bytes, 100);
    }

    #[test]
    fn missing_root_is_empty() {
        let rep = HiddenOrphansScanner
            .scan(&ScanContext::new("/nonexistent/maccum"))
            .unwrap();
        assert!(rep.category.items.is_empty());
    }
}
