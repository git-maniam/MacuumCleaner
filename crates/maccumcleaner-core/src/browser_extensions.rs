//! Installed browser extensions, per-browser adapters.
//! See docs/SPEC.md §5.9.

#[derive(Debug, Clone)]
pub struct BrowserExtension {
    pub browser: String,
    pub name: String,
    pub id: String,
    pub enabled: bool,
}

/// Implemented once per supported browser (Chrome, Edge, Brave, Safari, ...).
pub trait ExtensionSource {
    fn browser_name(&self) -> &'static str;
    fn list_extensions(&self) -> Result<Vec<BrowserExtension>, crate::ScanError>;
}

// TODO: implement ExtensionSource for a ChromiumSource (reads
// `~/Library/Application Support/<Browser>/Default/Extensions`) and a
// SafariSource (reads Safari's extension plist / uses `sfltool` as needed).
