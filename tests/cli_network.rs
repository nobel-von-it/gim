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

fn write_config(xdg_config: &Path, roots: &[PathBuf], jobs: usize, timeout: u64) {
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
    writeln!(f, "timeout_secs = {}", timeout).unwrap();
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
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {:?} failed in {}: {}",
        args,
        dir.display(),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn git_out(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {:?} failed in {}: {}",
        args,
        dir.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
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

struct NetworkSetup {
    tmp: TempDir,
    home: PathBuf,
    xdg_config: PathBuf,
    xdg_cache: PathBuf,
    origin: PathBuf,
    clone_a: PathBuf,
    clone_b: PathBuf,
}

fn setup() -> NetworkSetup {
    let tmp = TempDir::new("net");
    let home = tmp.path().join("home");
    let xdg_config = tmp.path().join("xdg_config");
    let xdg_cache = tmp.path().join("xdg_cache");
    fs::create_dir_all(&home).unwrap();

    let origin = tmp.path().join("origin.git");
    let out = Command::new("git")
        .args(["init", "--bare", "-b", "main"])
        .arg(&origin)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git init --bare failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let clone_a = tmp.path().join("clone_a");
    let out = Command::new("git")
        .args(["clone"])
        .arg(&origin)
        .arg(&clone_a)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git clone failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    git(&clone_a, &["config", "user.name", "Test User"]);
    git(&clone_a, &["config", "user.email", "test@example.com"]);
    commit_file(&clone_a, "init.txt", "init\n", "init");
    git(&clone_a, &["push", "-u", "origin", "main"]);

    let clone_b = tmp.path().join("clone_b");
    let out = Command::new("git")
        .args(["clone"])
        .arg(&origin)
        .arg(&clone_b)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git clone failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    git(&clone_b, &["config", "user.name", "Test User"]);
    git(&clone_b, &["config", "user.email", "test@example.com"]);

    write_config(&xdg_config, &[tmp.path().to_path_buf()], 4, 15);
    write_cache(&xdg_cache, &[clone_b.clone()]);

    NetworkSetup {
        tmp,
        home,
        xdg_config,
        xdg_cache,
        origin,
        clone_a,
        clone_b,
    }
}

#[test]
fn test_check_with_fetch_detects_behind() {
    let s = setup();
    commit_file(&s.clone_a, "new.txt", "new\n", "new commit");
    git(&s.clone_a, &["push"]);

    let offline = run_gim(&s.home, &s.xdg_config, &s.xdg_cache, &["check"]);
    assert_eq!(
        offline.status.code(),
        Some(0),
        "stderr: {}",
        stderr_str(&offline)
    );
    assert_eq!(stdout_str(&offline), "");

    let fetched = run_gim(&s.home, &s.xdg_config, &s.xdg_cache, &["check", "-f"]);
    assert_eq!(
        fetched.status.code(),
        Some(1),
        "stderr: {}",
        stderr_str(&fetched)
    );
    let out = stdout_str(&fetched);
    assert!(out.contains("clone_b"), "output: {out}");
    assert!(out.contains("↓1"), "output: {out}");
    let _ = &s.origin;
}

#[test]
fn test_pull_fast_forward_success() {
    let s = setup();
    commit_file(&s.clone_a, "one.txt", "one\n", "one");
    commit_file(&s.clone_a, "two.txt", "two\n", "two");
    git(&s.clone_a, &["push"]);

    let out = run_gim(&s.home, &s.xdg_config, &s.xdg_cache, &["pull"]);
    assert_eq!(out.status.code(), Some(0), "stderr: {}", stderr_str(&out));
    let text = stdout_str(&out);
    assert!(text.contains("updated"), "output: {text}");
    assert!(text.contains("+2"), "output: {text}");

    let head_a = git_out(&s.clone_a, &["rev-parse", "HEAD"]);
    let head_b = git_out(&s.clone_b, &["rev-parse", "HEAD"]);
    assert_eq!(head_a, head_b);

    let again = run_gim(&s.home, &s.xdg_config, &s.xdg_cache, &["pull"]);
    assert_eq!(
        again.status.code(),
        Some(0),
        "stderr: {}",
        stderr_str(&again)
    );
    assert_eq!(stdout_str(&again), "");
}

#[test]
fn test_pull_skips_dirty_repo() {
    let s = setup();
    commit_file(&s.clone_a, "new.txt", "new\n", "new commit");
    git(&s.clone_a, &["push"]);
    let head_before = git_out(&s.clone_b, &["rev-parse", "HEAD"]);

    fs::write(s.clone_b.join("init.txt"), "locally modified\n").unwrap();

    let out = run_gim(&s.home, &s.xdg_config, &s.xdg_cache, &["pull"]);
    assert_eq!(out.status.code(), Some(1), "stderr: {}", stderr_str(&out));
    let text = stdout_str(&out);
    assert!(text.contains("skipped"), "output: {text}");
    assert!(text.contains("dirty"), "output: {text}");
    assert_eq!(
        fs::read_to_string(s.clone_b.join("init.txt")).unwrap(),
        "locally modified\n"
    );
    assert_eq!(git_out(&s.clone_b, &["rev-parse", "HEAD"]), head_before);
}

#[test]
fn test_pull_refuses_diverged_branch() {
    let s = setup();
    commit_file(&s.clone_a, "a.txt", "a\n", "A");
    git(&s.clone_a, &["push"]);
    commit_file(&s.clone_b, "b.txt", "b\n", "B");
    let head_b = git_out(&s.clone_b, &["rev-parse", "HEAD"]);

    let out = run_gim(&s.home, &s.xdg_config, &s.xdg_cache, &["pull"]);
    assert_eq!(out.status.code(), Some(1), "stderr: {}", stderr_str(&out));
    let text = stdout_str(&out);
    assert!(text.contains("diverged"), "output: {text}");
    assert_eq!(git_out(&s.clone_b, &["rev-parse", "HEAD"]), head_b);

    let out_items = git_out(&s.clone_b, &["log", "--oneline"]);
    assert!(
        !out_items.to_lowercase().contains("merge"),
        "output: {out_items}"
    );
}
