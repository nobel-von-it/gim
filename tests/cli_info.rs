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
            "gim_info_test_{prefix}_{}_{nanos}_{n}",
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

fn out(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).to_string()
}
fn err(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

fn env_paths(tmp: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let home = tmp.join("home");
    let xdg_config = tmp.join("xdg_config");
    let xdg_cache = tmp.join("xdg_cache");
    fs::create_dir_all(&home).unwrap();
    (home, xdg_config, xdg_cache)
}

fn write_config(xdg_config: &Path, root: &Path, user_names: &[&str]) {
    let path = xdg_config.join("gim").join("config.toml");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let names = user_names
        .iter()
        .map(|n| format!("\"{n}\""))
        .collect::<Vec<_>>()
        .join(", ");
    fs::write(
        path,
        format!(
            "roots = [\"{}\"]\nuser_names = [{names}]\njobs = 4\n",
            root.display()
        ),
    )
    .unwrap();
}

fn write_cache(xdg_cache: &Path, repos: &[&Path]) {
    let path = xdg_cache.join("gim").join("repos");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut content = String::new();
    for repo in repos {
        content.push_str(&repo.display().to_string());
        content.push('\n');
    }
    fs::write(path, content).unwrap();
}

fn git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?} failed in {}", dir.display());
}

fn init_repo(dir: &Path) {
    fs::create_dir_all(dir).unwrap();
    let status = Command::new("git")
        .args(["init", "-b", "main"])
        .arg(dir)
        .status()
        .unwrap();
    assert!(status.success(), "git init failed in {}", dir.display());
    fs::write(dir.join("base.txt"), "base\n").unwrap();
    git(
        dir,
        &[
            "-c",
            "user.name=gim test",
            "-c",
            "user.email=gim@example.com",
            "add",
            "base.txt",
        ],
    );
    git(
        dir,
        &[
            "-c",
            "user.name=gim test",
            "-c",
            "user.email=gim@example.com",
            "commit",
            "-m",
            "init",
        ],
    );
}

#[test]
fn test_info_shows_full_state_for_owned_repo() {
    let tmp = TempDir::new("own");
    let (home, xdg_config, xdg_cache) = env_paths(tmp.path());
    let repo = tmp.path().join("code").join("own_repo");
    init_repo(&repo);
    git(
        &repo,
        &["remote", "add", "origin", "git@github.com:nimirus/own.git"],
    );
    fs::write(repo.join("dirty.txt"), "dirty\n").unwrap();
    write_config(&xdg_config, &tmp.path().join("code"), &["nimirus"]);
    write_cache(&xdg_cache, &[&repo]);

    let result = run_gim(&home, &xdg_config, &xdg_cache, &["info", "own_repo"]);
    assert_eq!(result.status.code(), Some(1), "stderr: {}", err(&result));
    let text = out(&result);
    assert!(text.contains("Repository: own_repo"), "output: {text}");
    assert!(
        text.contains(&format!("Path:       {}", repo.display())),
        "output: {text}"
    );
    assert!(text.contains("Owner:      ours"), "output: {text}");
    assert!(text.contains("HEAD:       "), "output: {text}");
    assert!(text.contains("Branch:     main"), "output: {text}");
    assert!(text.contains("Upstream:   (none)"), "output: {text}");
    assert!(
        text.contains("State:      no upstream, dirty"),
        "output: {text}"
    );
    assert!(
        text.contains("Changes:    staged 0, unstaged 0, untracked 1, conflicts 0"),
        "output: {text}"
    );
    assert!(text.contains("Stashes:    0"), "output: {text}");
    assert!(
        text.contains("git@github.com:nimirus/own.git"),
        "output: {text}"
    );
    assert!(text.contains("[owner: nimirus (ours)]"), "output: {text}");
}

#[test]
fn test_info_finds_foreign_repo_and_reports_owner() {
    let tmp = TempDir::new("foreign");
    let (home, xdg_config, xdg_cache) = env_paths(tmp.path());
    let repo = tmp.path().join("code").join("foreign_repo");
    init_repo(&repo);
    git(
        &repo,
        &[
            "remote",
            "add",
            "origin",
            "https://github.com/neovim/neovim.git",
        ],
    );
    write_config(&xdg_config, &tmp.path().join("code"), &["nimirus"]);
    write_cache(&xdg_cache, &[&repo]);

    let result = run_gim(&home, &xdg_config, &xdg_cache, &["info", "foreign_repo"]);
    let text = out(&result);
    assert!(text.contains("Owner:      foreign"), "output: {text}");
    assert!(text.contains("[owner: neovim (foreign)]"), "output: {text}");
}

#[test]
fn test_info_missing_name_is_an_error() {
    let tmp = TempDir::new("missing");
    let (home, xdg_config, xdg_cache) = env_paths(tmp.path());
    let repo = tmp.path().join("code").join("known");
    init_repo(&repo);
    write_config(&xdg_config, &tmp.path().join("code"), &[]);
    write_cache(&xdg_cache, &[&repo]);

    let result = run_gim(&home, &xdg_config, &xdg_cache, &["info", "unknown"]);
    assert_eq!(result.status.code(), Some(2), "stderr: {}", err(&result));
    assert!(
        err(&result).contains("repository not found: unknown"),
        "stderr: {}",
        err(&result)
    );
}

#[test]
fn test_info_ambiguous_name_is_an_error() {
    let tmp = TempDir::new("ambiguous");
    let (home, xdg_config, xdg_cache) = env_paths(tmp.path());
    let first = tmp.path().join("a").join("dup");
    let second = tmp.path().join("b").join("dup");
    init_repo(&first);
    init_repo(&second);
    write_config(&xdg_config, &tmp.path().join("a"), &[]);
    write_cache(&xdg_cache, &[&first, &second]);

    let result = run_gim(&home, &xdg_config, &xdg_cache, &["info", "dup"]);
    assert_eq!(result.status.code(), Some(2), "stderr: {}", err(&result));
    assert!(
        err(&result).contains("ambiguous repository name: dup"),
        "stderr: {}",
        err(&result)
    );
}
