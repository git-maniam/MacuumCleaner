use std::io::{BufRead, Write};
use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};
use macuumcleaner_core::{
    browser_extensions::{BrowserExtensionsScanner, ChromiumSource, ExtensionSource},
    cleanup::{CachesScanner, LogsScanner, TrashScanner, UnusedLanguagesScanner, UpdaterLeftoversScanner},
    disk_map::{build_disk_map, DiskMapNode},
    file_manager::BiggestFilesScanner,
    hidden_files::HiddenOrphansScanner,
    speedup::list_login_items,
    remover::FsRemover,
    skip_list::SkipList,
    uninstaller, RemoveOptions, Remover, ScanContext, ScanItem, ScanReport, Scanner,
};

/// Dev CLI. Scan-only unless `--remove` is passed to cleanup/duplicates.
#[derive(Parser)]
#[command(name = "macuumcleaner-cli", about = "Dev CLI for macuumcleaner-core (scan-only unless --remove)")]
struct Cli {
    /// Root to scan instead of $HOME (e.g. a fake tree).
    #[arg(long, global = true)]
    root: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Clone, Copy, ValueEnum)]
enum CleanupKind {
    Caches,
    Logs,
    Trash,
    Updater,
    Languages,
}

#[derive(clap::Args)]
struct RemoveFlags {
    /// Remove the listed items after confirmation.
    #[arg(long)]
    remove: bool,
    /// Skip the interactive confirmation.
    #[arg(long)]
    yes: bool,
    /// Also remove items not marked safe_to_remove.
    #[arg(long)]
    include_unsafe: bool,
    /// Delete permanently instead of moving to Trash.
    #[arg(long)]
    permanent: bool,
}

#[derive(Subcommand)]
enum Command {
    /// Print the disk-space dashboard (overview module).
    Overview,
    /// Run the cleanup scanners (dry-run).
    Cleanup {
        #[arg(long, value_enum)]
        only: Option<CleanupKind>,
        #[command(flatten)]
        rm: RemoveFlags,
    },
    /// Run the duplicate-file scanner (dry-run only). Positional root overrides --root.
    Duplicates {
        root: Option<PathBuf>,
        #[command(flatten)]
        rm: RemoveFlags,
    },
    /// List the biggest files.
    Biggest {
        root: Option<PathBuf>,
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Print a size tree.
    DiskMap {
        root: Option<PathBuf>,
        #[arg(long, default_value_t = 2)]
        depth: usize,
    },
    /// List launch agents / login items.
    LoginItems,
    /// List browser extensions.
    Extensions,
    /// Find leftovers for an app (bundle id or name).
    Leftovers { app: String },
    /// Scan for orphaned hidden files.
    Hidden,
    /// List installed applications (uninstaller module).
    ListApps,
}

fn human(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1000.0 && i < UNITS.len() - 1 {
        v /= 1000.0;
        i += 1;
    }
    if i == 0 {
        format!("{bytes} B")
    } else {
        format!("{v:.1} {}", UNITS[i])
    }
}

fn print_report(report: &ScanReport, show_items: bool) {
    let c = &report.category;
    println!("{} [{}]: {} items, {}", c.title, c.id, c.items.len(), human(c.total_size_bytes));
    if show_items {
        for it in &c.items {
            println!("  {:>10}  {}  ({})", human(it.size_bytes), it.path.display(), it.reason);
        }
    }
}

fn run_scanner(s: &dyn Scanner, ctx: &ScanContext, show_items: bool) {
    match s.scan(ctx) {
        Ok(r) => print_report(&r, show_items),
        Err(e) => eprintln!("{}: {e}", s.id()),
    }
}

/// Plan, confirm and perform removal. Returns false on abort/failure.
fn remove_flow(ctx: &ScanContext, items: Vec<ScanItem>, rm: &RemoveFlags) -> bool {
    let trash = ctx.root.join(".Trash");
    let items: Vec<ScanItem> = items
        .into_iter()
        .filter(|i| (rm.include_unsafe || i.safe_to_remove) && !ctx.is_skipped(&i.path))
        // Items already in the Trash can only be emptied (--permanent).
        .filter(|i| rm.permanent || !i.path.starts_with(&trash))
        .collect();
    if items.is_empty() {
        println!("Nothing to remove.");
        return true;
    }
    let total: u64 = items.iter().map(|i| i.size_bytes).sum();
    let mode = if rm.permanent { "PERMANENTLY DELETE" } else { "move to Trash" };
    println!("Planned ({mode}): {} items, {}", items.len(), human(total));
    for it in &items {
        println!("  {:>10}  {}", human(it.size_bytes), it.path.display());
    }
    if !rm.yes {
        print!("Type 'yes' to proceed: ");
        let _ = std::io::stdout().flush();
        let mut line = String::new();
        if std::io::stdin().lock().read_line(&mut line).is_err() || line.trim() != "yes" {
            println!("Aborted.");
            return false;
        }
    }
    let remover = FsRemover::new(ctx.skip_list.clone(), ctx.root.join(".Trash"));
    let opts = RemoveOptions { move_to_trash: !rm.permanent };
    match remover.remove(&items, &opts) {
        Ok(r) => {
            println!("Removed {} items ({} skipped), freed {}", r.removed.len(), r.skipped.len(), human(r.freed_bytes));
            true
        }
        Err(e) => {
            eprintln!("remove failed: {e}");
            false
        }
    }
}

fn print_node(n: &DiskMapNode, depth: usize) {
    println!("{}{:>10}  {}", "  ".repeat(depth), human(n.size_bytes), n.path.display());
    for c in &n.children {
        print_node(c, depth + 1);
    }
}

fn main() {
    let cli = Cli::parse();
    let home = || PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".into()));
    let base = cli.root.clone().unwrap_or_else(home);
    let ctx_for = |r: Option<PathBuf>| ScanContext::new(r.unwrap_or_else(|| base.clone()));
    let load_ctx = |r: Option<PathBuf>| {
        let mut c = ctx_for(r);
        if let Ok(list) = SkipList::load(&SkipList::default_path(&c.root)) {
            c.skip_list = list;
        }
        c
    };
    let ctx = load_ctx(None);

    match cli.command {
        Command::Overview => match macuumcleaner_core::overview::get_overview(&ctx) {
            Ok(o) => {
                println!("Total: {}  Used: {}  Free: {}", human(o.total_bytes), human(o.used_bytes), human(o.free_bytes));
                println!("Reclaimable (estimate): {}", human(o.reclaimable_estimate_bytes));
                for (name, size) in &o.category_breakdown {
                    println!("  {:>10}  {name}", human(*size));
                }
            }
            Err(e) => eprintln!("overview: {e}"),
        },
        Command::Cleanup { only, rm } => {
            let mut planned = Vec::new();
            let all: Vec<(CleanupKind, Box<dyn Scanner>)> = vec![
                (CleanupKind::Caches, Box::new(CachesScanner)),
                (CleanupKind::Logs, Box::new(LogsScanner)),
                (CleanupKind::Trash, Box::new(TrashScanner)),
                (CleanupKind::Updater, Box::new(UpdaterLeftoversScanner)),
                (CleanupKind::Languages, Box::new(UnusedLanguagesScanner)),
            ];
            for (k, s) in &all {
                if only.is_none_or(|o| std::mem::discriminant(&o) == std::mem::discriminant(k)) {
                    run_scanner(s.as_ref(), &ctx, only.is_some() || rm.remove);
                    if rm.remove {
                        if let Ok(r) = s.scan(&ctx) {
                            planned.extend(r.category.items);
                        }
                    }
                }
            }
            if rm.remove && !remove_flow(&ctx, planned, &rm) {
                std::process::exit(1);
            }
        }
        Command::Duplicates { root, rm } => {
            let ctx = load_ctx(root);
            let s = macuumcleaner_core::duplicates::DuplicatesScanner;
            run_scanner(&s, &ctx, true);
            if rm.remove {
                let items = s.scan(&ctx).map(|r| r.category.items).unwrap_or_default();
                if !remove_flow(&ctx, items, &rm) {
                    std::process::exit(1);
                }
            }
        }
        Command::Biggest { root, limit } => {
            let ctx = load_ctx(root);
            let s = BiggestFilesScanner { limit, min_size_bytes: None };
            match s.scan(&ctx) {
                Ok(r) => print_report(&r, true),
                Err(e) => eprintln!("biggest: {e}"),
            }
        }
        Command::DiskMap { root, depth } => match build_disk_map(&load_ctx(root), Some(depth)) {
            Ok(n) => print_node(&n, 0),
            Err(e) => eprintln!("disk-map: {e}"),
        },
        Command::LoginItems => match list_login_items(&ctx) {
            Ok(items) => {
                for i in items {
                    let prog = i.program.map(|p| p.display().to_string()).unwrap_or_default();
                    println!("{}  run_at_load={}  {prog}", i.label, i.run_at_load);
                }
            }
            Err(e) => eprintln!("login-items: {e}"),
        },
        Command::Extensions => {
            for src in ChromiumSource::all() {
                match src.list_extensions(&ctx) {
                    Ok(exts) => {
                        for e in exts {
                            println!("{}  {} {} ({}) enabled={}", e.browser, e.name, e.version, e.id, e.enabled);
                        }
                    }
                    Err(e) => eprintln!("{}: {e}", src.browser_name()),
                }
            }
            run_scanner(&BrowserExtensionsScanner, &ctx, false);
        }
        Command::Leftovers { app } => match uninstaller::list_apps(&ctx) {
            Ok(apps) => {
                let needle = app.to_lowercase();
                match apps.iter().find(|a| a.bundle_id.eq_ignore_ascii_case(&app) || a.name.to_lowercase() == needle) {
                    Some(a) => match uninstaller::find_leftovers(&ctx, a) {
                        Ok(r) => print_report(&r, true),
                        Err(e) => eprintln!("leftovers: {e}"),
                    },
                    None => eprintln!("no installed app matches '{app}'"),
                }
            }
            Err(e) => eprintln!("leftovers: {e}"),
        },
        Command::Hidden => run_scanner(&HiddenOrphansScanner, &ctx, true),
        Command::ListApps => match uninstaller::list_apps(&ctx) {
            Ok(apps) => {
                for a in apps {
                    println!("{:>10}  {} ({}) {}", human(a.size_bytes), a.name, a.bundle_id, a.version);
                }
            }
            Err(e) => eprintln!("list-apps: {e}"),
        },
    }
}
