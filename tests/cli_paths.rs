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
            "gim_paths_test_{prefix}_{}_{nanos}_{n}",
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

fn err(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).to_string()
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).to_string()
}

fn config_path(xdg_config: &Path) -> PathBuf {
    xdg_config.join("gim").join("config.toml")
}

fn write_config(xdg_config: &Path, roots: &[&Path], ignore: &[&Path]) {
    let path = config_path(xdg_config);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let render = |paths: &[&Path]| {
        paths
            .iter()
            .map(|p| format!("\"{}\"", p.display()))
            .collect::<Vec<_>>()
            .join(", ")
    };
    fs::write(
        path,
        format!(
            "roots = [{}]\nignore = [{}]\n",
            render(roots),
            render(ignore)
        ),
    )
    .unwrap();
}

fn env_paths(tmp: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let home = tmp.join("home");
    let xdg_config = tmp.join("xdg_config");
    let xdg_cache = tmp.join("xdg_cache");
    fs::create_dir_all(&home).unwrap();
    (home, xdg_config, xdg_cache)
}

#[test]
fn test_init_rejects_missing_root() {
    let tmp = TempDir::new("init_missing");
    let (home, xdg_config, xdg_cache) = env_paths(tmp.path());
    let missing = tmp.path().join("sldkfjsldkfjsdlk");

    let out = run_gim(
        &home,
        &xdg_config,
        &xdg_cache,
        &["init", missing.to_str().unwrap()],
    );
    assert_eq!(out.status.code(), Some(2), "stderr: {}", err(&out));
    let msg = err(&out);
    assert!(msg.contains("does not exist"), "stderr: {msg}");
    assert!(
        msg.contains(&missing.display().to_string()),
        "stderr: {msg}"
    );
    assert!(!config_path(&xdg_config).exists());
}

#[test]
fn test_init_rejects_file_as_root() {
    let tmp = TempDir::new("init_file");
    let (home, xdg_config, xdg_cache) = env_paths(tmp.path());
    let file = tmp.path().join("notes.txt");
    fs::write(&file, "text").unwrap();

    let out = run_gim(
        &home,
        &xdg_config,
        &xdg_cache,
        &["init", file.to_str().unwrap()],
    );
    assert_eq!(out.status.code(), Some(2), "stderr: {}", err(&out));
    let msg = err(&out);
    assert!(msg.contains("not a directory"), "stderr: {msg}");
    assert!(!config_path(&xdg_config).exists());
}

#[test]
fn test_init_accepts_existing_root() {
    let tmp = TempDir::new("init_ok");
    let (home, xdg_config, xdg_cache) = env_paths(tmp.path());
    let root = tmp.path().join("code");
    fs::create_dir_all(&root).unwrap();

    let out = run_gim(
        &home,
        &xdg_config,
        &xdg_cache,
        &["init", root.to_str().unwrap()],
    );
    assert_eq!(out.status.code(), Some(0), "stderr: {}", err(&out));
    let content = fs::read_to_string(config_path(&xdg_config)).unwrap();
    assert!(content.contains(&root.display().to_string()));
}

#[test]
fn test_scan_rejects_missing_root_from_config() {
    let tmp = TempDir::new("config_root");
    let (home, xdg_config, xdg_cache) = env_paths(tmp.path());
    let missing = tmp.path().join("no-such-dir");
    write_config(&xdg_config, &[&missing], &[]);

    let out = run_gim(&home, &xdg_config, &xdg_cache, &["scan"]);
    assert_eq!(out.status.code(), Some(2), "stderr: {}", err(&out));
    let msg = err(&out);
    assert!(msg.contains("does not exist"), "stderr: {msg}");
    assert!(
        msg.contains(&missing.display().to_string()),
        "stderr: {msg}"
    );
}

#[test]
fn test_scan_rejects_missing_ignore_from_config() {
    let tmp = TempDir::new("config_ignore");
    let (home, xdg_config, xdg_cache) = env_paths(tmp.path());
    let root = tmp.path().join("code");
    let missing = tmp.path().join("no-such-repo");
    fs::create_dir_all(&root).unwrap();
    write_config(&xdg_config, &[&root], &[&missing]);

    let out = run_gim(&home, &xdg_config, &xdg_cache, &["scan"]);
    assert_eq!(out.status.code(), Some(2), "stderr: {}", err(&out));
    let msg = err(&out);
    assert!(msg.contains("does not exist"), "stderr: {msg}");
    assert!(
        msg.contains(&missing.display().to_string()),
        "stderr: {msg}"
    );
}

#[test]
fn test_init_absolutizes_relative_root() {
    let tmp = TempDir::new("init_abs");
    let (home, xdg_config, xdg_cache) = env_paths(tmp.path());
    let cwd = tmp.path().join("cwd");
    let target = tmp.path().join("code").join("nested");
    fs::create_dir_all(&cwd).unwrap();
    fs::create_dir_all(&target).unwrap();

    let out = run_gim_in(
        &home,
        &xdg_config,
        &xdg_cache,
        &cwd,
        &["init", "../code/nested"],
    );
    assert_eq!(out.status.code(), Some(0), "stderr: {}", err(&out));
    let content = fs::read_to_string(config_path(&xdg_config)).unwrap();
    assert!(
        content.contains(&format!("\"{}\"", target.display())),
        "config: {content}"
    );
    assert!(!content.contains("../"), "config: {content}");
}

#[test]
fn test_config_parses_relative_root_from_cwd() {
    let tmp = TempDir::new("config_abs");
    let (home, xdg_config, xdg_cache) = env_paths(tmp.path());
    let cwd = tmp.path().join("cwd");
    let code = tmp.path().join("code");
    let repo = code.join("repo");
    fs::create_dir_all(&cwd).unwrap();
    fs::create_dir_all(repo.join(".git")).unwrap();
    write_config(&xdg_config, &[Path::new("../code")], &[]);

    let out = run_gim_in(&home, &xdg_config, &xdg_cache, &cwd, &["scan"]);
    assert_eq!(out.status.code(), Some(0), "stderr: {}", err(&out));
    let cache = fs::read_to_string(xdg_cache.join("gim").join("repos")).unwrap();
    assert_eq!(cache.trim(), repo.display().to_string());
}

#[test]
fn test_ignore_rejects_missing_path() {
    let tmp = TempDir::new("ignore_missing");
    let (home, xdg_config, xdg_cache) = env_paths(tmp.path());
    let root = tmp.path().join("code");
    let missing = tmp.path().join("no-such-repo");
    fs::create_dir_all(&root).unwrap();
    write_config(&xdg_config, &[&root], &[]);
    let before = fs::read_to_string(config_path(&xdg_config)).unwrap();

    let out = run_gim(
        &home,
        &xdg_config,
        &xdg_cache,
        &["ignore", missing.to_str().unwrap()],
    );
    assert_eq!(out.status.code(), Some(2), "stderr: {}", err(&out));
    let msg = err(&out);
    assert!(msg.contains("does not exist"), "stderr: {msg}");
    assert!(stdout(&out).is_empty());
    assert_eq!(
        fs::read_to_string(config_path(&xdg_config)).unwrap(),
        before
    );
}
