use std::fs;
use std::io::Write;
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
            "gim_test_{}_{}_{}_{}",
            prefix,
            std::process::id(),
            nanos,
            n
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

fn gim_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_gim"))
}

fn run_gim(home: &Path, xdg_config: &Path, xdg_cache: &Path, args: &[&str]) -> Output {
    Command::new(gim_bin())
        .args(args)
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", xdg_config)
        .env("XDG_CACHE_HOME", xdg_cache)
        .env("NO_COLOR", "1")
        .output()
        .unwrap()
}

fn stdout_str(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).to_string()
}
fn stderr_str(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).to_string()
}

fn write_config(xdg_config: &Path, roots: &[PathBuf], jobs: usize) {
    let cfg_dir = xdg_config.join("gim");
    fs::create_dir_all(&cfg_dir).unwrap();
    let mut f = fs::File::create(cfg_dir.join("config.toml")).unwrap();
    let roots_str = roots
        .iter()
        .map(|r| format!("\"{}\"", r.display()))
        .collect::<Vec<_>>()
        .join(", ");
    writeln!(f, "roots = [{}]", roots_str).unwrap();
    writeln!(f, "jobs = {}", jobs).unwrap();
}

fn write_cache(xdg_cache: &Path, repos: &[PathBuf]) {
    let cache_dir = xdg_cache.join("gim");
    fs::create_dir_all(&cache_dir).unwrap();
    let mut content = String::new();
    for r in repos {
        content.push_str(&r.to_string_lossy());
        content.push('\n');
    }
    fs::write(cache_dir.join("repos"), content).unwrap();
}

fn git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .status()
        .unwrap();
    assert!(
        status.success(),
        "git {:?} failed in {}",
        args,
        dir.display()
    );
}

fn init_repo(dir: &Path) {
    fs::create_dir_all(dir).unwrap();
    let out = Command::new("git")
        .arg("init")
        .arg("-b")
        .arg("main")
        .arg(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git init failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    git(dir, &["config", "user.name", "Test User"]);
    git(dir, &["config", "user.email", "test@example.com"]);
}

fn commit_file(repo: &Path, name: &str, content: &str, msg: &str) {
    let p = repo.join(name);
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(&p, content).unwrap();
    git(repo, &["add", name]);
    git(repo, &["commit", "-m", msg]);
}

#[test]
fn test_check_all_clean_exit_0() {
    let tmp = TempDir::new("check_clean");
    let home = tmp.path().join("home");
    let xdg_config = tmp.path().join("xdg_config");
    let xdg_cache = tmp.path().join("xdg_cache");
    fs::create_dir_all(&home).unwrap();

    let origin = tmp.path().join("origin.git");
    let st = Command::new("git")
        .args(["init", "--bare", "-b", "main"])
        .arg(&origin)
        .status()
        .unwrap();
    assert!(st.success());

    let repo = tmp.path().join("repo");
    let st = Command::new("git")
        .args(["clone"])
        .arg(&origin)
        .arg(&repo)
        .env("GIT_TERMINAL_PROMPT", "0")
        .status()
        .unwrap();
    assert!(st.success());
    git(&repo, &["config", "user.name", "Test User"]);
    git(&repo, &["config", "user.email", "test@example.com"]);
    commit_file(&repo, "f.txt", "hi\n", "init");
    git(&repo, &["push", "-u", "origin", "main"]);

    write_config(&xdg_config, &[tmp.path().join("dummy")], 4);
    write_cache(&xdg_cache, &[repo.clone()]);

    let out = run_gim(&home, &xdg_config, &xdg_cache, &["check"]);
    assert_eq!(out.status.code(), Some(0), "stderr: {}", stderr_str(&out));
    assert_eq!(
        stdout_str(&out),
        "",
        "stdout should be empty for clean repos"
    );

    let out_all = run_gim(&home, &xdg_config, &xdg_cache, &["check", "--all"]);
    assert_eq!(
        out_all.status.code(),
        Some(0),
        "stderr: {}",
        stderr_str(&out_all)
    );
    let s = stdout_str(&out_all);
    assert!(s.contains("repo"), "expected repo path in output, got: {s}");
}

#[test]
fn test_check_dirty_and_stash_exit_1() {
    let tmp = TempDir::new("check_dirty");
    let home = tmp.path().join("home");
    let xdg_config = tmp.path().join("xdg_config");
    let xdg_cache = tmp.path().join("xdg_cache");
    fs::create_dir_all(&home).unwrap();

    let repo_dirty = tmp.path().join("repo_dirty");
    init_repo(&repo_dirty);
    commit_file(&repo_dirty, "base.txt", "base\n", "init");
    fs::write(repo_dirty.join("foo.txt"), "x\n").unwrap(); // untracked

    let repo_stash = tmp.path().join("repo_stash");
    init_repo(&repo_stash);
    commit_file(&repo_stash, "base.txt", "base\n", "init");
    fs::write(repo_stash.join("base.txt"), "changed\n").unwrap();
    git(&repo_stash, &["stash", "push", "-m", "wip"]);

    write_config(&xdg_config, &[tmp.path().to_path_buf()], 4);
    write_cache(&xdg_cache, &[repo_dirty.clone(), repo_stash.clone()]);

    let out = run_gim(&home, &xdg_config, &xdg_cache, &["check"]);
    assert_eq!(out.status.code(), Some(1), "stderr: {}", stderr_str(&out));
    let s = stdout_str(&out);
    assert!(s.contains("repo_dirty"), "output: {s}");
    assert!(s.contains("dirty"), "output: {s}");
    assert!(s.contains("repo_stash"), "output: {s}");
    assert!(s.contains("stash:1"), "output: {s}");
}

#[test]
fn test_check_script_flags() {
    let tmp = TempDir::new("check_flags");
    let home = tmp.path().join("home");
    let xdg_config = tmp.path().join("xdg_config");
    let xdg_cache = tmp.path().join("xdg_cache");
    fs::create_dir_all(&home).unwrap();

    let repo_dirty = tmp.path().join("repo_dirty");
    init_repo(&repo_dirty);
    commit_file(&repo_dirty, "base.txt", "base\n", "init");
    fs::write(repo_dirty.join("foo.txt"), "x\n").unwrap();

    let repo_stash = tmp.path().join("repo_stash");
    init_repo(&repo_stash);
    commit_file(&repo_stash, "base.txt", "base\n", "init");
    fs::write(repo_stash.join("base.txt"), "changed\n").unwrap();
    git(&repo_stash, &["stash", "push", "-m", "wip"]);

    write_config(&xdg_config, &[tmp.path().to_path_buf()], 4);
    write_cache(&xdg_cache, &[repo_dirty.clone(), repo_stash.clone()]);

    let out_q = run_gim(&home, &xdg_config, &xdg_cache, &["check", "--quiet"]);
    assert_eq!(out_q.status.code(), Some(1));
    assert_eq!(stdout_str(&out_q), "");

    let out_s = run_gim(&home, &xdg_config, &xdg_cache, &["check", "--short"]);
    assert_eq!(out_s.status.code(), Some(1));
    assert_eq!(stdout_str(&out_s), "2\n");

    let out_p = run_gim(&home, &xdg_config, &xdg_cache, &["check", "--paths"]);
    assert_eq!(out_p.status.code(), Some(1));
    let mut lines: Vec<String> = stdout_str(&out_p).lines().map(|l| l.to_string()).collect();
    lines.sort();
    let mut expected = vec![
        repo_dirty.display().to_string(),
        repo_stash.display().to_string(),
    ];
    expected.sort();
    assert_eq!(lines, expected);
}

#[test]
fn test_check_missing_cached_repo() {
    let tmp = TempDir::new("check_missing");
    let home = tmp.path().join("home");
    let xdg_config = tmp.path().join("xdg_config");
    let xdg_cache = tmp.path().join("xdg_cache");
    fs::create_dir_all(&home).unwrap();

    let missing = tmp.path().join("gone_repo");
    // intentionally not created
    write_config(&xdg_config, &[tmp.path().to_path_buf()], 4);
    write_cache(&xdg_cache, &[missing.clone()]);

    let out = run_gim(&home, &xdg_config, &xdg_cache, &["check"]);
    assert_eq!(out.status.code(), Some(1), "stderr: {}", stderr_str(&out));
    let s = stdout_str(&out);
    assert!(s.contains("missing"), "output: {s}");
}
