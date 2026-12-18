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

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Group {
    Clean,
    Dirty,
    Foreign,
}

#[derive(Debug)]
struct Line {
    group: Group,
    name: String,
    rest: String,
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
    let lines: Vec<Line> = reports
        .iter()
        .filter(|r| opts.all || r.is_problem())
        .map(|r| {
            let group = if r.foreign {
                Group::Foreign
            } else if r.is_problem() {
                Group::Dirty
            } else {
                Group::Clean
            };
            let (name, rest) = format_report_line(r, home.as_deref(), color);
            Line { group, name, rest }
        })
        .collect();
    print_lines(&lines, out)?;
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
    let lines: Vec<Line> = reports
        .iter()
        .filter(|r| opts.all || !r.is_up_to_date())
        .map(|r| {
            let group = if r.foreign {
                Group::Foreign
            } else if r.is_problem() {
                Group::Dirty
            } else {
                Group::Clean
            };
            let (name, rest) = format_pull_line(r, home.as_deref(), color);
            Line { group, name, rest }
        })
        .collect();
    print_lines(&lines, out)?;
    Ok(problem_count)
}

fn print_lines(lines: &[Line], out: &mut dyn Write) -> io::Result<()> {
    let mut sorted: Vec<&Line> = lines.iter().collect();
    sorted.sort_by(|a, b| a.group.cmp(&b.group).then_with(|| a.name.cmp(&b.name)));

    let width = lines.iter().map(|l| l.name.len()).max().unwrap_or(0);
    let mut current: Option<Group> = None;
    for line in sorted {
        if current.is_some_and(|g| g != line.group) {
            writeln!(out)?;
        }
        current = Some(line.group);
        writeln!(out, "{:<width$} {}", line.name, line.rest)?;
    }
    Ok(())
}

fn use_color() -> bool {
    if env::var_os("NO_COLOR").is_some() {
        return false;
    }
    io::stdout().is_terminal()
}

/// Returns the repository name and the rest of the status line separately,
/// so the name can be padded to a common width.
fn format_report_line(report: &RepoReport, home: Option<&Path>, color: bool) -> (String, String) {
    let name = display_name(&report.path);
    let path = display_path(&report.path, home);
    let rest = match &report.state {
        CheckState::Missing => {
            let badge = paint("missing", "31", color);
            format!("[{badge}]")
        }
        CheckState::Error(msg) => {
            let badge = paint("error", "31", color);
            format!("[{badge}] {msg}")
        }
        CheckState::Timeout(msg) => {
            let badge = paint("timeout", "31", color);
            format!("[{badge}] {msg}")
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
            format!("({branch}) {}", badges.join(" "))
        }
    };
    let rest = with_foreign_badge(rest, report.foreign, color);
    (name, format!("{path} {rest}"))
}

fn format_pull_line(report: &PullReport, home: Option<&Path>, color: bool) -> (String, String) {
    let name = display_name(&report.path);
    let path = display_path(&report.path, home);
    let rest = match &report.state {
        PullState::Updated { commits } => {
            format!("[{}]", paint(&format!("updated (+{commits})"), "32", color))
        }
        PullState::UpToDate => format!("[{}]", paint("up-to-date", "32", color)),
        PullState::Skipped(reason) => {
            format!("[{}]", paint(&format!("skipped: {reason}"), "33", color))
        }
        PullState::Diverged => format!("[{}]", paint("diverged", "31", color)),
        PullState::Timeout(msg) => format!("[{}] {msg}", paint("timeout", "31", color)),
        PullState::AuthNetwork(msg) => {
            format!("[{}] {msg}", paint("auth/network error", "31", color))
        }
        PullState::Missing => format!("[{}]", paint("missing", "31", color)),
        PullState::Error(msg) => format!("[{}] {msg}", paint("error", "31", color)),
    };
    let rest = with_foreign_badge(rest, report.foreign, color);
    (name, format!("{path} {rest}"))
}

fn display_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::{Branch, RepoStatus};
    use crate::runner::CheckState;
    use std::path::PathBuf;

    fn report(path: &str, branch: &str, dirty: bool, foreign: bool) -> RepoReport {
        let status = RepoStatus {
            branch: Branch::Named(branch.to_string()),
            has_upstream: true,
            ahead: 0,
            behind: 0,
            staged: 0,
            unstaged: if dirty { 1 } else { 0 },
            untracked: 0,
            conflicts: 0,
            stash_count: 0,
        };
        RepoReport {
            path: PathBuf::from(path),
            state: CheckState::Status(status),
            foreign,
        }
    }

    #[test]
    fn test_aligned_sorted_and_grouped_output() {
        let reports = vec![
            report("/home/u/Git/zzz", "main", true, false),
            report("/home/u/Git/a", "main", false, false),
            report("/home/u/Git/really_long_name", "main", false, false),
            report("/home/u/Git/foreign_one", "main", true, true),
            report("/home/u/Git/foreign_two", "main", true, true),
        ];
        let mut buf = Vec::new();
        print_reports(
            &reports,
            OutputOptions {
                all: true,
                ..Default::default()
            },
            &mut buf,
        )
        .unwrap();
        let text = String::from_utf8(buf).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 7); // 5 repos + 2 blank separators
        assert!(lines[0].starts_with("a                "), "{lines:?}");
        assert!(lines[1].starts_with("really_long_name "), "{lines:?}");
        assert!(lines[2].is_empty());
        assert!(lines[3].starts_with("zzz              "), "{lines:?}");
        assert!(lines[4].is_empty());
        assert!(lines[5].starts_with("foreign_one      "), "{lines:?}");
        assert!(lines[6].starts_with("foreign_two      "), "{lines:?}");
        assert!(lines[5].contains("foreign"), "{lines:?}");
    }
}
