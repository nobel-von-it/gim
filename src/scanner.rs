use crate::GimError;
use crate::config::Config;
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub fn scan_roots(config: &Config) -> Result<Vec<PathBuf>, GimError> {
    let mut found = BTreeSet::new();
    for root in &config.roots {
        if !root.exists() {
            eprintln!(
                "gim: warning: root does not exist, skipping: {}",
                root.display()
            );
            continue;
        }
        scan_dir(root, config, &mut found)?;
    }
    // Explicit repos are registered in config and are not subject to `ignore`
    // or `ignore_dirs`; duplicates with scanned repos are removed by the set.
    for repo in &config.repos {
        if !repo.exists() {
            eprintln!(
                "gim: warning: configured repo does not exist, skipping: {}",
                repo.display()
            );
            continue;
        }
        if !is_git_repo(repo) {
            eprintln!(
                "gim: warning: configured path is not a git repository, skipping: {}",
                repo.display()
            );
            continue;
        }
        found.insert(repo.clone());
    }
    Ok(found.into_iter().collect())
}

/// True when the path contains a `.git` directory (normal repo)
/// or a `.git` file (worktree/submodule).
pub fn is_git_repo(path: &Path) -> bool {
    matches!(
        fs::symlink_metadata(path.join(".git")),
        Ok(meta) if meta.is_dir() || meta.is_file()
    )
}

fn scan_dir(dir: &Path, config: &Config, found: &mut BTreeSet<PathBuf>) -> Result<(), GimError> {
    if is_ignored(dir, &config.ignore) {
        return Ok(());
    }

    let git_path = dir.join(".git");
    match fs::symlink_metadata(&git_path) {
        Ok(meta) => {
            if meta.is_dir() || meta.is_file() {
                // .git dir or worktree file: record repo and do not descend
                found.insert(dir.to_path_buf());
                return Ok(());
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
            eprintln!("gim: warning: cannot stat {}: {e}", git_path.display());
            return Ok(());
        }
        Err(e) => {
            return Err(GimError::Io(format!(
                "failed to stat {}: {e}",
                git_path.display()
            )));
        }
    }

    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
            eprintln!(
                "gim: warning: permission denied, skipping: {}",
                dir.display()
            );
            return Ok(());
        }
        Err(e) => {
            return Err(GimError::Io(format!(
                "failed to read dir {}: {e}",
                dir.display()
            )));
        }
    };

    for entry in entries {
        let entry = match entry {
            Ok(e) => e,
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => continue,
            Err(e) => {
                return Err(GimError::Io(format!(
                    "failed to read entry in {}: {e}",
                    dir.display()
                )));
            }
        };
        let path = entry.path();
        let name = match entry.file_name().into_string() {
            Ok(n) => n,
            Err(_) => continue,
        };
        if name == ".git" {
            continue;
        }

        let meta = match fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => continue,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue, // broken link race
            Err(e) => {
                return Err(GimError::Io(format!(
                    "failed to stat {}: {e}",
                    path.display()
                )));
            }
        };

        let ft = meta.file_type();
        if ft.is_symlink() {
            // avoid following broken/recursive symlinks; only descend into real dirs
            continue;
        }
        if !ft.is_dir() {
            continue;
        }
        if config.ignore_dirs.iter().any(|d| d == &name) {
            continue;
        }
        if is_ignored(&path, &config.ignore) {
            continue;
        }
        scan_dir(&path, config, found)?;
    }

    Ok(())
}

fn is_ignored(path: &Path, ignore: &[PathBuf]) -> bool {
    ignore.iter().any(|p| p == path)
}

pub fn write_cache(path: &Path, repos: &[PathBuf]) -> Result<(), GimError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| GimError::Io(format!("failed to create {}: {e}", parent.display())))?;
    }
    let mut content = String::new();
    for repo in repos {
        content.push_str(&repo.to_string_lossy());
        content.push('\n');
    }
    fs::write(path, content)
        .map_err(|e| GimError::Io(format!("failed to write {}: {e}", path.display())))
}

pub fn read_cache(path: &Path) -> Result<Vec<PathBuf>, GimError> {
    let content = fs::read_to_string(path).map_err(|e| {
        if e.kind() == io::ErrorKind::NotFound {
            GimError::Io(format!(
                "cache not found at {} (run `gim scan` first)",
                path.display()
            ))
        } else {
            GimError::Io(format!("failed to read {}: {e}", path.display()))
        }
    })?;
    let mut repos = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        repos.push(PathBuf::from(trimmed));
    }
    repos.sort();
    repos.dedup();
    Ok(repos)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use std::os::unix::fs as unix_fs;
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

    fn cfg_for_root(root: &Path) -> Config {
        Config {
            roots: vec![root.to_path_buf()],
            repos: Vec::new(),
            user_names: Vec::new(),
            ignore: Vec::new(),
            ignore_dirs: crate::config::default_ignore_dirs(),
            timeout_secs: 15,
            jobs: 8,
        }
    }

    #[test]
    fn test_scanner_finds_valid_repos_and_skips_ignored() {
        let tmp = TempDir::new("scan");
        let root = tmp.path().join("root");
        fs::create_dir_all(root.join("repo_normal/.git")).unwrap();
        fs::create_dir_all(root.join("repo_normal/nested_repo/.git")).unwrap();
        fs::create_dir_all(root.join("repo_worktree")).unwrap();
        fs::write(root.join("repo_worktree/.git"), "gitdir: /some/path\n").unwrap();
        fs::create_dir_all(root.join("node_modules/some_pkg/.git")).unwrap();
        fs::create_dir_all(root.join("ignored_repo/.git")).unwrap();
        unix_fs::symlink("/nonexistent/path/12345", root.join("broken_link")).unwrap();

        let mut cfg = cfg_for_root(&root);
        cfg.ignore.push(root.join("ignored_repo"));

        let repos = scan_roots(&cfg).unwrap();
        assert_eq!(
            repos,
            vec![root.join("repo_normal"), root.join("repo_worktree")]
        );
    }

    #[test]
    fn test_scanner_includes_explicit_repos() {
        let tmp = TempDir::new("explicit");
        let root = tmp.path().join("root");
        let explicit = tmp.path().join("explicit_repo");
        let plain = tmp.path().join("plain_dir");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(explicit.join(".git")).unwrap();
        fs::create_dir_all(&plain).unwrap();

        let mut cfg = cfg_for_root(&root);
        cfg.repos.push(explicit.clone());
        cfg.repos.push(plain.clone());
        let repos = scan_roots(&cfg).unwrap();
        assert_eq!(repos, vec![explicit]);
    }

    #[test]
    fn test_scanner_cache_write_and_read() {
        let tmp = TempDir::new("cache");
        let cache = tmp.path().join("repos");
        let mut repos = vec![
            PathBuf::from("/b/repo"),
            PathBuf::from("/a/repo"),
            PathBuf::from("/b/repo"),
        ];
        repos.sort();
        repos.dedup();
        write_cache(&cache, &repos).unwrap();
        let read_back = read_cache(&cache).unwrap();
        assert_eq!(
            read_back,
            vec![PathBuf::from("/a/repo"), PathBuf::from("/b/repo")]
        );
    }

    #[test]
    fn test_scanner_missing_root_does_not_panic() {
        let cfg = Config {
            roots: vec![PathBuf::from("/tmp/definitely_missing_gim_dir")],
            repos: Vec::new(),
            user_names: Vec::new(),
            ignore: Vec::new(),
            ignore_dirs: crate::config::default_ignore_dirs(),
            timeout_secs: 15,
            jobs: 8,
        };
        let repos = scan_roots(&cfg).unwrap();
        assert!(repos.is_empty());
    }
}
