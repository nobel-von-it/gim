use crate::git::Branch;
use crate::runner::{CheckState, PullReport, PullState, RepoReport};
use std::env;
use std::io::{self, IsTerminal, Write};
use std::path::Path;

#[derive(Debug, Clone, Copy, Default)]
pub struct OutputOptions {
    pub all: bool,
    pub quiet: bool,
    pub short: bool,
    pub paths: bool,
}

pub fn print_reports(
    reports: &[RepoReport],
    opts: OutputOptions,
    out: &mut dyn Write,
) -> io::Result<usize> {
    let problem_count = reports.iter().filter(|r| r.is_problem()).count();

    if opts.quiet {
        return Ok(problem_count);
    }
    if opts.short {
        writeln!(out, "{problem_count}")?;
        return Ok(problem_count);
    }
    if opts.paths {
        for r in reports {
            if r.is_problem() {
                writeln!(out, "{}", r.path.display())?;
            }
        }
        return Ok(problem_count);
    }

    let color = use_color();
    let home = env::var_os("HOME").map(std::path::PathBuf::from);

    for r in reports {
        if !opts.all && !r.is_problem() {
            continue;
        }
        let line = with_foreign_badge(
            format_report_line(r, home.as_deref(), color),
            r.foreign,
            color,
        );
        writeln!(out, "{line}")?;
    }
    Ok(problem_count)
}

pub fn print_pull_reports(
    reports: &[PullReport],
    opts: OutputOptions,
    out: &mut dyn Write,
) -> io::Result<usize> {
    let problem_count = reports.iter().filter(|r| r.is_problem()).count();

    if opts.quiet {
        return Ok(problem_count);
    }
    if opts.short {
        writeln!(out, "{problem_count}")?;
        return Ok(problem_count);
    }
    if opts.paths {
        for r in reports {
            if r.is_problem() {
                writeln!(out, "{}", r.path.display())?;
            }
        }
        return Ok(problem_count);
    }

    let color = use_color();
    let home = env::var_os("HOME").map(std::path::PathBuf::from);

    for r in reports {
        if !opts.all && r.is_up_to_date() {
            continue;
        }
        let line = with_foreign_badge(
            format_pull_line(r, home.as_deref(), color),
            r.foreign,
            color,
        );
        writeln!(out, "{line}")?;
    }
    Ok(problem_count)
}

fn use_color() -> bool {
    if env::var_os("NO_COLOR").is_some() {
        return false;
    }
    io::stdout().is_terminal()
}

fn format_report_line(report: &RepoReport, home: Option<&Path>, color: bool) -> String {
    let path = display_path(&report.path, home);
    match &report.state {
        CheckState::Missing => {
            let badge = paint("missing", "31", color);
            format!("{path} [{badge}]")
        }
        CheckState::Error(msg) => {
            let badge = paint("error", "31", color);
            format!("{path} [{badge}] {msg}")
        }
        CheckState::Timeout(msg) => {
            let badge = paint("timeout", "31", color);
            format!("{path} [{badge}] {msg}")
        }
        CheckState::Status(status) => {
            let branch = match &status.branch {
                Branch::Named(name) => name.clone(),
                Branch::Detached => "HEAD".to_string(),
            };
            let mut badges: Vec<String> = Vec::new();
            if matches!(status.branch, Branch::Detached) {
                badges.push(paint("detached", "31", color));
            }
            if !status.has_upstream {
                badges.push(paint("no-upstream", "33", color));
            }
            if status.ahead > 0 {
                badges.push(paint(&format!("↑{}", status.ahead), "33", color));
            }
            if status.behind > 0 {
                badges.push(paint(&format!("↓{}", status.behind), "33", color));
            }
            if status.is_dirty() {
                badges.push(paint("dirty", "31", color));
            }
            if status.stash_count > 0 {
                badges.push(paint(&format!("stash:{}", status.stash_count), "35", color));
            }
            if badges.is_empty() {
                badges.push(paint("clean", "32", color));
            }
            format!("{path} ({branch}) {}", badges.join(" "))
        }
    }
}

fn format_pull_line(report: &PullReport, home: Option<&Path>, color: bool) -> String {
    let path = display_path(&report.path, home);
    match &report.state {
        PullState::Updated { commits } => {
            format!(
                "{path} [{}]",
                paint(&format!("updated (+{commits})"), "32", color)
            )
        }
        PullState::UpToDate => format!("{path} [{}]", paint("up-to-date", "32", color)),
        PullState::Skipped(reason) => {
            format!(
                "{path} [{}]",
                paint(&format!("skipped: {reason}"), "33", color)
            )
        }
        PullState::Diverged => format!("{path} [{}]", paint("diverged", "31", color)),
        PullState::Timeout(msg) => format!("{path} [{}] {}", paint("timeout", "31", color), msg),
        PullState::AuthNetwork(msg) => {
            format!(
                "{path} [{}] {}",
                paint("auth/network error", "31", color),
                msg
            )
        }
        PullState::Missing => format!("{path} [{}]", paint("missing", "31", color)),
        PullState::Error(msg) => format!("{path} [{}] {}", paint("error", "31", color), msg),
    }
}

fn display_path(path: &Path, home: Option<&Path>) -> String {
    if let Some(home) = home
        && let Ok(stripped) = path.strip_prefix(home)
    {
        if stripped.as_os_str().is_empty() {
            return "~".to_string();
        }
        return format!("~{}{}", std::path::MAIN_SEPARATOR, stripped.display());
    }
    path.display().to_string()
}

fn with_foreign_badge(line: String, foreign: bool, color: bool) -> String {
    if foreign {
        format!("{line} [{}]", paint("foreign", "36", color))
    } else {
        line
    }
}

fn paint(text: &str, code: &str, color: bool) -> String {
    if color {
        format!("\x1b[{code}m{text}\x1b[0m")
    } else {
        text.to_string()
    }
}
