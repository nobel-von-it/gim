use crate::GimError;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub roots: Vec<PathBuf>,
    pub ignore: Vec<PathBuf>,
    pub ignore_dirs: Vec<String>,
    pub timeout_secs: u64,
    pub jobs: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            roots: Vec::new(),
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
    let mut config = Config::default();
    let mut seen_roots = false;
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
                config.roots = parse_string_array(value, line_no + 1)?
                    .into_iter()
                    .map(|s| expand_tilde(&s, home))
                    .collect();
                seen_roots = true;
            }
            "ignore" => {
                config.ignore = parse_string_array(value, line_no + 1)?
                    .into_iter()
                    .map(|s| expand_tilde(&s, home))
                    .collect();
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

pub fn normalize_input_path(path: &Path) -> Result<PathBuf, GimError> {
    let home = home_dir()?;
    let as_str = path.to_string_lossy();
    let expanded = expand_tilde(&as_str, &home);
    if expanded.is_absolute() {
        Ok(expanded)
    } else {
        let cwd = env::current_dir()
            .map_err(|e| GimError::Io(format!("failed to get current dir: {e}")))?;
        Ok(cwd.join(expanded))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_valid_config() {
        let home = PathBuf::from("/home/test");
        let input = r#"
# comment
roots = ["~/code", "/tmp/work"]
ignore = ["/tmp/work/old"]
ignore_dirs = [".cache", "target"]
timeout_secs = 20
jobs = 4
"#;
        let cfg = parse_config(input, &home).unwrap();
        assert_eq!(
            cfg.roots,
            vec![PathBuf::from("/home/test/code"), PathBuf::from("/tmp/work")]
        );
        assert_eq!(cfg.ignore, vec![PathBuf::from("/tmp/work/old")]);
        assert_eq!(
            cfg.ignore_dirs,
            vec![".cache".to_string(), "target".to_string()]
        );
        assert_eq!(cfg.timeout_secs, 20);
        assert_eq!(cfg.jobs, 4);
    }

    #[test]
    fn test_parse_minimal_config_defaults() {
        let home = PathBuf::from("/home/test");
        let input = "roots = [\"/tmp/code\"]\n";
        let cfg = parse_config(input, &home).unwrap();
        assert_eq!(cfg.roots, vec![PathBuf::from("/tmp/code")]);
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
        let home = PathBuf::from("/home/test");
        let bad1 = "roots = [\"/tmp/code\"";
        let err1 = parse_config(bad1, &home).unwrap_err();
        match err1 {
            GimError::Config(_) => {}
            other => panic!("expected Config error, got {other:?}"),
        }

        let bad2 = "roots = [\"/tmp/code\"]\ntimeout_secs = \"abc\"\n";
        let err2 = parse_config(bad2, &home).unwrap_err();
        match err2 {
            GimError::Config(_) => {}
            other => panic!("expected Config error, got {other:?}"),
        }
    }
}

pub fn init_config(path: &Path, roots: &[PathBuf]) -> Result<(), GimError> {
    if path.exists() {
        return Err(GimError::Config(format!(
            "config already exists at {}",
            path.display()
        )));
    }
    let config = Config {
        roots: roots.to_vec(),
        ..Config::default()
    };
    save_config(path, &config)
}
