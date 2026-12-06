use clap::{Parser, Subcommand};
use maccumcleaner_core::ScanContext;

#[derive(Parser)]
#[command(name = "maccumcleaner-cli", about = "Dev CLI for maccumcleaner-core")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print the disk-space dashboard (overview module).
    Overview,
    /// Run the duplicate-file scanner against a root (dry-run only).
    Duplicates {
        #[arg(default_value = ".")]
        root: String,
    },
    /// List installed applications (uninstaller module).
    ListApps,
}

fn main() {
    let cli = Cli::parse();

    match cli.command {
        Command::Overview => {
            let ctx = ScanContext::new(std::env::var("HOME").unwrap_or_else(|_| ".".into()));
            match maccumcleaner_core::overview::get_overview(&ctx) {
                Ok(overview) => println!("{overview:#?}"),
                Err(e) => eprintln!("overview not ready yet: {e}"),
            }
        }
        Command::Duplicates { root } => {
            let ctx = ScanContext::new(root);
            let scanner = maccumcleaner_core::duplicates::DuplicatesScanner;
            match maccumcleaner_core::Scanner::scan(&scanner, &ctx) {
                Ok(report) => println!("{report:#?}"),
                Err(e) => eprintln!("duplicates scanner not ready yet: {e}"),
            }
        }
        Command::ListApps => match maccumcleaner_core::uninstaller::list_installed_apps() {
            Ok(apps) => println!("{apps:#?}"),
            Err(e) => eprintln!("uninstaller not ready yet: {e}"),
        },
    }
}
