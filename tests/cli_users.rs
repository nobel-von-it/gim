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
            "gim_users_test_{prefix}_{}_{nanos}_{n}",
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

fn config_path(xdg_config: &Path) -> PathBuf {
    xdg_config.join("gim").join("config.toml")
}

fn write_config(xdg_config: &Path, roots: &[&Path], user_names: &[&str]) {
    let path = config_path(xdg_config);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let render_paths = roots
        .iter()
        .map(|p| format!("\"{}\"", p.display()))
        .collect::<Vec<_>>()
        .join(", ");
    let render_names = user_names
        .iter()
        .map(|n| format!("\"{n}\""))
        .collect::<Vec<_>>()
        .join(", ");
    fs::write(
        path,
        format!("roots = [{render_paths}]\nuser_names = [{render_names}]\njobs = 4\n"),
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
}

fn setup_repos(tmp: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let root = tmp.join("code");
    let own = root.join("own_repo");
    let foreign = root.join("foreign_repo");
    let local = root.join("local_repo");
    fs::create_dir_all(&root).unwrap();
    init_repo(&own);
    init_repo(&foreign);
    init_repo(&local);
    git(
        &own,
        &[
            "remote",
            "add",
            "origin",
            "git@github.com:nobel-von-it/own.git",
        ],
    );
    git(
        &foreign,
        &[
            "remote",
            "add",
            "origin",
            "https://github.com/neovim/neovim.git",
        ],
    );
    (own, foreign, local)
}

#[test]
fn test_default_check_hides_foreign_repo() {
    let tmp = TempDir::new("check_foreign");
    let (home, xdg_config, xdg_cache) = env_paths(tmp.path());
    let (own, foreign, local) = setup_repos(tmp.path());
    write_config(&xdg_config, &[&tmp.path().join("code")], &["nobel-von-it"]);
    write_cache(&xdg_cache, &[&own, &foreign, &local]);

    let plain = run_gim(&home, &xdg_config, &xdg_cache, &["check"]);
    assert_eq!(plain.status.code(), Some(1), "stderr: {}", err(&plain));
    let text = out(&plain);
    assert!(text.contains("own_repo"), "output: {text}");
    assert!(text.contains("local_repo"), "output: {text}");
    assert!(!text.contains("foreign_repo"), "output: {text}");

    let all = run_gim(&home, &xdg_config, &xdg_cache, &["check", "--all"]);
    assert_eq!(all.status.code(), Some(1), "stderr: {}", err(&all));
    let text_all = out(&all);
    assert!(text_all.contains("foreign_repo"), "output: {text_all}");
    assert!(text_all.contains("foreign"), "output: {text_all}");
}

#[test]
fn test_check_short_counts_only_own_repos_by_default() {
    let tmp = TempDir::new("short_foreign");
    let (home, xdg_config, xdg_cache) = env_paths(tmp.path());
    let (own, foreign, _) = setup_repos(tmp.path());
    write_config(&xdg_config, &[&tmp.path().join("code")], &["nobel-von-it"]);
    write_cache(&xdg_cache, &[&own, &foreign]);

    let plain = run_gim(&home, &xdg_config, &xdg_cache, &["check", "--short"]);
    assert_eq!(plain.status.code(), Some(1));
    assert_eq!(out(&plain), "1\n");

    let all = run_gim(
        &home,
        &xdg_config,
        &xdg_cache,
        &["check", "--short", "--all"],
    );
    assert_eq!(all.status.code(), Some(1));
    assert_eq!(out(&all), "2\n");
}

#[test]
fn test_default_pull_hides_foreign_repo() {
    let tmp = TempDir::new("pull_foreign");
    let (home, xdg_config, xdg_cache) = env_paths(tmp.path());
    let (own, foreign, _) = setup_repos(tmp.path());
    write_config(&xdg_config, &[&tmp.path().join("code")], &["nobel-von-it"]);
    write_cache(&xdg_cache, &[&own, &foreign]);

    let plain = run_gim(&home, &xdg_config, &xdg_cache, &["pull"]);
    let text = out(&plain);
    assert!(text.contains("own_repo"), "output: {text}");
    assert!(!text.contains("foreign_repo"), "output: {text}");

    let all = run_gim(&home, &xdg_config, &xdg_cache, &["pull", "--all"]);
    let text_all = out(&all);
    assert!(text_all.contains("foreign_repo"), "output: {text_all}");
    assert!(text_all.contains("foreign"), "output: {text_all}");
}

#[test]
fn test_users_add_remove_list() {
    let tmp = TempDir::new("users_cli");
    let (home, xdg_config, xdg_cache) = env_paths(tmp.path());
    let root = tmp.path().join("code");
    fs::create_dir_all(&root).unwrap();
    assert_eq!(
        run_gim(
            &home,
            &xdg_config,
            &xdg_cache,
            &["init", root.to_str().unwrap()]
        )
        .status
        .code(),
        Some(0)
    );

    let listed = run_gim(&home, &xdg_config, &xdg_cache, &["users"]);
    assert_eq!(listed.status.code(), Some(0));
    assert_eq!(out(&listed).trim(), "(none)");

    let added = run_gim(
        &home,
        &xdg_config,
        &xdg_cache,
        &["users", "add", "nimirus", "nobel-von-it"],
    );
    assert_eq!(added.status.code(), Some(0), "stderr: {}", err(&added));
    assert_eq!(out(&added).trim(), "nimirus, nobel-von-it");

    let duplicate = run_gim(
        &home,
        &xdg_config,
        &xdg_cache,
        &["users", "add", "NOBEL-VON-IT"],
    );
    assert_eq!(duplicate.status.code(), Some(0));
    assert_eq!(out(&duplicate).trim(), "nimirus, nobel-von-it");

    let removed = run_gim(
        &home,
        &xdg_config,
        &xdg_cache,
        &["users", "remove", "nimirus"],
    );
    assert_eq!(removed.status.code(), Some(0));
    assert_eq!(out(&removed).trim(), "nobel-von-it");

    let content = fs::read_to_string(config_path(&xdg_config)).unwrap();
    assert!(content.contains("user_names = [\"nobel-von-it\"]"));

    let bad = run_gim(&home, &xdg_config, &xdg_cache, &["users", "bogus"]);
    assert_eq!(bad.status.code(), Some(2));
}

#[test]
fn test_users_default_seeded_from_global_git_config() {
    let tmp = TempDir::new("users_global");
    let (home, xdg_config, xdg_cache) = env_paths(tmp.path());
    let root = tmp.path().join("code");
    fs::create_dir_all(&root).unwrap();
    fs::write(home.join(".gitconfig"), "[user]\n\tname = nobel-von-it\n").unwrap();

    let init = run_gim(
        &home,
        &xdg_config,
        &xdg_cache,
        &["init", root.to_str().unwrap()],
    );
    assert_eq!(init.status.code(), Some(0), "stderr: {}", err(&init));
    let content = fs::read_to_string(config_path(&xdg_config)).unwrap();
    assert!(content.contains("user_names = [\"nobel-von-it\"]"));
}
