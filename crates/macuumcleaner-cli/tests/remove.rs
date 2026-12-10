use std::fs;
use std::path::Path;
use std::process::Command;

fn write(p: &Path, bytes: &[u8]) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, bytes).unwrap();
}

fn cli(root: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_macuumcleaner-cli"))
        .arg("--root")
        .arg(root)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap()
}

#[test]
fn cleanup_remove_moves_to_trash_and_honors_skip_list() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    write(&root.join("Library/Caches/com.a/c.bin"), &[1u8; 4096]);
    write(&root.join("Library/Caches/com.keep/c.bin"), &[2u8; 4096]);
    write(&root.join("Library/Logs/a.log"), &[3u8; 2048]);
    let keep = root.join("Library/Caches/com.keep");
    write(
        &root.join("Library/Application Support/MacuumCleaner/skip_list.txt"),
        keep.to_string_lossy().as_bytes(),
    );

    let out = cli(root, &["cleanup", "--remove", "--yes"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{stdout}");
    assert!(stdout.contains("freed"), "{stdout}");
    assert!(keep.join("c.bin").exists(), "skip-listed path was touched");
    assert!(!root.join("Library/Caches/com.a").exists());
    assert!(!root.join("Library/Logs/a.log").exists());
    assert!(root.join(".Trash/com.a/c.bin").exists());
    assert!(root.join(".Trash/a.log").exists());
}

#[test]
fn duplicates_remove_keeps_original_and_skip_listed() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let data = vec![7u8; 10_000];
    write(&root.join("Documents/a.bin"), &data);
    write(&root.join("Documents/b.bin"), &data);
    write(&root.join("Documents/c.bin"), &data);
    write(
        &root.join("Library/Application Support/MacuumCleaner/skip_list.txt"),
        root.join("Documents/c.bin").to_string_lossy().as_bytes(),
    );

    let out = cli(root, &["duplicates", "--remove", "--yes"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let remaining = ["a.bin", "b.bin", "c.bin"]
        .iter()
        .filter(|n| root.join("Documents").join(n).exists())
        .count();
    assert!(remaining >= 2, "keeper and skip-listed file must remain");
    assert!(root.join("Documents/c.bin").exists());
    assert!(root.join(".Trash").exists());
}

#[test]
fn without_yes_and_no_stdin_nothing_is_removed() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    write(&root.join("Library/Caches/com.a/c.bin"), &[1u8; 4096]);
    let out = cli(root, &["cleanup", "--remove"]);
    assert!(!out.status.success());
    assert!(root.join("Library/Caches/com.a/c.bin").exists());
}
