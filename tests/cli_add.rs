use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

struct TempDir(PathBuf);
impl TempDir {
    fn new(prefix: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "gim_add_test_{prefix}_{}_{nanos}_{n}",
            std::process::id()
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

fn run_gim(home: &Path, xdg_config: &Path, xdg_cache: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_gim"))
        .args(args)
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", xdg_config)
        .env("XDG_CACHE_HOME", xdg_cache)
        .env("NO_COLOR", "1")
        .output()
        .unwrap()
}

fn run_gim_in(
    home: &Path,
    xdg_config: &Path,
    xdg_cache: &Path,
    cwd: &Path,
    args: &[&str],
) -> Output {
    Command::new(env!("CARGO_BIN_EXE_gim"))
        .args(args)
        .current_dir(cwd)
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

fn env_paths(tmp: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let home = tmp.join("home");
    let xdg_config = tmp.join("xdg_config");
    let xdg_cache = tmp.join("xdg_cache");
    fs::create_dir_all(&home).unwrap();
    (home, xdg_config, xdg_cache)
}

fn config_path(xdg_config: &Path) -> PathBuf {
    xdg_config.join("gim").join("config.toml")
}

fn cache_path(xdg_cache: &Path) -> PathBuf {
    xdg_cache.join("gim").join("repos")
}

fn init_repo(dir: &Path) {
    fs::create_dir_all(dir).unwrap();
    let status = Command::new("git")
        .args(["init", "-b", "main"])
        .arg(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .status()
        .unwrap();
    assert!(status.success(), "git init failed in {}", dir.display());
}

fn setup_with_config(tmp: &Path, root: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let paths = env_paths(tmp);
    let result = run_gim(
        &paths.0,
        &paths.1,
        &paths.2,
        &["init", root.to_str().unwrap()],
    );
    assert_eq!(result.status.code(), Some(0), "stderr: {}", err(&result));
    paths
}

fn cached_paths(xdg_cache: &Path) -> Vec<String> {
    let content = fs::read_to_string(cache_path(xdg_cache)).unwrap();
    content.lines().map(str::to_string).collect()
}

#[test]
fn test_add_existing_repo_updates_config_and_cache() {
    let tmp = TempDir::new("add_ok");
    let root = tmp.path().join("code");
    let repo = tmp.path().join("outside_repo");
    fs::create_dir_all(&root).unwrap();
    init_repo(&repo);
    let (home, xdg_config, xdg_cache) = setup_with_config(tmp.path(), &root);

    let result = run_gim(
        &home,
        &xdg_config,
        &xdg_cache,
        &["add", repo.to_str().unwrap()],
    );
    assert_eq!(result.status.code(), Some(0), "stderr: {}", err(&result));
    assert!(out(&result).contains("added"), "stdout: {}", out(&result));

    let config = fs::read_to_string(config_path(&xdg_config)).unwrap();
    assert!(
        config.contains(&format!("repos = [\"{}\"]", repo.display())),
        "config: {config}"
    );
    assert_eq!(cached_paths(&xdg_cache), vec![repo.display().to_string()]);
}

#[test]
fn test_add_rejects_non_repo_directory() {
    let tmp = TempDir::new("add_plain");
    let root = tmp.path().join("code");
    let plain = tmp.path().join("plain_dir");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&plain).unwrap();
    let (home, xdg_config, xdg_cache) = setup_with_config(tmp.path(), &root);
    let before = fs::read_to_string(config_path(&xdg_config)).unwrap();

    let result = run_gim(
        &home,
        &xdg_config,
        &xdg_cache,
        &["add", plain.to_str().unwrap()],
    );
    assert_eq!(result.status.code(), Some(2), "stderr: {}", err(&result));
    let msg = err(&result);
    assert!(msg.contains("not a git repository"), "stderr: {msg}");
    assert!(msg.contains(&plain.display().to_string()), "stderr: {msg}");
    assert_eq!(
        fs::read_to_string(config_path(&xdg_config)).unwrap(),
        before
    );
    assert!(!cache_path(&xdg_cache).exists());
}

#[test]
fn test_add_rejects_missing_path() {
    let tmp = TempDir::new("add_missing");
    let root = tmp.path().join("code");
    let missing = tmp.path().join("sldkfjsldkfjsdlk");
    fs::create_dir_all(&root).unwrap();
    let (home, xdg_config, xdg_cache) = setup_with_config(tmp.path(), &root);
    let before = fs::read_to_string(config_path(&xdg_config)).unwrap();

    let result = run_gim(
        &home,
        &xdg_config,
        &xdg_cache,
        &["add", missing.to_str().unwrap()],
    );
    assert_eq!(result.status.code(), Some(2), "stderr: {}", err(&result));
    assert!(
        err(&result).contains("does not exist"),
        "stderr: {}",
        err(&result)
    );
    assert_eq!(
        fs::read_to_string(config_path(&xdg_config)).unwrap(),
        before
    );
    assert!(!cache_path(&xdg_cache).exists());
}

#[test]
fn test_add_absolutizes_relative_repo() {
    let tmp = TempDir::new("add_abs");
    let root = tmp.path().join("code");
    let cwd = tmp.path().join("cwd");
    let repo = tmp.path().join("outside_repo");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&cwd).unwrap();
    init_repo(&repo);
    let (home, xdg_config, xdg_cache) = setup_with_config(tmp.path(), &root);

    let result = run_gim_in(
        &home,
        &xdg_config,
        &xdg_cache,
        &cwd,
        &["add", "../outside_repo"],
    );
    assert_eq!(result.status.code(), Some(0), "stderr: {}", err(&result));

    let config = fs::read_to_string(config_path(&xdg_config)).unwrap();
    assert!(
        config.contains(&format!("repos = [\"{}\"]", repo.display())),
        "config: {config}"
    );
    assert_eq!(cached_paths(&xdg_cache), vec![repo.display().to_string()]);
}

#[test]
fn test_add_is_idempotent() {
    let tmp = TempDir::new("add_twice");
    let root = tmp.path().join("code");
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&root).unwrap();
    init_repo(&repo);
    let (home, xdg_config, xdg_cache) = setup_with_config(tmp.path(), &root);
    let args = ["add", repo.to_str().unwrap()];

    run_gim(&home, &xdg_config, &xdg_cache, &args);
    let result = run_gim(&home, &xdg_config, &xdg_cache, &args);
    assert_eq!(result.status.code(), Some(0), "stderr: {}", err(&result));

    let config = fs::read_to_string(config_path(&xdg_config)).unwrap();
    let needle = repo.display().to_string();
    assert_eq!(config.matches(&needle).count(), 1, "config: {config}");
    assert_eq!(cached_paths(&xdg_cache), vec![needle]);
}

#[test]
fn test_ignore_removes_explicit_repo() {
    let tmp = TempDir::new("add_ignore");
    let root = tmp.path().join("code");
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&root).unwrap();
    init_repo(&repo);
    let (home, xdg_config, xdg_cache) = setup_with_config(tmp.path(), &root);

    let added = run_gim(
        &home,
        &xdg_config,
        &xdg_cache,
        &["add", repo.to_str().unwrap()],
    );
    assert_eq!(added.status.code(), Some(0), "stderr: {}", err(&added));
    let ignored = run_gim(
        &home,
        &xdg_config,
        &xdg_cache,
        &["ignore", repo.to_str().unwrap()],
    );
    assert_eq!(ignored.status.code(), Some(0), "stderr: {}", err(&ignored));
    let scanned = run_gim(&home, &xdg_config, &xdg_cache, &["scan"]);
    assert_eq!(scanned.status.code(), Some(0), "stderr: {}", err(&scanned));

    assert!(cached_paths(&xdg_cache).is_empty());
    let config = fs::read_to_string(config_path(&xdg_config)).unwrap();
    assert_eq!(
        config.matches(&repo.display().to_string()).count(),
        1,
        "config: {config}"
    );
}

#[test]
fn test_scan_merges_explicit_repo_with_roots() {
    let tmp = TempDir::new("add_scan");
    let root = tmp.path().join("code");
    let inside = root.join("inside_repo");
    let outside = tmp.path().join("outside_repo");
    fs::create_dir_all(&root).unwrap();
    init_repo(&inside);
    init_repo(&outside);
    let (home, xdg_config, xdg_cache) = setup_with_config(tmp.path(), &root);

    let added = run_gim(
        &home,
        &xdg_config,
        &xdg_cache,
        &["add", outside.to_str().unwrap()],
    );
    assert_eq!(added.status.code(), Some(0), "stderr: {}", err(&added));
    let scanned = run_gim(&home, &xdg_config, &xdg_cache, &["scan"]);
    assert_eq!(scanned.status.code(), Some(0), "stderr: {}", err(&scanned));

    let mut expected = vec![inside.display().to_string(), outside.display().to_string()];
    expected.sort();
    assert_eq!(cached_paths(&xdg_cache), expected);
}
