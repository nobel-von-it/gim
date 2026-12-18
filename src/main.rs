mod config;
mod git;
mod output;
mod runner;
mod scanner;

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

#[derive(Debug)]
pub enum GimError {
    Config(String),
    Io(String),
    Args(String),
    Git(String),
    Timeout(String),
}

impl std::fmt::Display for GimError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GimError::Config(msg) => write!(f, "config error: {msg}"),
            GimError::Io(msg) => write!(f, "io error: {msg}"),
            GimError::Args(msg) => write!(f, "argument error: {msg}"),
            GimError::Git(msg) => write!(f, "git error: {msg}"),
            GimError::Timeout(msg) => write!(f, "timeout: {msg}"),
        }
    }
}

impl std::error::Error for GimError {}

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(err) => {
            eprintln!("gim: {err}");
            ExitCode::from(2)
        }
    }
}

fn run() -> Result<ExitCode, GimError> {
    let mut args = env::args().skip(1);
    let Some(first) = args.next() else {
        return cmd_check(Vec::new());
    };

    match first.as_str() {
        "scan" => {
            if args.next().is_some() {
                return Err(GimError::Args("usage: gim scan".to_string()));
            }
            cmd_scan()?;
            Ok(ExitCode::from(0))
        }
        "ignore" => {
            let path = args
                .next()
                .ok_or_else(|| GimError::Args("usage: gim ignore <path>".to_string()))?;
            if args.next().is_some() {
                return Err(GimError::Args("usage: gim ignore <path>".to_string()));
            }
            cmd_ignore(PathBuf::from(path))?;
            Ok(ExitCode::from(0))
        }
        "add" => {
            let path = args
                .next()
                .ok_or_else(|| GimError::Args("usage: gim add <path>".to_string()))?;
            if args.next().is_some() {
                return Err(GimError::Args("usage: gim add <path>".to_string()));
            }
            cmd_add(PathBuf::from(path))?;
            Ok(ExitCode::from(0))
        }
        "users" => {
            let rest: Vec<String> = args.collect();
            cmd_users(&rest)?;
            Ok(ExitCode::from(0))
        }
        "init" => {
            let roots: Vec<PathBuf> = args.map(PathBuf::from).collect();
            if roots.is_empty() {
                return Err(GimError::Args(
                    "usage: gim init <root> [root...]".to_string(),
                ));
            }
            cmd_init(&roots)
        }
        "check" => {
            let rest: Vec<String> = args.collect();
            cmd_check(rest)
        }
        "pull" => {
            let rest: Vec<String> = args.collect();
            cmd_pull(rest)
        }
        "info" => {
            let rest: Vec<String> = args.collect();
            cmd_info(&rest)
        }
        "help" | "-h" | "--help" => {
            print_help();
            Ok(ExitCode::from(0))
        }
        "-V" | "--version" => {
            println!("gim {}", env!("CARGO_PKG_VERSION"));
            Ok(ExitCode::from(0))
        }
        s if s.starts_with('-') => {
            // default command is check; treat flags as check flags
            let mut rest = vec![s.to_string()];
            rest.extend(args);
            cmd_check(rest)
        }
        other => Err(GimError::Args(format!("unknown command: {other}"))),
    }
}

fn cmd_init(roots: &[PathBuf]) -> Result<ExitCode, GimError> {
    let normalized: Vec<PathBuf> = roots
        .iter()
        .map(|root| config::normalize_input_path(root))
        .collect::<Result<_, _>>()?;
    let config_path = config::default_config_path()?;
    let home = config::home_dir()?;
    let user_names = git::global_user_name(&home);
    config::init_config(&config_path, &normalized, &user_names)?;
    println!("created {}", config_path.display());
    println!(
        "roots: {}",
        normalized
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join(", ")
    );
    Ok(ExitCode::from(0))
}

fn cmd_scan() -> Result<(), GimError> {
    let config_path = config::default_config_path()?;
    let config = config::load_config(&config_path)?;
    let repos = scanner::scan_roots(&config)?;
    let cache_path = config::default_cache_path()?;
    scanner::write_cache(&cache_path, &repos)?;
    for repo in repos {
        println!("{}", repo.display());
    }
    Ok(())
}

fn cmd_ignore(path: PathBuf) -> Result<(), GimError> {
    let config_path = config::default_config_path()?;
    let mut config = config::load_config(&config_path)?;
    let normalized = config::normalize_input_path(&path)?;
    let mut changed = false;
    if !config.ignore.iter().any(|p| p == &normalized) {
        config.ignore.push(normalized.clone());
        config.ignore.sort();
        config.ignore.dedup();
        changed = true;
    }
    if config.repos.iter().any(|p| p == &normalized) {
        config.repos.retain(|p| p != &normalized);
        changed = true;
    }
    if changed {
        config::save_config(&config_path, &config)?;
    }

    let cache_path = config::default_cache_path()?;
    if cache_path.exists() {
        let mut cached = scanner::read_cache(&cache_path)?;
        cached.retain(|p| p != &normalized);
        scanner::write_cache(&cache_path, &cached)?;
    }
    println!("ignored {}", normalized.display());
    Ok(())
}

fn cmd_add(path: PathBuf) -> Result<(), GimError> {
    let config_path = config::default_config_path()?;
    let mut config = config::load_config(&config_path)?;
    let repo = config::normalize_input_path(&path)?;
    if !scanner::is_git_repo(&repo) {
        return Err(GimError::Config(format!(
            "not a git repository: {}",
            repo.display()
        )));
    }

    if !config.repos.iter().any(|p| p == &repo) {
        config.repos.push(repo.clone());
        config.repos.sort();
        config.repos.dedup();
        config::save_config(&config_path, &config)?;
    }

    let cache_path = config::default_cache_path()?;
    let mut cached = if cache_path.exists() {
        scanner::read_cache(&cache_path)?
    } else {
        Vec::new()
    };
    if !cached.iter().any(|p| p == &repo) {
        cached.push(repo.clone());
        cached.sort();
        cached.dedup();
        scanner::write_cache(&cache_path, &cached)?;
    }

    println!("added {}", repo.display());
    Ok(())
}

fn cmd_users(args: &[String]) -> Result<(), GimError> {
    let config_path = config::default_config_path()?;
    let mut config = config::load_config(&config_path)?;

    if args.is_empty() || args[0] == "list" {
        if args.len() > 1 {
            return Err(GimError::Args("usage: gim users [list]".to_string()));
        }
        print_user_names(&config.user_names);
        return Ok(());
    }

    let action = args[0].as_str();
    if action != "add" && action != "remove" {
        return Err(GimError::Args(
            "usage: gim users add|remove <name> [name...]".to_string(),
        ));
    }
    if args.len() < 2 {
        return Err(GimError::Args(
            "usage: gim users add|remove <name> [name...]".to_string(),
        ));
    }

    let mut changed = false;
    for raw in &args[1..] {
        let name = raw.trim();
        if name.is_empty() {
            return Err(GimError::Args("user name must not be empty".to_string()));
        }
        if action == "add" {
            if !config
                .user_names
                .iter()
                .any(|n| n.eq_ignore_ascii_case(name))
            {
                config.user_names.push(name.to_string());
                changed = true;
            }
        } else {
            let before = config.user_names.len();
            config.user_names.retain(|n| !n.eq_ignore_ascii_case(name));
            changed |= config.user_names.len() != before;
        }
    }
    config.user_names.sort();
    if changed {
        config::save_config(&config_path, &config)?;
    }
    print_user_names(&config.user_names);
    Ok(())
}

fn print_user_names(names: &[String]) {
    if names.is_empty() {
        println!("(none)");
    } else {
        println!("{}", names.join(", "));
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct CheckOptions {
    output: output::OutputOptions,
    fetch: bool,
}

fn cmd_check(args: Vec<String>) -> Result<ExitCode, GimError> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print_help();
        return Ok(ExitCode::from(0));
    }
    let opts = parse_check_args(&args)?;
    let config_path = config::default_config_path()?;
    let config = config::load_config(&config_path)?;
    let cache_path = config::default_cache_path()?;
    let repos = scanner::read_cache(&cache_path)?;
    let reports = runner::run_check(
        &repos,
        config.jobs,
        opts.fetch,
        Duration::from_secs(config.timeout_secs),
        &config.user_names,
        opts.output.all,
    );
    let mut stdout = std::io::stdout();
    let problem_count = output::print_reports(&reports, opts.output, &mut stdout)
        .map_err(|e| GimError::Io(format!("failed to write output: {e}")))?;
    if problem_count == 0 {
        Ok(ExitCode::from(0))
    } else {
        Ok(ExitCode::from(1))
    }
}

fn cmd_info(args: &[String]) -> Result<ExitCode, GimError> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print_help();
        return Ok(ExitCode::from(0));
    }

    let mut fetch = false;
    let mut names = Vec::new();
    for arg in args {
        match arg.as_str() {
            "-f" | "--fetch" => fetch = true,
            _ if arg.starts_with('-') => {
                return Err(GimError::Args(format!("unknown flag for info: {arg}")));
            }
            _ => names.push(arg.clone()),
        }
    }
    if names.len() != 1 {
        return Err(GimError::Args(
            "usage: gim info [--fetch] <name>".to_string(),
        ));
    }
    let name = &names[0];

    let config_path = config::default_config_path()?;
    let config = config::load_config(&config_path)?;
    let cache_path = config::default_cache_path()?;
    let repos = scanner::read_cache(&cache_path)?;
    let matches: Vec<&PathBuf> = repos
        .iter()
        .filter(|path| path.file_name().and_then(|n| n.to_str()) == Some(name.as_str()))
        .collect();

    if matches.is_empty() {
        return Err(GimError::Args(format!(
            "repository not found: {name} (run `gim scan` to refresh the cache)"
        )));
    }
    if matches.len() > 1 {
        let paths = matches
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join(", ");
        return Err(GimError::Args(format!(
            "ambiguous repository name: {name}; matches: {paths}"
        )));
    }

    let path = matches[0].clone();
    let reports = runner::run_check(
        std::slice::from_ref(&path),
        1,
        fetch,
        Duration::from_secs(config.timeout_secs),
        &config.user_names,
        true,
    );
    let report = reports
        .into_iter()
        .next()
        .ok_or_else(|| GimError::Git("no report produced for repository".to_string()))?;

    let remotes = if path.exists() {
        git::remotes(&path)?
    } else {
        Vec::new()
    };
    let head = if path.exists() {
        git::rev_parse_head(&path).ok()
    } else {
        None
    };

    let mut stdout = std::io::stdout();
    output::print_info(
        &report,
        head.as_deref(),
        &remotes,
        &config.user_names,
        &mut stdout,
    )
    .map_err(|e| GimError::Io(format!("failed to write output: {e}")))?;

    if report.is_problem() {
        Ok(ExitCode::from(1))
    } else {
        Ok(ExitCode::from(0))
    }
}

fn cmd_pull(args: Vec<String>) -> Result<ExitCode, GimError> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print_help();
        return Ok(ExitCode::from(0));
    }
    let opts = parse_pull_args(&args)?;
    let config_path = config::default_config_path()?;
    let config = config::load_config(&config_path)?;
    let cache_path = config::default_cache_path()?;
    let repos = scanner::read_cache(&cache_path)?;
    let reports = runner::run_pull(&repos, &config, opts.all);
    let mut stdout = std::io::stdout();
    let problem_count = output::print_pull_reports(&reports, opts, &mut stdout)
        .map_err(|e| GimError::Io(format!("failed to write output: {e}")))?;
    if problem_count == 0 {
        Ok(ExitCode::from(0))
    } else {
        Ok(ExitCode::from(1))
    }
}

fn parse_check_args(args: &[String]) -> Result<CheckOptions, GimError> {
    let mut opts = CheckOptions::default();
    for arg in args {
        match arg.as_str() {
            "-a" | "--all" => opts.output.all = true,
            "-q" | "--quiet" => opts.output.quiet = true,
            "--short" => opts.output.short = true,
            "--paths" => opts.output.paths = true,
            "-f" | "--fetch" => opts.fetch = true,
            "-h" | "--help" => {
                // handled in cmd_check
            }
            _ => return Err(GimError::Args(format!("unknown flag for check: {arg}"))),
        }
    }
    let mode_count = [opts.output.quiet, opts.output.short, opts.output.paths]
        .iter()
        .filter(|&&v| v)
        .count();
    if mode_count > 1 {
        return Err(GimError::Args(
            "flags --quiet, --short and --paths are mutually exclusive".to_string(),
        ));
    }
    Ok(opts)
}

fn parse_pull_args(args: &[String]) -> Result<output::OutputOptions, GimError> {
    let mut opts = output::OutputOptions::default();
    for arg in args {
        match arg.as_str() {
            "-a" | "--all" => opts.all = true,
            "-q" | "--quiet" => opts.quiet = true,
            "--short" => opts.short = true,
            "--paths" => opts.paths = true,
            "-h" | "--help" => {}
            _ => return Err(GimError::Args(format!("unknown flag for pull: {arg}"))),
        }
    }
    let mode_count = [opts.quiet, opts.short, opts.paths]
        .iter()
        .filter(|&&v| v)
        .count();
    if mode_count > 1 {
        return Err(GimError::Args(
            "flags --quiet, --short and --paths are mutually exclusive".to_string(),
        ));
    }
    Ok(opts)
}

fn print_help() {
    println!("gim - git repository radar\n");
    println!("Usage:");
    println!("  gim                 Check cached repos (default)");
    println!("  gim check [options] Check cached repos");
    println!("  gim info [options] <name>  Show full state of one cached repo");
    println!("  gim pull [options]  Safely pull clean repos (ff-only)");
    println!("  gim init <root>...  Create config with existing root directories");
    println!("  gim scan            Scan roots from config and update cache");
    println!("  gim add <path>      Add an existing git repo to config and cache");
    println!("  gim users [list]    Show owner names used by the default filter");
    println!("  gim users add|remove <name>...  Edit owner names");
    println!("  gim ignore <path>   Add path to config ignore and remove from cache");
    println!("  gim help            Show help");
    println!();
    println!("Check options:");
    println!("  -a, --all           Show clean and foreign repos too");
    println!("  -f, --fetch         Fetch remotes before status (network)");
    println!("  -q, --quiet         No output, exit code only (0=clean, 1=problems)");
    println!("      --short         Print only problem count");
    println!("      --paths         Print only absolute paths of problem repos");
    println!();
    println!("Info options:");
    println!("  -f, --fetch         Fetch remotes before showing status");
    println!();
    println!("Pull options:");
    println!("  -a, --all           Include up-to-date and foreign repos");
    println!("  -q, --quiet         No output, exit code only");
    println!("      --short         Print only problem count");
    println!("      --paths         Print only absolute paths of problem repos");
}
