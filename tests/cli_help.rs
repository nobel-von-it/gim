use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

struct TempDir(PathBuf);
impl TempDir {
    fn new() -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "gim_test_help_{}_{}_{}_{}",
            std::process::id(),
            nanos,
            n,
            ""
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(args: &[&str], home: &Path, xdg_config: &Path, xdg_cache: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_gim"))
        .args(args)
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", xdg_config)
        .env("XDG_CACHE_HOME", xdg_cache)
        .env("NO_COLOR", "1")
        .output()
        .unwrap()
}

fn out(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).to_string()
}
fn err(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).to_string()
}

#[test]
fn test_help_and_version() {
    let tmp = TempDir::new();
    let home = tmp.path().join("home");
    let xdg_config = tmp.path().join("xdg_config");
    let xdg_cache = tmp.path().join("xdg_cache");
    fs::create_dir_all(&home).unwrap();

    let h = run(&["--help"], &home, &xdg_config, &xdg_cache);
    assert_eq!(h.status.code(), Some(0));
    let help = out(&h);
    assert!(help.contains("Usage:"));
    assert!(help.contains("gim init"));
    assert!(help.contains("--fetch"));

    let h2 = run(&["help"], &home, &xdg_config, &xdg_cache);
    assert_eq!(h2.status.code(), Some(0));
    assert!(out(&h2).contains("Usage:"));

    let v = run(&["--version"], &home, &xdg_config, &xdg_cache);
    assert_eq!(v.status.code(), Some(0));
    assert!(out(&v).trim().starts_with("gim "));
}

#[test]
fn test_first_run_hint_and_init() {
    let tmp = TempDir::new();
    let home = tmp.path().join("home");
    let xdg_config = tmp.path().join("xdg_config");
    let xdg_cache = tmp.path().join("xdg_cache");
    fs::create_dir_all(&home).unwrap();

    let first = run(&[], &home, &xdg_config, &xdg_cache);
    assert_eq!(first.status.code(), Some(2));
    let msg = err(&first);
    assert!(msg.contains("gim init"), "stderr: {msg}");
    assert!(msg.contains("config.toml"), "stderr: {msg}");

    let root = tmp.path().join("code");
    fs::create_dir_all(&root).unwrap();
    let init = run(
        &["init", root.to_str().unwrap()],
        &home,
        &xdg_config,
        &xdg_cache,
    );
    assert_eq!(init.status.code(), Some(0), "stderr: {}", err(&init));
    let cfg_path = xdg_config.join("gim").join("config.toml");
    let content = fs::read_to_string(&cfg_path).unwrap();
    assert!(content.contains(&root.to_string_lossy().to_string()));
    assert!(content.contains("timeout_secs = 15"));
    assert!(content.contains("jobs = 8"));
}
