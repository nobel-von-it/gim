use crate::GimError;
use std::env;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Branch {
    Named(String),
    Detached,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoStatus {
    pub branch: Branch,
    pub has_upstream: bool,
    pub ahead: usize,
    pub behind: usize,
    pub staged: usize,
    pub unstaged: usize,
    pub untracked: usize,
    pub conflicts: usize,
    pub stash_count: usize,
}

impl RepoStatus {
    pub fn is_clean(&self) -> bool {
        matches!(self.branch, Branch::Named(_))
            && self.has_upstream
            && self.ahead == 0
            && self.behind == 0
            && !self.is_dirty()
            && self.stash_count == 0
    }

    pub fn is_dirty(&self) -> bool {
        self.staged > 0 || self.unstaged > 0 || self.untracked > 0 || self.conflicts > 0
    }
}

pub fn git_command(repo: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(repo);
    cmd.env("GIT_TERMINAL_PROMPT", "0");
    match env::var("GIT_SSH_COMMAND") {
        Ok(val) if !val.is_empty() => {
            if val.contains("BatchMode=") {
                cmd.env("GIT_SSH_COMMAND", val);
            } else {
                cmd.env("GIT_SSH_COMMAND", format!("{val} -o BatchMode=yes"));
            }
        }
        _ => {
            cmd.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
        }
    }
    cmd
}

pub fn run_git(repo: &Path, args: &[&str]) -> Result<Output, GimError> {
    git_command(repo).args(args).output().map_err(|e| {
        GimError::Git(format!(
            "failed to run git {} in {}: {e}",
            args.join(" "),
            repo.display()
        ))
    })
}

pub fn run_git_with_timeout(
    repo: &Path,
    args: &[&str],
    timeout: Duration,
) -> Result<Output, GimError> {
    let mut cmd = git_command(repo);
    cmd.args(args);
    run_process_with_timeout(&mut cmd, timeout).map_err(|e| match e {
        GimError::Timeout(msg) => GimError::Timeout(format!(
            "git {} timed out after {}s in {}: {msg}",
            args.join(" "),
            timeout.as_secs(),
            repo.display()
        )),
        other => other,
    })
}

fn run_process_with_timeout(cmd: &mut Command, timeout: Duration) -> Result<Output, GimError> {
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| GimError::Git(format!("failed to spawn process: {e}")))?;

    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();
    let stdout_handle = thread::spawn(move || -> Vec<u8> {
        let mut buf = Vec::new();
        if let Some(mut p) = stdout_pipe.take() {
            let _ = p.read_to_end(&mut buf);
        }
        buf
    });
    let stderr_handle = thread::spawn(move || -> Vec<u8> {
        let mut buf = Vec::new();
        if let Some(mut p) = stderr_pipe.take() {
            let _ = p.read_to_end(&mut buf);
        }
        buf
    });

    let start = Instant::now();
    let poll = Duration::from_millis(50);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = stdout_handle.join();
                    let _ = stderr_handle.join();
                    return Err(GimError::Timeout(format!(
                        "process timed out after {}s",
                        timeout.as_secs()
                    )));
                }
                thread::sleep(poll);
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = stdout_handle.join();
                let _ = stderr_handle.join();
                return Err(GimError::Git(format!("failed waiting for process: {e}")));
            }
        }
    };

    let stdout = stdout_handle.join().unwrap_or_default();
    let stderr = stderr_handle.join().unwrap_or_default();
    Ok(Output {
        status,
        stdout,
        stderr,
    })
}

pub fn read_repo_status(repo: &Path) -> Result<RepoStatus, GimError> {
    let output = run_git(repo, &["status", "--porcelain=v2", "--branch"])?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(GimError::Git(format!(
            "git status failed in {}: {}",
            repo.display(),
            if stderr.is_empty() {
                "unknown error"
            } else {
                &stderr
            }
        )));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut status = parse_porcelain_v2(&stdout)?;

    let stash = run_git(repo, &["stash", "list"])?;
    if !stash.status.success() {
        let stderr = String::from_utf8_lossy(&stash.stderr).trim().to_string();
        return Err(GimError::Git(format!(
            "git stash list failed in {}: {}",
            repo.display(),
            if stderr.is_empty() {
                "unknown error"
            } else {
                &stderr
            }
        )));
    }
    let stash_out = String::from_utf8_lossy(&stash.stdout);
    status.stash_count = count_stashes(&stash_out);
    Ok(status)
}

pub fn fetch_quiet(repo: &Path, timeout: Duration) -> Result<(), GimError> {
    let output = run_git_with_timeout(repo, &["fetch", "--quiet"], timeout)?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    Err(GimError::Git(if stderr.is_empty() {
        format!("git fetch failed in {}", repo.display())
    } else {
        format!("git fetch failed in {}: {}", repo.display(), stderr)
    }))
}

pub fn rev_parse_head(repo: &Path) -> Result<String, GimError> {
    let output = run_git(repo, &["rev-parse", "HEAD"])?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(GimError::Git(format!(
            "git rev-parse HEAD failed in {}: {}",
            repo.display(),
            if stderr.is_empty() {
                "unknown error"
            } else {
                &stderr
            }
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

pub fn count_commits_between(repo: &Path, old: &str, new: &str) -> Result<usize, GimError> {
    let range = format!("{old}..{new}");
    let output = run_git(repo, &["rev-list", "--count", &range])?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(GimError::Git(format!(
            "git rev-list failed in {}: {}",
            repo.display(),
            if stderr.is_empty() {
                "unknown error"
            } else {
                &stderr
            }
        )));
    }
    let s = String::from_utf8_lossy(&output.stdout).trim().to_string();
    s.parse::<usize>().map_err(|_| {
        GimError::Git(format!(
            "invalid rev-list count in {}: {}",
            repo.display(),
            s
        ))
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PullResult {
    Updated { commits: usize },
    UpToDate,
}

pub fn pull_ff_only(repo: &Path, timeout: Duration) -> Result<PullResult, GimError> {
    // Fetch first so remote-tracking refs are current; `git pull --ff-only`
    // then works even when the branch is behind with no local commits.
    fetch_quiet(repo, timeout)?;
    let status = read_repo_status(repo)?;
    if status.ahead > 0 {
        return Err(GimError::Git("diverged".to_string()));
    }

    let old_head = rev_parse_head(repo)?;
    let output = run_git_with_timeout(repo, &["pull", "--ff-only", "--quiet"], timeout)?;
    if output.status.success() {
        let new_head = rev_parse_head(repo)?;
        if new_head == old_head {
            return Ok(PullResult::UpToDate);
        }
        let commits = count_commits_between(repo, &old_head, &new_head)?;
        return Ok(PullResult::Updated { commits });
    }

    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    // After failed ff-only pull, fetch may have updated remote tracking refs; check divergence.
    if let Ok(status) = read_repo_status(repo)
        && status.ahead > 0
        && status.behind > 0
    {
        return Err(GimError::Git("diverged".to_string()));
    }
    if stderr
        .to_lowercase()
        .contains("not possible to fast-forward")
        || stderr.to_lowercase().contains("diverg")
    {
        return Err(GimError::Git("diverged".to_string()));
    }
    Err(GimError::Git(if stderr.is_empty() {
        "auth/network error".to_string()
    } else {
        format!("auth/network error: {stderr}")
    }))
}

pub fn parse_porcelain_v2(input: &str) -> Result<RepoStatus, GimError> {
    let mut branch: Option<Branch> = None;
    let mut has_upstream = false;
    let mut ahead: usize = 0;
    let mut behind: usize = 0;
    let mut staged: usize = 0;
    let mut unstaged: usize = 0;
    let mut untracked: usize = 0;
    let mut conflicts: usize = 0;

    for line in input.lines() {
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("# ") {
            parse_branch_header(
                rest,
                &mut branch,
                &mut has_upstream,
                &mut ahead,
                &mut behind,
            )?;
            continue;
        }
        match line.as_bytes().first().copied() {
            Some(b'1') | Some(b'2') => {
                // format: "1 XY ..." or "2 XY ..."
                let mut parts = line.splitn(3, ' ');
                let _kind = parts.next();
                let xy = parts
                    .next()
                    .ok_or_else(|| GimError::Git(format!("invalid porcelain v2 line: {line}")))?;
                let mut chars = xy.chars();
                let x = chars.next().unwrap_or('.');
                let y = chars.next().unwrap_or('.');
                if x != '.' {
                    staged += 1;
                }
                if y != '.' {
                    unstaged += 1;
                }
            }
            Some(b'u') => {
                conflicts += 1;
            }
            Some(b'?') => {
                untracked += 1;
            }
            Some(b'!') => {
                // ignored, skip
            }
            _ => {
                // unknown line type; ignore to be forward-compatible
            }
        }
    }

    let branch = branch.unwrap_or(Branch::Detached);
    Ok(RepoStatus {
        branch,
        has_upstream,
        ahead,
        behind,
        staged,
        unstaged,
        untracked,
        conflicts,
        stash_count: 0,
    })
}

fn parse_branch_header(
    rest: &str,
    branch: &mut Option<Branch>,
    has_upstream: &mut bool,
    ahead: &mut usize,
    behind: &mut usize,
) -> Result<(), GimError> {
    if let Some(value) = rest.strip_prefix("branch.head ") {
        if value == "(detached)" {
            *branch = Some(Branch::Detached);
        } else {
            *branch = Some(Branch::Named(value.to_string()));
        }
    } else if rest.strip_prefix("branch.upstream ").is_some() {
        *has_upstream = true;
    } else if let Some(value) = rest.strip_prefix("branch.ab ") {
        // e.g. "+3 -2"
        for token in value.split_whitespace() {
            if let Some(n) = token.strip_prefix('+') {
                *ahead = n.parse::<usize>().map_err(|_| {
                    GimError::Git(format!("invalid ahead value in branch.ab: {value}"))
                })?;
            } else if let Some(n) = token.strip_prefix('-') {
                *behind = n.parse::<usize>().map_err(|_| {
                    GimError::Git(format!("invalid behind value in branch.ab: {value}"))
                })?;
            }
        }
    }
    // branch.oid and others ignored
    Ok(())
}

fn count_stashes(output: &str) -> usize {
    output.lines().filter(|l| !l.trim().is_empty()).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_command_timeout() {
        let start = Instant::now();
        let err = run_process_with_timeout(
            Command::new("sh").arg("-c").arg("sleep 5"),
            Duration::from_secs(1),
        )
        .unwrap_err();
        match err {
            GimError::Timeout(_) => {}
            other => panic!("expected Timeout, got {other:?}"),
        }
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn test_parse_clean_repo() {
        let input = "\
# branch.oid 1234567890abcdef
# branch.head main
# branch.upstream origin/main
# branch.ab +0 -0
";
        let status = parse_porcelain_v2(input).unwrap();
        assert_eq!(status.branch, Branch::Named("main".to_string()));
        assert!(status.has_upstream);
        assert_eq!(status.ahead, 0);
        assert_eq!(status.behind, 0);
        assert!(!status.is_dirty());
        assert!(status.is_clean());
    }

    #[test]
    fn test_parse_ahead_behind_and_dirty() {
        let input = "\
# branch.oid 1234567890abcdef
# branch.head feat/test
# branch.upstream origin/feat/test
# branch.ab +3 -2
1 M. N... 100644 100644 100644 aaa bbb src/main.rs
1 .M N... 100644 100644 100644 ccc ddd README.md
? untracked.txt
";
        let status = parse_porcelain_v2(input).unwrap();
        assert_eq!(status.ahead, 3);
        assert_eq!(status.behind, 2);
        assert_eq!(status.staged, 1);
        assert_eq!(status.unstaged, 1);
        assert_eq!(status.untracked, 1);
        assert!(!status.is_clean());
    }

    #[test]
    fn test_parse_detached_head() {
        let input = "\
# branch.oid 1234567890abcdef
# branch.head (detached)
";
        let status = parse_porcelain_v2(input).unwrap();
        assert_eq!(status.branch, Branch::Detached);
        assert!(!status.is_clean());
    }

    #[test]
    fn test_parse_no_upstream() {
        let input = "\
# branch.oid 1234567890abcdef
# branch.head local-only
";
        let status = parse_porcelain_v2(input).unwrap();
        assert_eq!(status.branch, Branch::Named("local-only".to_string()));
        assert!(!status.has_upstream);
        assert!(!status.is_clean());
    }

    #[test]
    fn test_parse_initial_empty_repo() {
        let input = "\
# branch.oid (initial)
# branch.head main
";
        let status = parse_porcelain_v2(input).unwrap();
        assert_eq!(status.branch, Branch::Named("main".to_string()));
        assert!(!status.has_upstream);
    }

    #[test]
    fn test_parse_unmerged_conflict() {
        let input = "\
# branch.oid 1234567890abcdef
# branch.head main
# branch.upstream origin/main
# branch.ab +0 -0
u UU N... 100644 100644 100644 100644 aaa bbb ccc conflicted.txt
";
        let status = parse_porcelain_v2(input).unwrap();
        assert_eq!(status.conflicts, 1);
        assert!(!status.is_clean());
    }
}
