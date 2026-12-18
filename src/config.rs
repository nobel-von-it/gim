use crate::GimError;
use crate::git;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub roots: Vec<PathBuf>,
    pub repos: Vec<PathBuf>,
    pub user_names: Vec<String>,
    pub ignore: Vec<PathBuf>,
    pub ignore_dirs: Vec<String>,
    pub timeout_secs: u64,
    pub jobs: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            roots: Vec::new(),
            repos: Vec::new(),
            user_names: Vec::new(),
            ignore: Vec::new(),
            ignore_dirs: default_ignore_dirs(),
            timeout_secs: 15,
            jobs: 8,
        }
    }
}

pub fn default_ignore_dirs() -> Vec<String> {
    vec![
        ".cache".to_string(),
        "node_modules".to_string(),
        "target".to_string(),
        ".local".to_string(),
    ]
}

pub fn default_config_path() -> Result<PathBuf, GimError> {
    let base = if let Some(xdg) = env::var_os("XDG_CONFIG_HOME") {
        PathBuf::from(xdg)
    } else {
        home_dir()?.join(".config")
    };
    Ok(base.join("gim").join("config.toml"))
}

pub fn default_cache_path() -> Result<PathBuf, GimError> {
    let base = if let Some(xdg) = env::var_os("XDG_CACHE_HOME") {
        PathBuf::from(xdg)
    } else {
        home_dir()?.join(".cache")
    };
    Ok(base.join("gim").join("repos"))
}

pub fn home_dir() -> Result<PathBuf, GimError> {
    env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| GimError::Config("HOME is not set".to_string()))
}

pub fn load_config(path: &Path) -> Result<Config, GimError> {
    let content = fs::read_to_string(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            GimError::Config(format!(
                "config not found at {}; run `gim init /path/to/code` or create it with roots = [\"/path/to/code\"]",
                path.display()
            ))
        } else {
            GimError::Io(format!("failed to read {}: {e}", path.display()))
        }
    })?;
    let home = home_dir()?;
    parse_config(&content, &home)
}

pub fn save_config(path: &Path, config: &Config) -> Result<(), GimError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| GimError::Io(format!("failed to create {}: {e}", parent.display())))?;
    }
    let mut out = String::new();
    out.push_str(&format!("roots = {}\n", toml_array_paths(&config.roots)));
    out.push_str(&format!("repos = {}\n", toml_array_paths(&config.repos)));
    out.push_str(&format!(
        "user_names = {}\n",
        toml_array_strings(&config.user_names)
    ));
    out.push_str(&format!("ignore = {}\n", toml_array_paths(&config.ignore)));
    out.push_str(&format!(
        "ignore_dirs = {}\n",
        toml_array_strings(&config.ignore_dirs)
    ));
    out.push_str(&format!("timeout_secs = {}\n", config.timeout_secs));
    out.push_str(&format!("jobs = {}\n", config.jobs));
    fs::write(path, out)
        .map_err(|e| GimError::Io(format!("failed to write {}: {e}", path.display())))
}

fn toml_array_paths(items: &[PathBuf]) -> String {
    let inner = items
        .iter()
        .map(|p| toml_string(&p.to_string_lossy()))
        .collect::<Vec<_>>()
        .join(", ");
    format!("[{inner}]")
}

fn toml_array_strings(items: &[String]) -> String {
    let inner = items
        .iter()
        .map(|s| toml_string(s))
        .collect::<Vec<_>>()
        .join(", ");
    format!("[{inner}]")
}

fn toml_string(s: &str) -> String {
    let mut out = String::from("\"");
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
}

pub fn parse_config(content: &str, home: &Path) -> Result<Config, GimError> {
    // Existing configs get the owner filter seeded from global git config.
    let mut config = Config {
        user_names: git::global_user_name(home),
        ..Config::default()
    };
    let mut seen_roots = false;
    let mut seen_repos = false;
    let mut seen_user_names = false;
    let mut seen_ignore = false;
    let mut seen_ignore_dirs = false;
    let mut seen_timeout = false;
    let mut seen_jobs = false;

    for (line_no, raw_line) in content.lines().enumerate() {
        let line = strip_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        let (key, value) = line.split_once('=').ok_or_else(|| {
            GimError::Config(format!("line {}: expected key = value", line_no + 1))
        })?;
        let key = key.trim();
        let value = value.trim();
        match key {
            "roots" => {
                let mut roots = Vec::new();
                for s in parse_string_array(value, line_no + 1)? {
                    let expanded = expand_tilde(&s, home);
                    let path =
                        absolute_path(&expanded).map_err(|e| add_line_context(e, line_no + 1))?;
                    validate_existing_dir(&path).map_err(|e| add_line_context(e, line_no + 1))?;
                    roots.push(path);
                }
                config.roots = roots;
                seen_roots = true;
            }
            "repos" => {
                let mut repos = Vec::new();
                for s in parse_string_array(value, line_no + 1)? {
                    let expanded = expand_tilde(&s, home);
                    let path =
                        absolute_path(&expanded).map_err(|e| add_line_context(e, line_no + 1))?;
                    validate_existing_dir(&path).map_err(|e| add_line_context(e, line_no + 1))?;
                    repos.push(path);
                }
                config.repos = repos;
                seen_repos = true;
            }
            "user_names" | "user-names" => {
                config.user_names = parse_string_array(value, line_no + 1)?
                    .into_iter()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                seen_user_names = true;
            }
            "ignore" => {
                let mut ignore = Vec::new();
                for s in parse_string_array(value, line_no + 1)? {
                    let expanded = expand_tilde(&s, home);
                    let path =
                        absolute_path(&expanded).map_err(|e| add_line_context(e, line_no + 1))?;
                    validate_existing_path(&path).map_err(|e| add_line_context(e, line_no + 1))?;
                    ignore.push(path);
                }
                config.ignore = ignore;
                seen_ignore = true;
            }
            "ignore_dirs" => {
                config.ignore_dirs = parse_string_array(value, line_no + 1)?;
                seen_ignore_dirs = true;
            }
            "timeout_secs" => {
                config.timeout_secs = parse_u64(value, line_no + 1)?;
                seen_timeout = true;
            }
            "jobs" => {
                let jobs = parse_u64(value, line_no + 1)?;
                config.jobs = usize::try_from(jobs).map_err(|_| {
                    GimError::Config(format!("line {}: jobs is too large", line_no + 1))
                })?;
                if config.jobs == 0 {
                    return Err(GimError::Config(format!(
                        "line {}: jobs must be > 0",
                        line_no + 1
                    )));
                }
                seen_jobs = true;
            }
            _ => {
                return Err(GimError::Config(format!(
                    "line {}: unknown key '{}'",
                    line_no + 1,
                    key
                )));
            }
        }
    }

    // defaults already applied; flags exist to keep structure explicit
    let _ = (
        seen_roots,
        seen_repos,
        seen_user_names,
        seen_ignore,
        seen_ignore_dirs,
        seen_timeout,
        seen_jobs,
    );
    if config.roots.is_empty() {
        return Err(GimError::Config("roots must not be empty".to_string()));
    }
    Ok(config)
}

fn add_line_context(err: GimError, line_no: usize) -> GimError {
    match err {
        GimError::Config(msg) => GimError::Config(format!("line {line_no}: {msg}")),
        GimError::Io(msg) => GimError::Io(format!("line {line_no}: {msg}")),
        other => other,
    }
}

fn strip_comment(line: &str) -> &str {
    let mut in_string = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
                continue;
            }
            match ch {
                '\\' => escaped = true,
                '"' => in_string = false,
                _ => {}
            }
        } else if ch == '"' {
            in_string = true;
        } else if ch == '#' {
            return &line[..idx];
        }
    }
    line
}

fn parse_string_array(value: &str, line_no: usize) -> Result<Vec<String>, GimError> {
    let trimmed = value.trim();
    if !trimmed.starts_with('[') || !trimmed.ends_with(']') {
        return Err(GimError::Config(format!(
            "line {line_no}: expected array like [\"...\"]"
        )));
    }
    let inner = &trimmed[1..trimmed.len() - 1];
    let mut items = Vec::new();
    let mut chars = inner.chars().peekable();
    loop {
        while let Some(&ch) = chars.peek() {
            if ch.is_whitespace() || ch == ',' {
                chars.next();
            } else {
                break;
            }
        }
        let Some(ch) = chars.next() else { break };
        if ch != '"' {
            return Err(GimError::Config(format!(
                "line {line_no}: expected string in array"
            )));
        }
        let mut s = String::new();
        let mut closed = false;
        while let Some(c) = chars.next() {
            match c {
                '\\' => {
                    let Some(esc) = chars.next() else {
                        return Err(GimError::Config(format!(
                            "line {line_no}: invalid escape in string"
                        )));
                    };
                    let decoded = match esc {
                        '"' => '"',
                        '\\' => '\\',
                        'n' => '\n',
                        't' => '\t',
                        _ => {
                            return Err(GimError::Config(format!(
                                "line {line_no}: unsupported escape \\{esc}"
                            )));
                        }
                    };
                    s.push(decoded);
                }
                '"' => {
                    closed = true;
                    break;
                }
                other => s.push(other),
            }
        }
        if !closed {
            return Err(GimError::Config(format!(
                "line {line_no}: unterminated string"
            )));
        }
        items.push(s);
        while let Some(&ch) = chars.peek() {
            if ch.is_whitespace() {
                chars.next();
            } else {
                break;
            }
        }
        match chars.peek().copied() {
            Some(',') => {
                chars.next();
            }
            Some(_) => {
                return Err(GimError::Config(format!(
                    "line {line_no}: expected comma between array items"
                )));
            }
            None => break,
        }
    }
    Ok(items)
}

fn parse_u64(value: &str, line_no: usize) -> Result<u64, GimError> {
    value
        .parse::<u64>()
        .map_err(|_| GimError::Config(format!("line {line_no}: expected integer")))
}

pub fn expand_tilde(s: &str, home: &Path) -> PathBuf {
    if s == "~" {
        return home.to_path_buf();
    }
    if let Some(rest) = s.strip_prefix("~/") {
        return home.join(rest);
    }
    PathBuf::from(s)
}

/// Checks that the path exists. Missing paths are configuration errors,
/// while other access failures are reported as I/O errors.
pub fn validate_existing_path(path: &Path) -> Result<(), GimError> {
    validate_path(path, false)
}

/// Same as [`validate_existing_path`], but also requires a directory
/// (roots must be traversable by the scanner).
pub fn validate_existing_dir(path: &Path) -> Result<(), GimError> {
    validate_path(path, true)
}

fn validate_path(path: &Path, require_dir: bool) -> Result<(), GimError> {
    match fs::metadata(path) {
        Ok(meta) => {
            if require_dir && !meta.is_dir() {
                return Err(GimError::Config(format!(
                    "path is not a directory: {}",
                    path.display()
                )));
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(GimError::Config(format!(
            "path does not exist: {}",
            path.display()
        ))),
        Err(e) => Err(GimError::Io(format!(
            "failed to access {}: {e}",
            path.display()
        ))),
    }
}

/// Makes a path absolute and resolves `.` / `..` lexically.
/// Does not touch the filesystem, so it works for paths that do not exist yet.
pub fn absolute_path(path: &Path) -> Result<PathBuf, GimError> {
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        let cwd = env::current_dir()
            .map_err(|e| GimError::Io(format!("failed to get current dir: {e}")))?;
        cwd.join(path)
    };
    Ok(normalize_components(&joined))
}

fn normalize_components(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut result = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                result.pop();
            }
            other => result.push(other.as_os_str()),
        }
    }
    result
}

pub fn normalize_input_path(path: &Path) -> Result<PathBuf, GimError> {
    let home = home_dir()?;
    let expanded = expand_tilde(&path.to_string_lossy(), &home);
    let normalized = absolute_path(&expanded)?;
    validate_existing_path(&normalized)?;
    Ok(normalized)
}

#[cfg(test)]
mod tests {
    use super::*;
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
                "gim_config_test_{prefix}_{}_{nanos}_{n}",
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

    fn config_string(roots: &[&Path], ignore: &[&Path]) -> String {
        let render = |paths: &[&Path]| {
            paths
                .iter()
                .map(|p| format!("\"{}\"", p.display()))
                .collect::<Vec<_>>()
                .join(", ")
        };
        format!(
            "roots = [{}]\nignore = [{}]\n",
            render(roots),
            render(ignore)
        )
    }

    #[test]
    fn test_parse_valid_config() {
        let tmp = TempDir::new("valid");
        let home = tmp.path().join("home");
        let code = home.join("code");
        let work = tmp.path().join("work");
        let old = work.join("old");
        fs::create_dir_all(&code).unwrap();
        fs::create_dir_all(&old).unwrap();

        let input = format!(
            "# comment\nroots = [\"~/code\", \"{}\"]\nignore = [\"{}\"]\nignore_dirs = [\".cache\", \"target\"]\ntimeout_secs = 20\njobs = 4\n",
            work.display(),
            old.display()
        );
        let cfg = parse_config(&input, &home).unwrap();
        assert_eq!(cfg.roots, vec![code, work]);
        assert_eq!(cfg.ignore, vec![old]);
        assert_eq!(
            cfg.ignore_dirs,
            vec![".cache".to_string(), "target".to_string()]
        );
        assert_eq!(cfg.timeout_secs, 20);
        assert_eq!(cfg.jobs, 4);
    }

    #[test]
    fn test_parse_minimal_config_defaults() {
        let tmp = TempDir::new("minimal");
        let root = tmp.path().join("code");
        fs::create_dir_all(&root).unwrap();
        let input = format!("roots = [\"{}\"]\n", root.display());
        let cfg = parse_config(&input, tmp.path()).unwrap();
        assert_eq!(cfg.roots, vec![root]);
        assert!(cfg.ignore.is_empty());
        assert_eq!(
            cfg.ignore_dirs,
            vec![".cache", "node_modules", "target", ".local"]
        );
        assert_eq!(cfg.timeout_secs, 15);
        assert_eq!(cfg.jobs, 8);
    }

    #[test]
    fn test_parse_invalid_config_returns_err() {
        let tmp = TempDir::new("invalid");
        let root = tmp.path().join("code");
        fs::create_dir_all(&root).unwrap();
        let bad1 = format!("roots = [\"{}\"\n", root.display());
        let err1 = parse_config(&bad1, tmp.path()).unwrap_err();
        match err1 {
            GimError::Config(_) => {}
            other => panic!("expected Config error, got {other:?}"),
        }

        let bad2 = format!("roots = [\"{}\"]\ntimeout_secs = \"abc\"\n", root.display());
        let err2 = parse_config(&bad2, tmp.path()).unwrap_err();
        match err2 {
            GimError::Config(_) => {}
            other => panic!("expected Config error, got {other:?}"),
        }
    }

    #[test]
    fn test_parse_config_rejects_missing_root() {
        let tmp = TempDir::new("missing_root");
        let root = tmp.path().join("nope");
        let input = config_string(&[&root], &[]);
        let err = parse_config(&input, tmp.path()).unwrap_err();
        assert!(matches!(err, GimError::Config(_)));
        let msg = err.to_string();
        assert!(msg.contains("line 1"), "{msg}");
        assert!(msg.contains("does not exist"), "{msg}");
        assert!(msg.contains(&root.display().to_string()), "{msg}");
    }

    #[test]
    fn test_parse_config_rejects_file_as_root() {
        let tmp = TempDir::new("file_root");
        let file = tmp.path().join("file.txt");
        fs::write(&file, "x").unwrap();
        let input = config_string(&[&file], &[]);
        let err = parse_config(&input, tmp.path()).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("not a directory"), "{msg}");
        assert!(msg.contains(&file.display().to_string()), "{msg}");
    }

    #[test]
    fn test_parse_config_rejects_missing_ignore() {
        let tmp = TempDir::new("missing_ignore");
        let root = tmp.path().join("code");
        let missing = tmp.path().join("gone");
        fs::create_dir_all(&root).unwrap();
        let input = config_string(&[&root], &[&missing]);
        let err = parse_config(&input, tmp.path()).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("line 2"), "{msg}");
        assert!(msg.contains("does not exist"), "{msg}");
        assert!(msg.contains(&missing.display().to_string()), "{msg}");
    }

    #[test]
    fn test_parse_config_repos() {
        let tmp = TempDir::new("repos");
        let root = tmp.path().join("root");
        let repo = tmp.path().join("repo");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&repo).unwrap();
        let input = format!(
            "roots = [\"{}\"]\nrepos = [\"{}\"]\n",
            root.display(),
            repo.display()
        );
        let cfg = parse_config(&input, tmp.path()).unwrap();
        assert_eq!(cfg.repos, vec![repo]);
    }

    #[test]
    fn test_parse_config_rejects_missing_repo() {
        let tmp = TempDir::new("missing_repo");
        let root = tmp.path().join("root");
        let missing = tmp.path().join("gone-repo");
        fs::create_dir_all(&root).unwrap();
        let input = format!(
            "roots = [\"{}\"]\nrepos = [\"{}\"]\n",
            root.display(),
            missing.display()
        );
        let err = parse_config(&input, tmp.path()).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("line 2"), "{msg}");
        assert!(msg.contains("does not exist"), "{msg}");
    }

    #[test]
    fn test_save_config_includes_repos() {
        let tmp = TempDir::new("save");
        let root = tmp.path().join("root");
        let repo = tmp.path().join("repo");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&repo).unwrap();
        let cfg = Config {
            roots: vec![root],
            repos: vec![repo.clone()],
            ..Config::default()
        };
        let path = tmp.path().join("config.toml");
        save_config(&path, &cfg).unwrap();
        let content = fs::read_to_string(&path).unwrap();
        assert!(content.contains(&format!("repos = [\"{}\"]", repo.display())));
        let parsed = parse_config(&content, tmp.path()).unwrap();
        assert_eq!(parsed.repos, vec![repo]);
    }

    #[test]
    fn test_parse_user_names_from_config() {
        let tmp = TempDir::new("users");
        let root = tmp.path().join("root");
        fs::create_dir_all(&root).unwrap();
        let input = format!(
            "roots = [\"{}\"]\nuser_names = [\"nobel-von-it\", \"nimirus\"]\n",
            root.display()
        );
        let cfg = parse_config(&input, tmp.path()).unwrap();
        assert_eq!(cfg.user_names, vec!["nobel-von-it", "nimirus"]);
    }

    #[test]
    fn test_parse_user_names_accepts_dashed_key() {
        let tmp = TempDir::new("users_dash");
        let root = tmp.path().join("root");
        fs::create_dir_all(&root).unwrap();
        let input = format!(
            "roots = [\"{}\"]\nuser-names = [\"nobel-von-it\"]\n",
            root.display()
        );
        let cfg = parse_config(&input, tmp.path()).unwrap();
        assert_eq!(cfg.user_names, vec!["nobel-von-it"]);
    }

    #[test]
    fn test_parse_user_names_defaults_from_global_git_config() {
        let tmp = TempDir::new("users_default");
        let root = tmp.path().join("root");
        fs::create_dir_all(&root).unwrap();
        fs::write(tmp.path().join(".gitconfig"), "[user]\n\tname = tester\n").unwrap();
        let input = format!("roots = [\"{}\"]\n", root.display());
        let cfg = parse_config(&input, tmp.path()).unwrap();
        assert_eq!(cfg.user_names, vec!["tester"]);
    }

    #[test]
    fn test_save_config_includes_user_names() {
        let tmp = TempDir::new("users_save");
        let root = tmp.path().join("root");
        fs::create_dir_all(&root).unwrap();
        let cfg = Config {
            roots: vec![root],
            user_names: vec!["nobel-von-it".to_string(), "nimirus".to_string()],
            ..Config::default()
        };
        let path = tmp.path().join("config.toml");
        save_config(&path, &cfg).unwrap();
        let content = fs::read_to_string(&path).unwrap();
        assert!(content.contains("user_names = [\"nobel-von-it\", \"nimirus\"]"));
        let parsed = parse_config(&content, tmp.path()).unwrap();
        assert_eq!(parsed.user_names, cfg.user_names);
    }

    #[test]
    fn test_normalize_components_resolves_parent_dirs() {
        assert_eq!(
            normalize_components(Path::new("/tmp/a/b/../c/./d")),
            PathBuf::from("/tmp/a/c/d")
        );
        assert_eq!(
            normalize_components(Path::new("/../tmp")),
            PathBuf::from("/tmp")
        );
        assert_eq!(
            absolute_path(Path::new("/tmp/a/../b")).unwrap(),
            PathBuf::from("/tmp/b")
        );
    }

    #[test]
    fn test_validate_existing_dir() {
        let tmp = TempDir::new("validate");
        validate_existing_dir(tmp.path()).unwrap();
        let err = validate_existing_dir(&tmp.path().join("missing")).unwrap_err();
        assert!(matches!(err, GimError::Config(_)));
    }

    #[test]
    fn test_init_config_rejects_missing_root() {
        let tmp = TempDir::new("init");
        let config_path = tmp.path().join("config.toml");
        let err = init_config(&config_path, &[tmp.path().join("missing")], &[]).unwrap_err();
        assert!(err.to_string().contains("does not exist"), "{err}");
        assert!(!config_path.exists());
    }
}

pub fn init_config(path: &Path, roots: &[PathBuf], user_names: &[String]) -> Result<(), GimError> {
    if path.exists() {
        return Err(GimError::Config(format!(
            "config already exists at {}",
            path.display()
        )));
    }
    for root in roots {
        validate_existing_dir(root)?;
    }
    let config = Config {
        roots: roots.to_vec(),
        user_names: user_names.to_vec(),
        ..Config::default()
    };
    save_config(path, &config)
}
