use crate::git::{self, Branch, RepoStatus};
use crate::runner::{CheckState, PullReport, PullState, RepoReport};
use std::env;
use std::io::{self, IsTerminal, Write};
use std::path::Path;
use std::process::Stdio;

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
    sort_name: String,
    shown_name: String,
    path: String,
    rest: String,
}

#[derive(Debug, Clone)]
enum RestSource {
    Check(CheckState, bool),
    Pull(PullState, bool),
}

impl RestSource {
    fn render(&self, color: bool, fit: Fit) -> String {
        match self {
            Self::Check(state, foreign) => {
                with_foreign_badge(format_check_rest(state, color, fit), *foreign, color, fit)
            }
            Self::Pull(state, foreign) => {
                with_foreign_badge(format_pull_rest(state, color, fit), *foreign, color, fit)
            }
        }
    }
}

#[derive(Debug, Clone)]
struct LineDraft {
    group: Group,
    name: String,
    path: String,
    source: RestSource,
}

const MIN_PATH: usize = 4;
/// Leave one column unused so a full line never triggers terminal auto-wrap.
const WIDTH_MARGIN: usize = 1;

#[derive(Debug, Clone, Copy)]
struct Fit {
    badges: usize,
    branch: usize,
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
    let drafts: Vec<LineDraft> = reports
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
            LineDraft {
                group,
                name: display_name(&r.path),
                path: display_path(&r.path, home.as_deref()),
                source: RestSource::Check(r.state.clone(), r.foreign),
            }
        })
        .collect();
    let lines = format_drafts(&drafts, color, width);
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
    let drafts: Vec<LineDraft> = reports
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
            LineDraft {
                group,
                name: display_name(&r.path),
                path: display_path(&r.path, home.as_deref()),
                source: RestSource::Pull(r.state.clone(), r.foreign),
            }
        })
        .collect();
    let lines = format_drafts(&drafts, color, width);
    print_lines(&lines, out, width)?;
    Ok(problem_count)
}

/// Detailed, machine-readable information about a single repository.
pub fn print_info(
    report: &RepoReport,
    head: Option<&str>,
    remotes: &[(String, String)],
    user_names: &[String],
    out: &mut dyn Write,
) -> io::Result<()> {
    let label = |text: &str| format!("{text:<12}");
    writeln!(
        out,
        "{}{}",
        label("Repository:"),
        display_name(&report.path)
    )?;
    writeln!(out, "{}{}", label("Path:"), report.path.display())?;
    writeln!(
        out,
        "{}{}",
        label("Owner:"),
        if report.foreign { "foreign" } else { "ours" }
    )?;

    match &report.state {
        CheckState::Missing => {
            writeln!(out, "{}missing (path does not exist)", label("State:"))?;
        }
        CheckState::Error(msg) => {
            writeln!(out, "{}error", label("State:"))?;
            writeln!(out, "{}{}", label("Error:"), msg)?;
        }
        CheckState::Timeout(msg) => {
            writeln!(out, "{}timeout", label("State:"))?;
            writeln!(out, "{}{}", label("Error:"), msg)?;
        }
        CheckState::Status(status) => {
            writeln!(
                out,
                "{}{}",
                label("HEAD:"),
                head.unwrap_or("(no commits yet)")
            )?;
            let branch = match &status.branch {
                Branch::Named(name) => name.as_str(),
                Branch::Detached => "(detached HEAD)",
            };
            writeln!(out, "{}{}", label("Branch:"), branch)?;
            writeln!(
                out,
                "{}{}",
                label("Upstream:"),
                status.upstream.as_deref().unwrap_or("(none)")
            )?;
            writeln!(
                out,
                "{}ahead {}, behind {}",
                label("Tracking:"),
                status.ahead,
                status.behind
            )?;
            writeln!(out, "{}{}", label("State:"), info_state(status))?;
            writeln!(
                out,
                "{}staged {}, unstaged {}, untracked {}, conflicts {}",
                label("Changes:"),
                status.staged,
                status.unstaged,
                status.untracked,
                status.conflicts
            )?;
            writeln!(out, "{}{}", label("Stashes:"), status.stash_count)?;
        }
    }

    if remotes.is_empty() {
        writeln!(out, "{}(none)", label("Remotes:"))?;
    } else {
        writeln!(out, "Remotes:")?;
        for (name, url) in remotes {
            let owner_text = match git::remote_owner(url) {
                None => "(local path)".to_string(),
                Some(owner) if user_names.is_empty() => owner.to_string(),
                Some(owner) if user_names.iter().any(|n| n.eq_ignore_ascii_case(owner)) => {
                    format!("{owner} (ours)")
                }
                Some(owner) => format!("{owner} (foreign)"),
            };
            writeln!(out, "  {name} = {url} [owner: {owner_text}]")?;
        }
    }
    Ok(())
}

fn info_state(status: &RepoStatus) -> String {
    if status.is_clean() {
        return "clean".to_string();
    }
    let mut parts = Vec::new();
    if matches!(status.branch, Branch::Detached) {
        parts.push("detached HEAD".to_string());
    }
    if !status.has_upstream {
        parts.push("no upstream".to_string());
    }
    if status.ahead > 0 {
        parts.push(format!("ahead {}", status.ahead));
    }
    if status.behind > 0 {
        parts.push(format!("behind {}", status.behind));
    }
    if status.is_dirty() {
        parts.push("dirty".to_string());
    }
    if status.stash_count > 0 {
        parts.push(format!("stash {}", status.stash_count));
    }
    if parts.is_empty() {
        parts.push("not clean".to_string());
    }
    parts.join(", ")
}

fn print_lines(lines: &[Line], out: &mut dyn Write, terminal: usize) -> io::Result<()> {
    let terminal = usable_width(terminal);
    let mut sorted: Vec<Line> = lines.to_vec();
    sorted.sort_by(|a, b| {
        a.group
            .cmp(&b.group)
            .then_with(|| a.sort_name.cmp(&b.sort_name))
    });

    let use_names = sorted.iter().any(|l| !l.shown_name.is_empty());
    let name_width = sorted
        .iter()
        .map(|l| l.shown_name.chars().count())
        .max()
        .unwrap_or(0);
    let path_width = sorted
        .iter()
        .map(|l| l.path.chars().count())
        .max()
        .unwrap_or(0)
        .min(terminal.saturating_sub(1 + max_rest_width(&sorted)));

    let mut current: Option<Group> = None;
    for line in sorted {
        if current.is_some_and(|g| g != line.group) {
            writeln!(out)?;
        }
        current = Some(line.group);

        if use_names {
            writeln!(
                out,
                "{:<name_width$} {} {}",
                line.shown_name, line.path, line.rest
            )?;
        } else {
            writeln!(out, "{:<path_width$} {}", line.path, line.rest)?;
        }
    }
    Ok(())
}

fn max_rest_width(lines: &[Line]) -> usize {
    lines
        .iter()
        .map(|l| visible_len(&l.rest))
        .max()
        .unwrap_or(0)
}

/// Choose a layout that fits every line. Preference order: keep the full repo
/// name, shorten badges, truncate the path, drop the name column (aligning on
/// paths), and only then shorten the branch.
fn format_drafts(drafts: &[LineDraft], color: bool, terminal: usize) -> Vec<Line> {
    let terminal = usable_width(terminal);
    let name_width = drafts
        .iter()
        .map(|d| d.name.chars().count())
        .max()
        .unwrap_or(0);

    if let Some(lines) = layout_with_names(drafts, color, terminal, name_width) {
        return lines;
    }
    layout_without_names(drafts, color, terminal)
}

fn layout_with_names(
    drafts: &[LineDraft],
    color: bool,
    terminal: usize,
    name_width: usize,
) -> Option<Vec<Line>> {
    let mut lines = Vec::with_capacity(drafts.len());
    for draft in drafts {
        let mut chosen = None;
        // First try to keep the whole path, shortening only the badges.
        for fit in [
            Fit {
                badges: FULL_BADGES,
                branch: 2,
            },
            Fit {
                badges: SHORT_BADGES,
                branch: 2,
            },
        ] {
            let rest = draft.source.render(color, fit);
            let fixed = name_width + 2 + visible_len(&rest);
            if fixed + draft.path.chars().count() <= terminal {
                chosen = Some((fit, draft.path.clone(), rest));
                break;
            }
        }

        // Badges were not enough: keep the name and truncate the path.
        let (_fit, path, rest) = match chosen {
            Some(value) => value,
            None => {
                let fit = Fit {
                    badges: SHORT_BADGES,
                    branch: 2,
                };
                let rest = draft.source.render(color, fit);
                let room = terminal.saturating_sub(name_width + 2 + visible_len(&rest));
                if room < MIN_PATH {
                    return None;
                }
                (fit, truncate_path(&draft.path, room), rest)
            }
        };
        lines.push(Line {
            group: draft.group,
            sort_name: draft.name.clone(),
            shown_name: draft.name.clone(),
            path,
            rest,
        });
    }
    Some(lines)
}

fn layout_without_names(drafts: &[LineDraft], color: bool, terminal: usize) -> Vec<Line> {
    // Dropping the name column is global: every line is aligned on paths.
    for branch in [2usize, 1, 0] {
        let fit = Fit {
            badges: SHORT_BADGES,
            branch,
        };
        let rests: Vec<String> = drafts.iter().map(|d| d.source.render(color, fit)).collect();
        let max_rest = rests.iter().map(|r| visible_len(r)).max().unwrap_or(0);
        let room = terminal.saturating_sub(1 + max_rest);
        if room < MIN_PATH {
            continue;
        }
        let path_width = drafts
            .iter()
            .map(|d| d.path.chars().count())
            .max()
            .unwrap_or(0)
            .min(room);
        return drafts
            .iter()
            .zip(rests)
            .map(|(draft, rest)| Line {
                group: draft.group,
                sort_name: draft.name.clone(),
                shown_name: String::new(),
                path: truncate_path(&draft.path, path_width),
                rest,
            })
            .collect();
    }

    // Extremely narrow terminal: keep at least a single path character.
    let fit = Fit {
        badges: SHORT_BADGES,
        branch: 0,
    };
    let rests: Vec<String> = drafts.iter().map(|d| d.source.render(color, fit)).collect();
    let max_rest = rests.iter().map(|r| visible_len(r)).max().unwrap_or(0);
    let room = terminal.saturating_sub(1 + max_rest).max(1);
    drafts
        .iter()
        .zip(rests)
        .map(|(draft, rest)| Line {
            group: draft.group,
            sort_name: draft.name.clone(),
            shown_name: String::new(),
            path: truncate_path(&draft.path, room),
            rest,
        })
        .collect()
}

fn use_color() -> bool {
    if env::var_os("NO_COLOR").is_some() {
        return false;
    }
    io::stdout().is_terminal()
}

fn usable_width(terminal: usize) -> usize {
    terminal.saturating_sub(WIDTH_MARGIN)
}

fn env_columns() -> Option<usize> {
    env::var("COLUMNS")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|v| *v > 0)
}

fn stty_columns() -> Option<usize> {
    // `Command::output()` closes stdin by default; `stty` needs a terminal on
    // stdin. Prefer `/dev/tty` so this also works when gim's stdin is piped.
    let mut command = std::process::Command::new("stty");
    command.arg("size");
    match std::fs::File::open("/dev/tty") {
        Ok(tty) => {
            command.stdin(Stdio::from(tty));
        }
        Err(_) => {
            command.stdin(Stdio::inherit());
        }
    }
    let output = command.output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    text.split_whitespace()
        .nth(1)
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|v| *v > 0)
}

/// Width used for formatting. For a real terminal `stty size` is authoritative
/// (`COLUMNS` can be stale); piped output without `COLUMNS` stays wide so logs
/// keep full paths.
fn terminal_width() -> usize {
    if io::stdout().is_terminal() {
        return stty_columns().or_else(env_columns).unwrap_or(80);
    }
    env_columns().unwrap_or(200)
}

fn visible_len(text: &str) -> usize {
    let mut len = 0;
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' {
            // Skip the whole CSI sequence: ESC [ ... final byte
            if chars.next() == Some('[') {
                for c in chars.by_ref() {
                    if c.is_ascii_alphabetic() || c == 'm' {
                        break;
                    }
                }
            }
        } else {
            len += 1;
        }
    }
    len
}

fn branch_text(status: &crate::git::RepoStatus) -> &str {
    match &status.branch {
        Branch::Named(name) => name,
        Branch::Detached => "HEAD",
    }
}

fn truncate_path(path: &str, max: usize) -> String {
    let count = path.chars().count();
    if count <= max {
        return path.to_string();
    }
    if max <= 3 {
        return ".".repeat(max);
    }
    // Keep the tail: the repository name is more useful than the parent directories.
    let keep = max - 3;
    let tail: String = path.chars().skip(count - keep).collect();
    format!("...{tail}")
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
            upstream: if no_upstream {
                None
            } else {
                Some("origin/main".to_string())
            },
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

    fn draft(report: &RepoReport) -> LineDraft {
        let group = if report.foreign {
            Group::Foreign
        } else if report.is_problem() {
            Group::Dirty
        } else {
            Group::Clean
        };
        LineDraft {
            group,
            name: display_name(&report.path),
            path: display_path(&report.path, Some(Path::new("/home/nimirus"))),
            source: RestSource::Check(report.state.clone(), report.foreign),
        }
    }

    #[test]
    fn test_width_56_shortens_only_badges() {
        let reports = vec![
            report("/home/nimirus/Git/really_long_name", false, true, false),
            report("/home/nimirus/Git/other", true, false, false),
        ];
        let drafts: Vec<LineDraft> = reports.iter().map(draft).collect();
        let lines = format_drafts(&drafts, false, 56);
        assert!(lines.iter().all(|l| !l.shown_name.is_empty()));
        assert!(lines.iter().all(|l| !l.path.contains("...")));
        assert!(
            lines
                .iter()
                .all(|l| l.shown_name.len() + l.path.len() + l.rest.len() + 2 <= usable_width(56))
        );
        assert!(
            lines
                .iter()
                .any(|l| l.rest.contains("no-u") || l.rest.contains('d'))
        );
    }

    #[test]
    fn test_width_40_truncates_path_but_keeps_name() {
        let reports = vec![report(
            "/home/nimirus/Git/really_long_name",
            false,
            true,
            false,
        )];
        let drafts: Vec<LineDraft> = reports.iter().map(draft).collect();
        let lines = format_drafts(&drafts, false, 40);
        assert_eq!(lines[0].shown_name, "really_long_name");
        assert!(lines[0].path.contains("..."), "path: {}", lines[0].path);
        assert!(lines[0].shown_name.len() + lines[0].path.len() + lines[0].rest.len() + 2 <= 40);
    }

    #[test]
    fn test_very_narrow_width_drops_names_and_aligns_on_paths() {
        let reports = vec![
            report("/home/nimirus/Git/really_long_name", false, true, false),
            report("/home/nimirus/Git/short", true, false, false),
        ];
        let drafts: Vec<LineDraft> = reports.iter().map(draft).collect();
        let lines = format_drafts(&drafts, false, 20);
        assert!(lines.iter().all(|l| l.shown_name.is_empty()));
        let path_width = lines[0].path.chars().count();
        assert!(
            (MIN_PATH..=7).contains(&path_width),
            "path width: {path_width}"
        );
        assert!(lines.iter().all(|l| l.path.chars().count() == path_width));
        assert!(
            lines
                .iter()
                .all(|l| l.path.chars().count() + 1 + visible_len(&l.rest) <= usable_width(20))
        );
        assert_eq!(lines[0].sort_name, "really_long_name");
    }

    #[test]
    fn test_long_foreign_name_keeps_name_and_truncates_path() {
        let report = report(
            "/home/nimirus/Git/zapret-discord-youtube-rust",
            false,
            false,
            true,
        );
        let drafts = vec![draft(&report)];
        let lines = format_drafts(&drafts, false, 56);
        assert_eq!(lines[0].shown_name, "zapret-discord-youtube-rust");
        assert!(lines[0].path.contains("..."), "path: {}", lines[0].path);
        assert!(lines[0].shown_name.len() + lines[0].path.len() + lines[0].rest.len() + 2 <= 56);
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
