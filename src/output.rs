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

#[derive(Debug, Clone)]
struct Line {
    group: Group,
    name: String,
    path: String,
    rest: String,
}

#[derive(Debug, Clone, Copy)]
struct Fit {
    badges: usize,
    branch: usize,
    name: bool,
}

const FULL_BADGES: usize = 2;
const SHORT_BADGES: usize = 1;

fn badge(full: &'static str, short: &'static str, fit: Fit) -> &'static str {
    if fit.badges == FULL_BADGES {
        full
    } else {
        short
    }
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
    let width = terminal_width();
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
            let (name, path, rest) = format_report_line(r, home.as_deref(), color, width);
            Line {
                group,
                name,
                path,
                rest,
            }
        })
        .collect();
    print_lines(&lines, out, width)?;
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
    let width = terminal_width();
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
            let (name, path, rest) = format_pull_line(r, home.as_deref(), color, width);
            Line {
                group,
                name,
                path,
                rest,
            }
        })
        .collect();
    print_lines(&lines, out, width)?;
    Ok(problem_count)
}

fn print_lines(lines: &[Line], out: &mut dyn Write, terminal: usize) -> io::Result<()> {
    let mut sorted: Vec<Line> = lines.to_vec();
    sorted.sort_by(|a, b| a.group.cmp(&b.group).then_with(|| a.name.cmp(&b.name)));

    let use_names = sorted.iter().any(|l| !l.name.is_empty());
    let align_width = alignment_width(&sorted, terminal);
    let mut current: Option<Group> = None;
    for line in sorted {
        if current.is_some_and(|g| g != line.group) {
            writeln!(out)?;
        }
        current = Some(line.group);

        let name_width = if use_names && !line.name.is_empty() {
            align_width + 1
        } else {
            0
        };
        let fixed = name_width + 1 + line.rest.len();
        let available = terminal.saturating_sub(fixed);
        let path = if line.path.len() > available {
            truncate_path(&line.path, available)
        } else {
            line.path
        };

        if use_names && !line.name.is_empty() {
            writeln!(out, "{:<align_width$} {} {}", line.name, path, line.rest)?;
        } else if use_names {
            // Mixed fit: some lines lost the name column; keep padding so paths still align.
            writeln!(out, "{:<align_width$}  {}", path, line.rest)?;
        } else {
            writeln!(out, "{:<align_width$} {}", path, line.rest)?;
        }
    }
    Ok(())
}

/// Align on repository names, but on paths when the name column was dropped.
fn alignment_width(lines: &[Line], terminal: usize) -> usize {
    let use_names = lines.iter().any(|l| !l.name.is_empty());
    let column = if use_names {
        lines.iter().map(|l| l.name.len()).max().unwrap_or(0)
    } else {
        lines.iter().map(|l| l.path.len()).max().unwrap_or(0)
    };
    column.min(terminal.saturating_sub(35))
}

fn use_color() -> bool {
    if env::var_os("NO_COLOR").is_some() {
        return false;
    }
    io::stdout().is_terminal()
}

/// Width of the terminal used for formatting. Falls back to `COLUMNS`, then 80.
fn terminal_width() -> usize {
    if let Some(cols) = env::var("COLUMNS")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|v| *v > 0)
    {
        return cols;
    }
    if let Ok(output) = std::process::Command::new("stty").arg("size").output()
        && output.status.success()
    {
        let text = String::from_utf8_lossy(&output.stdout);
        if let Some(cols) = text
            .split_whitespace()
            .nth(1)
            .and_then(|v| v.parse::<usize>().ok())
            && cols > 0
        {
            return cols;
        }
    }
    80
}

/// Returns the repository name and the rest of the status line separately,
/// so the name can be padded to a common width.
fn format_report_line(
    report: &RepoReport,
    home: Option<&Path>,
    color: bool,
    terminal: usize,
) -> (String, String, String) {
    let name = display_name(&report.path);
    let path = display_path(&report.path, home);
    let flags = BadgeFlags::from_check(report);
    let (fit, path) = choose_fit(&name, &path, &flags, terminal);
    let rest = format_check_rest(&report.state, color, fit);
    let rest = with_foreign_badge(rest, report.foreign, color, fit);
    if fit.name {
        (name, path, rest)
    } else {
        (String::new(), path, rest)
    }
}

fn format_pull_line(
    report: &PullReport,
    home: Option<&Path>,
    color: bool,
    terminal: usize,
) -> (String, String, String) {
    let name = display_name(&report.path);
    let path = display_path(&report.path, home);
    let flags = BadgeFlags::from_pull(report);
    let (fit, path) = choose_fit(&name, &path, &flags, terminal);
    let rest = format_pull_rest(&report.state, color, fit);
    let rest = with_foreign_badge(rest, report.foreign, color, fit);
    if fit.name {
        (name, path, rest)
    } else {
        (String::new(), path, rest)
    }
}

#[derive(Debug, Clone)]
struct BadgeFlags {
    foreign: bool,
    branch: Option<String>,
    detached: bool,
    no_upstream: bool,
    ahead: usize,
    behind: usize,
    dirty: bool,
    stash: bool,
    check: bool,
}

impl BadgeFlags {
    fn from_check(report: &RepoReport) -> Self {
        match &report.state {
            CheckState::Status(s) => Self {
                foreign: report.foreign,
                branch: Some(branch_text(s).to_string()),
                detached: s.branch == Branch::Detached,
                no_upstream: !s.has_upstream,
                ahead: s.ahead,
                behind: s.behind,
                dirty: s.is_dirty(),
                stash: s.stash_count > 0,
                check: true,
            },
            _ => Self {
                foreign: report.foreign,
                branch: None,
                detached: false,
                no_upstream: false,
                ahead: 0,
                behind: 0,
                dirty: false,
                stash: false,
                check: true,
            },
        }
    }

    fn from_pull(report: &PullReport) -> Self {
        Self {
            foreign: report.foreign,
            branch: None,
            detached: false,
            no_upstream: false,
            ahead: 0,
            behind: 0,
            dirty: false,
            stash: false,
            check: false,
        }
    }
}

fn choose_fit(name: &str, path: &str, flags: &BadgeFlags, terminal: usize) -> (Fit, String) {
    // Preference order: full names/badges first, then abbreviated badges,
    // then no name column, and finally a one-letter branch.
    let mut fits: Vec<Fit> = Vec::new();
    for badges in [FULL_BADGES, SHORT_BADGES] {
        for branch in [2usize, 1, 0] {
            for name_on in [true, false] {
                fits.push(Fit {
                    badges,
                    branch,
                    name: name_on,
                });
            }
        }
    }

    for f in fits {
        let rest_len = measure_rest_len(flags, f);
        let name_part = if f.name { name.len() + 1 } else { 0 };
        if name_part + path.len() + 1 + rest_len <= terminal {
            return (f, path.to_string());
        }
        let room = terminal.saturating_sub(name_part + 1 + rest_len);
        if room >= 4 {
            return (f, truncate_path(path, room));
        }
    }

    let fallback = Fit {
        badges: SHORT_BADGES,
        branch: 0,
        name: false,
    };
    let rest_len = measure_rest_len(flags, fallback);
    let room = terminal.saturating_sub(1 + rest_len);
    (fallback, truncate_path(path, room.max(1)))
}

fn measure_rest_len(flags: &BadgeFlags, fit: Fit) -> usize {
    let mut len = 0usize;
    if flags.check {
        if let Some(b) = &flags.branch {
            match fit.branch {
                2 => len += b.len() + 3, // (branch) + space
                1 => len += 4,           // (m) + space
                _ => {}
            }
        }
        len += measure_check_badges(flags, fit);
    } else {
        len += measure_pull_badges(flags, fit);
    }
    if flags.foreign {
        if len > 0 {
            len += 1;
        }
        len += if fit.badges == FULL_BADGES { 9 } else { 3 }; // [foreign] or [f]
    }
    len
}

fn measure_check_badges(flags: &BadgeFlags, fit: Fit) -> usize {
    let mut parts: usize = 0;
    let mut len: usize = 0;
    let full = |f: &str, s: &str| {
        if fit.badges == FULL_BADGES {
            f.len()
        } else {
            s.len()
        }
    };
    let add = |n: usize, parts: &mut usize, len: &mut usize| {
        if *parts > 0 {
            *len += 1;
        }
        *len += n;
        *parts += 1;
    };
    if flags.detached {
        add(full("detached", "d") + 2, &mut parts, &mut len);
    }
    if flags.no_upstream {
        add(full("no-upstream", "no-u") + 2, &mut parts, &mut len);
    }
    if flags.ahead > 0 {
        add(2 + digits(flags.ahead) + 1, &mut parts, &mut len);
    }
    if flags.behind > 0 {
        add(2 + digits(flags.behind) + 1, &mut parts, &mut len);
    }
    if flags.dirty {
        add(full("dirty", "d") + 2, &mut parts, &mut len);
    }
    if flags.stash {
        add(full("stash", "s") + 3, &mut parts, &mut len);
    }
    if parts == 0 {
        add(full("clean", "c") + 2, &mut parts, &mut len);
    }
    len
}

fn measure_pull_badges(_flags: &BadgeFlags, fit: Fit) -> usize {
    if fit.badges == FULL_BADGES { 12 } else { 3 }
}

fn digits(n: usize) -> usize {
    n.to_string().len()
}

fn branch_text(status: &crate::git::RepoStatus) -> &str {
    match &status.branch {
        Branch::Named(name) => name,
        Branch::Detached => "HEAD",
    }
}

fn truncate_path(path: &str, max: usize) -> String {
    if path.len() <= max {
        return path.to_string();
    }
    if max <= 4 {
        return "...".to_string();
    }
    let keep = max - 3;
    format!("{}...", &path[..keep])
}

fn format_check_rest(state: &CheckState, color: bool, fit: Fit) -> String {
    match state {
        CheckState::Missing => format!("[{}]", paint(badge("missing", "m", fit), "31", color)),
        CheckState::Error(msg) => {
            format!("[{}] {msg}", paint(badge("error", "e", fit), "31", color))
        }
        CheckState::Timeout(msg) => {
            format!("[{}] {msg}", paint(badge("timeout", "t", fit), "31", color))
        }
        CheckState::Status(status) => {
            let branch = if fit.branch == 0 {
                String::new()
            } else {
                let text = branch_text(status);
                let text = if fit.branch == 1 && text.len() > 1 {
                    &text[..1]
                } else {
                    text
                };
                format!("({text}) ")
            };
            let mut badges: Vec<String> = Vec::new();
            if matches!(status.branch, Branch::Detached) {
                badges.push(paint(badge("detached", "d", fit), "31", color));
            }
            if !status.has_upstream {
                badges.push(paint(badge("no-upstream", "no-u", fit), "33", color));
            }
            if status.ahead > 0 {
                badges.push(paint(&format!("↑{}", status.ahead), "33", color));
            }
            if status.behind > 0 {
                badges.push(paint(&format!("↓{}", status.behind), "33", color));
            }
            if status.is_dirty() {
                badges.push(paint(badge("dirty", "d", fit), "31", color));
            }
            if status.stash_count > 0 {
                badges.push(paint(
                    &format!("{}:{}", badge("stash", "s", fit), status.stash_count),
                    "35",
                    color,
                ));
            }
            if badges.is_empty() {
                badges.push(paint(badge("clean", "c", fit), "32", color));
            }
            format!("{branch}{}", badges.join(" "))
        }
    }
}

fn format_pull_rest(state: &PullState, color: bool, fit: Fit) -> String {
    match state {
        PullState::Updated { commits } => format!(
            "[{}]",
            paint(
                &fit_badge(fit, "updated", "u", &format!("+{commits}")),
                "32",
                color
            )
        ),
        PullState::UpToDate => format!("[{}]", paint(badge("up-to-date", "u", fit), "32", color)),
        PullState::Skipped(reason) => format!(
            "[{}:{}]",
            paint(badge("skipped", "s", fit), "33", color),
            if fit.badges == FULL_BADGES {
                reason
            } else {
                &reason[..1.min(reason.len())]
            }
        ),
        PullState::Diverged => format!("[{}]", paint(badge("diverged", "d", fit), "31", color)),
        PullState::Timeout(msg) => {
            format!("[{}] {msg}", paint(badge("timeout", "t", fit), "31", color))
        }
        PullState::AuthNetwork(msg) => format!(
            "[{}] {msg}",
            paint(badge("auth/network error", "a", fit), "31", color)
        ),
        PullState::Missing => format!("[{}]", paint(badge("missing", "m", fit), "31", color)),
        PullState::Error(msg) => {
            format!("[{}] {msg}", paint(badge("error", "e", fit), "31", color))
        }
    }
}

fn fit_badge(fit: Fit, full: &str, short: &str, detail: &str) -> String {
    if fit.badges == FULL_BADGES {
        format!("{full} ({detail})")
    } else {
        format!("{short}{detail}")
    }
}

fn with_foreign_badge(line: String, foreign: bool, color: bool, fit: Fit) -> String {
    if foreign {
        format!(
            "{line} [{}]",
            paint(badge("foreign", "f", fit), "36", color)
        )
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::{Branch, RepoStatus};
    use std::path::PathBuf;

    fn report(path: &str, dirty: bool, no_upstream: bool, foreign: bool) -> RepoReport {
        let status = RepoStatus {
            branch: Branch::Named("main".to_string()),
            has_upstream: !no_upstream,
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
    fn test_narrow_width_abbreviates_badges_and_truncates_path() {
        let reports = vec![
            report(
                "/home/nimirus/Git/really_long_repo_name",
                false,
                true,
                false,
            ),
            report("/home/nimirus/Git/other", true, false, false),
        ];
        let mut buf = Vec::new();
        print_reports(&reports, OutputOptions::default(), &mut buf).unwrap();
        let text = String::from_utf8(buf).unwrap();
        assert!(text.lines().all(|l| l.len() <= 80), "output: {text:?}");
        let (f, path) = choose_fit(
            &"really_long_repo_name".to_string(),
            &"~/Git/really_long_repo_name".to_string(),
            &BadgeFlags::from_check(&reports[0]),
            40,
        );
        assert!(path.contains("..."), "path: {path}");
        let rest = format_check_rest(&reports[0].state, false, f);
        assert!(
            rest.contains("no-upstream") || rest.contains("no-u"),
            "rest: {rest}"
        );
    }

    #[test]
    fn test_aligned_sorted_and_grouped_output() {
        let reports = vec![
            report("/home/u/Git/zzz", true, false, false),
            report("/home/u/Git/a", false, false, false),
            report("/home/u/Git/really_long_name", false, false, false),
            report("/home/u/Git/foreign_one", true, false, true),
            report("/home/u/Git/foreign_two", true, false, true),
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
