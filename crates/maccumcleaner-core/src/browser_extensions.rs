//! Installed browser extensions, per-browser adapters.
//! See docs/SPEC.md §5.9.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

use crate::fsutil::dir_size;
use crate::model::{ItemKind, ScanCategory, ScanItem, ScanReport};
use crate::scan_context::ScanContext;
use crate::{ScanError, Scanner};

#[derive(Debug, Clone)]
pub struct BrowserExtension {
    pub browser: String,
    pub name: String,
    pub id: String,
    pub version: String,
    pub enabled: bool,
    /// Directory holding all installed versions: `<profile>/Extensions/<id>`.
    pub path: PathBuf,
}

/// Implemented once per supported browser (Chrome, Edge, Brave, Safari, ...).
pub trait ExtensionSource {
    fn browser_name(&self) -> &str;
    /// Lists installed extensions under `ctx.root`, omitting skip-listed paths.
    fn list_extensions(&self, ctx: &ScanContext) -> Result<Vec<BrowserExtension>, ScanError>;
}

/// Adapter for Chromium-based browsers.
#[derive(Debug, Clone)]
pub struct ChromiumSource {
    browser: String,
    /// Path relative to `<root>/Library/Application Support`.
    app_support_subdir: String,
}

impl ChromiumSource {
    pub fn new(browser: impl Into<String>, app_support_subdir: impl Into<String>) -> Self {
        Self {
            browser: browser.into(),
            app_support_subdir: app_support_subdir.into(),
        }
    }

    pub fn chrome() -> Self {
        Self::new("Chrome", "Google/Chrome")
    }
    pub fn brave() -> Self {
        Self::new("Brave", "BraveSoftware/Brave-Browser")
    }
    pub fn edge() -> Self {
        Self::new("Edge", "Microsoft Edge")
    }
    pub fn chromium() -> Self {
        Self::new("Chromium", "Chromium")
    }
    pub fn vivaldi() -> Self {
        Self::new("Vivaldi", "Vivaldi")
    }
    pub fn arc() -> Self {
        Self::new("Arc", "Arc/User Data")
    }

    pub fn all() -> Vec<ChromiumSource> {
        vec![
            Self::chrome(),
            Self::brave(),
            Self::edge(),
            Self::chromium(),
            Self::vivaldi(),
            Self::arc(),
        ]
    }
}

impl ExtensionSource for ChromiumSource {
    fn browser_name(&self) -> &str {
        &self.browser
    }

    fn list_extensions(&self, ctx: &ScanContext) -> Result<Vec<BrowserExtension>, ScanError> {
        let base = ctx
            .root
            .join("Library/Application Support")
            .join(&self.app_support_subdir);
        let Ok(entries) = fs::read_dir(&base) else {
            return Ok(Vec::new()); // browser not installed / unreadable
        };
        let mut profiles: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .filter(|e| e.path().is_dir())
            .filter(|e| {
                let n = e.file_name().to_string_lossy().into_owned();
                n == "Default" || n.starts_with("Profile ")
            })
            .map(|e| e.path())
            .collect();
        profiles.sort();

        let mut out = Vec::new();
        for profile in profiles {
            let ext_dir = profile.join("Extensions");
            let Ok(ids) = fs::read_dir(&ext_dir) else {
                continue;
            };
            let mut ids: Vec<PathBuf> = ids
                .filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect();
            ids.sort();
            for id_dir in ids {
                if ctx.is_skipped(&id_dir) {
                    continue;
                }
                let id = id_dir
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if let Some(ext) = read_extension(&self.browser, &id, &id_dir) {
                    out.push(ext);
                }
            }
        }
        Ok(out)
    }
}

/// Adapter for Safari app extensions, read from
/// `<root>/Library/Containers/com.apple.Safari/Data/Library/Safari/AppExtensions/*.plist`.
///
/// That container is TCC-protected: reading it requires Full Disk Access. When
/// the directory is absent or unreadable this yields an empty list rather than
/// an error.
#[derive(Debug, Default, Clone, Copy)]
pub struct SafariSource;

impl SafariSource {
    pub fn all() -> Vec<SafariSource> {
        vec![SafariSource]
    }
}

impl ExtensionSource for SafariSource {
    fn browser_name(&self) -> &str {
        "Safari"
    }

    fn list_extensions(&self, ctx: &ScanContext) -> Result<Vec<BrowserExtension>, ScanError> {
        let dir = ctx
            .root
            .join("Library/Containers/com.apple.Safari/Data/Library/Safari/AppExtensions");
        let Ok(rd) = fs::read_dir(&dir) else {
            return Ok(Vec::new());
        };
        let mut files: Vec<PathBuf> = rd
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "plist") && p.is_file())
            .collect();
        files.sort();
        let mut out = Vec::new();
        for path in files {
            if ctx.is_skipped(&path) {
                continue;
            }
            let Some(dict) = plist::Value::from_file(&path).ok().and_then(|v| v.into_dictionary())
            else {
                continue;
            };
            let get = |k: &str| {
                dict.get(k)
                    .and_then(|v| v.as_string())
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
            };
            let stem = path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let id = get("CFBundleIdentifier").unwrap_or_else(|| stem.clone());
            out.push(BrowserExtension {
                browser: "Safari".to_string(),
                name: get("CFBundleDisplayName").or_else(|| get("CFBundleName")).unwrap_or(stem),
                id,
                version: get("CFBundleShortVersionString")
                    .or_else(|| get("CFBundleVersion"))
                    .unwrap_or_default(),
                enabled: dict.get("Enabled").and_then(|v| v.as_boolean()).unwrap_or(true),
                path,
            });
        }
        Ok(out)
    }
}

/// Reads the highest-versioned subdirectory that has a readable manifest.
fn read_extension(browser: &str, id: &str, id_dir: &Path) -> Option<BrowserExtension> {
    let mut versions: Vec<PathBuf> = fs::read_dir(id_dir)
        .ok()?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.join("manifest.json").is_file())
        .collect();
    versions.sort();
    let vdir = versions.pop()?;
    let text = fs::read_to_string(vdir.join("manifest.json")).ok()?;
    let manifest = parse_json(text.trim_start_matches('\u{feff}'))?;
    let raw_name = manifest.get("name").and_then(Json::as_str).unwrap_or("");
    let version = manifest
        .get("version")
        .and_then(Json::as_str)
        .unwrap_or("")
        .to_string();
    let name = resolve_name(raw_name, &vdir).unwrap_or_else(|| id.to_string());
    Some(BrowserExtension {
        browser: browser.to_string(),
        name,
        id: id.to_string(),
        version,
        enabled: true,
        path: id_dir.to_path_buf(),
    })
}

/// Resolves `__MSG_key__` via `_locales/en/messages.json`; None if unresolved/empty.
fn resolve_name(raw: &str, vdir: &Path) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let Some(key) = raw
        .strip_prefix("__MSG_")
        .and_then(|r| r.strip_suffix("__"))
    else {
        return Some(raw.to_string());
    };
    let text = fs::read_to_string(vdir.join("_locales/en/messages.json")).ok()?;
    let msgs = parse_json(text.trim_start_matches('\u{feff}'))?;
    // Message keys are case-insensitive in Chrome.
    let Json::Obj(entries) = &msgs else {
        return None;
    };
    let (_, entry) = entries.iter().find(|(k, _)| k.eq_ignore_ascii_case(key))?;
    let m = entry.get("message")?.as_str()?.trim();
    (!m.is_empty()).then(|| m.to_string())
}

// ---- minimal tolerant JSON reader (no deps) ----

#[derive(Debug)]
enum Json {
    Str(String),
    Obj(Vec<(String, Json)>),
    Other,
}

impl Json {
    fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(v) => v.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }
}

/// Parses objects and strings; arrays/numbers/literals are skipped as `Other`.
/// Tolerates trailing commas and unterminated input (returns what was read).
fn parse_json(s: &str) -> Option<Json> {
    let c: Vec<char> = s.chars().collect();
    let mut i = 0;
    skip_ws(&c, &mut i);
    (c.get(i) == Some(&'{')).then(|| parse_value(&c, &mut i, 0))
}

fn skip_ws(c: &[char], i: &mut usize) {
    while *i < c.len() && c[*i].is_whitespace() {
        *i += 1;
    }
}

fn parse_value(c: &[char], i: &mut usize, depth: usize) -> Json {
    skip_ws(c, i);
    match c.get(*i) {
        Some('"') => Json::Str(parse_string(c, i)),
        Some('{') if depth < 32 => {
            *i += 1;
            let mut v = Vec::new();
            loop {
                skip_ws(c, i);
                match c.get(*i) {
                    None => break,
                    Some('}') => {
                        *i += 1;
                        break;
                    }
                    Some(',') => *i += 1,
                    Some('"') => {
                        let k = parse_string(c, i);
                        skip_ws(c, i);
                        if c.get(*i) == Some(&':') {
                            *i += 1;
                        }
                        v.push((k, parse_value(c, i, depth + 1)));
                    }
                    Some(_) => *i += 1,
                }
            }
            Json::Obj(v)
        }
        Some('[') => {
            skip_nested(c, i);
            Json::Other
        }
        _ => {
            while *i < c.len() && !matches!(c[*i], ',' | '}' | ']') {
                *i += 1;
            }
            Json::Other
        }
    }
}

/// Skips a balanced `[...]` (or `{...}`) honoring strings.
fn skip_nested(c: &[char], i: &mut usize) {
    let mut depth = 0usize;
    while *i < c.len() {
        match c[*i] {
            '"' => {
                parse_string(c, i);
                continue;
            }
            '[' | '{' => depth += 1,
            ']' | '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    *i += 1;
                    return;
                }
            }
            _ => {}
        }
        *i += 1;
    }
}

/// `c[*i]` must be the opening quote; leaves `*i` after the closing quote.
fn parse_string(c: &[char], i: &mut usize) -> String {
    *i += 1;
    let mut out = String::new();
    while *i < c.len() {
        match c[*i] {
            '"' => {
                *i += 1;
                return out;
            }
            '\\' => {
                *i += 1;
                match c.get(*i) {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('u') => {
                        let hex: String = c.iter().skip(*i + 1).take(4).collect();
                        if let Some(ch) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32)
                        {
                            out.push(ch);
                        }
                        *i += 4;
                    }
                    Some(&ch) => out.push(ch),
                    None => break,
                }
                *i += 1;
            }
            ch => {
                out.push(ch);
                *i += 1;
            }
        }
    }
    out
}

// ---- Scanner ----

/// Lists extensions from every supported Chromium browser as review items.
#[derive(Debug, Default, Clone, Copy)]
pub struct BrowserExtensionsScanner;

impl Scanner for BrowserExtensionsScanner {
    fn id(&self) -> &'static str {
        "browser_extensions"
    }

    fn scan(&self, ctx: &ScanContext) -> Result<ScanReport, ScanError> {
        let start = Instant::now();
        let mut category = ScanCategory::empty("browser_extensions", "Browser Extensions");
        let mut scanned = 0;
        let mut sources: Vec<Box<dyn ExtensionSource>> = Vec::new();
        for s in ChromiumSource::all() {
            sources.push(Box::new(s));
        }
        for s in SafariSource::all() {
            sources.push(Box::new(s));
        }
        for source in sources {
            for ext in source.list_extensions(ctx)? {
                scanned += 1;
                let size = dir_size(&ext.path);
                let modified_at = fs::metadata(&ext.path)
                    .and_then(|m| m.modified())
                    .unwrap_or(SystemTime::UNIX_EPOCH);
                category.total_size_bytes += size;
                category.items.push(ScanItem {
                    path: ext.path.clone(),
                    size_bytes: size,
                    kind: ItemKind::BrowserExtension,
                    modified_at,
                    reason: format!(
                        "{} extension \"{}\" {} ({})",
                        ext.browser, ext.name, ext.version, ext.id
                    ),
                    safe_to_remove: false,
                });
            }
        }
        Ok(ScanReport {
            category,
            scanned_paths: scanned,
            duration: start.elapsed(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(p: &Path, s: &str) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, s).unwrap();
    }

    fn ext(root: &Path, sub: &str, profile: &str, id: &str, ver: &str, manifest: &str) -> PathBuf {
        let d = root
            .join("Library/Application Support")
            .join(sub)
            .join(profile)
            .join("Extensions")
            .join(id)
            .join(ver);
        write(&d.join("manifest.json"), manifest);
        d
    }

    #[test]
    fn lists_default_and_numbered_profiles() {
        let t = tempfile::tempdir().unwrap();
        ext(t.path(), "Google/Chrome", "Default", "aaa", "1.0_0",
            r#"{"author":{"name":"Someone"},"name":"Plain","version":"1.0"}"#);
        ext(t.path(), "Google/Chrome", "Profile 2", "bbb", "2.0_0",
            r#"{"name":"Other","version":"2.0","permissions":["a","]"]}"#);
        ext(t.path(), "Google/Chrome", "System Profile", "ccc", "1_0", r#"{"name":"X"}"#);
        let ctx = ScanContext::new(t.path());
        let list = ChromiumSource::chrome().list_extensions(&ctx).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "Plain");
        assert_eq!(list[0].version, "1.0");
        assert_eq!(list[1].name, "Other");
        assert_eq!(list[1].version, "2.0");
    }

    #[test]
    fn resolves_msg_names_and_falls_back_to_id() {
        let t = tempfile::tempdir().unwrap();
        let d = ext(t.path(), "Microsoft Edge", "Default", "idmsg", "1_0",
            r#"{"name":"__MSG_appName__","version":"1"}"#);
        write(&d.join("_locales/en/messages.json"),
            r#"{"appName":{"message":"Nice Ext","description":"x"}}"#);
        ext(t.path(), "Microsoft Edge", "Default", "idmissing", "1_0",
            r#"{"name":"__MSG_nothere__","version":"1"}"#);
        let ctx = ScanContext::new(t.path());
        let list = ChromiumSource::edge().list_extensions(&ctx).unwrap();
        let by_id = |id: &str| list.iter().find(|e| e.id == id).unwrap();
        assert_eq!(by_id("idmsg").name, "Nice Ext");
        assert_eq!(by_id("idmissing").name, "idmissing");
    }

    #[test]
    fn safari_lists_plists_and_degrades() {
        let t = tempfile::tempdir().unwrap();
        let ctx = ScanContext::new(t.path());
        assert!(SafariSource.list_extensions(&ctx).unwrap().is_empty());
        let d = t.path().join("Library/Containers/com.apple.Safari/Data/Library/Safari/AppExtensions");
        let pl = |body: &str| format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><plist version=\"1.0\"><dict>{body}</dict></plist>");
        write(&d.join("a.plist"), &pl("<key>CFBundleDisplayName</key><string>Alpha</string><key>CFBundleIdentifier</key><string>com.x.alpha</string><key>CFBundleShortVersionString</key><string>3.1</string><key>Enabled</key><false/>"));
        write(&d.join("b.plist"), &pl(""));
        write(&d.join("bad.plist"), "garbage");
        write(&d.join("note.txt"), "x");
        let list = SafariSource.list_extensions(&ctx).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "Alpha");
        assert_eq!(list[0].id, "com.x.alpha");
        assert_eq!(list[0].version, "3.1");
        assert!(!list[0].enabled);
        assert_eq!(list[1].name, "b");
        assert!(list[1].enabled);
        let rep = BrowserExtensionsScanner.scan(&ctx).unwrap();
        assert_eq!(rep.category.items.len(), 2);
    }

    #[test]
    fn missing_browser_is_empty() {
        let t = tempfile::tempdir().unwrap();
        let ctx = ScanContext::new(t.path());
        assert!(ChromiumSource::arc().list_extensions(&ctx).unwrap().is_empty());
    }

    #[test]
    fn scanner_emits_items_and_honors_skip_list() {
        let t = tempfile::tempdir().unwrap();
        let d = ext(t.path(), "BraveSoftware/Brave-Browser", "Default", "keep", "1_0",
            r#"{"name":"Keep","version":"1"}"#);
        write(&d.join("big.js"), "0123456789");
        let skipped = ext(t.path(), "BraveSoftware/Brave-Browser", "Default", "skipme", "1_0",
            r#"{"name":"Skip","version":"1"}"#);
        let mut ctx = ScanContext::new(t.path());
        let skip_path = skipped.parent().unwrap().to_path_buf();
        ctx.skip_list.add(skip_path).unwrap();
        let rep = BrowserExtensionsScanner.scan(&ctx).unwrap();
        assert_eq!(BrowserExtensionsScanner.id(), "browser_extensions");
        assert_eq!(rep.category.items.len(), 1);
        let it = &rep.category.items[0];
        assert_eq!(it.kind, ItemKind::BrowserExtension);
        assert!(!it.safe_to_remove);
        assert!(it.size_bytes >= 10);
        assert_eq!(rep.category.total_size_bytes, it.size_bytes);
    }
}
