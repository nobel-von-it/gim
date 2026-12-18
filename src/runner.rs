use crate::GimError;
use crate::config::Config;
use crate::git::{self, PullResult, RepoStatus};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone)]
pub enum CheckState {
    Status(RepoStatus),
    Missing,
    Error(String),
    Timeout(String),
}

#[derive(Debug, Clone)]
pub struct RepoReport {
    pub path: PathBuf,
    pub state: CheckState,
}

impl RepoReport {
    pub fn is_problem(&self) -> bool {
        match &self.state {
            CheckState::Status(s) => !s.is_clean(),
            CheckState::Missing => true,
            CheckState::Error(_) => true,
            CheckState::Timeout(_) => true,
        }
    }
}

pub fn run_check(
    repos: &[PathBuf],
    jobs: usize,
    fetch: bool,
    timeout: Duration,
) -> Vec<RepoReport> {
    run_parallel(repos, jobs, move |path| check_one(path, fetch, timeout))
}

fn check_one(path: &Path, fetch: bool, timeout: Duration) -> RepoReport {
    if !path.exists() {
        return RepoReport {
            path: path.to_path_buf(),
            state: CheckState::Missing,
        };
    }
    if fetch {
        match git::fetch_quiet(path, timeout) {
            Ok(()) => {}
            Err(GimError::Timeout(msg)) => {
                return RepoReport {
                    path: path.to_path_buf(),
                    state: CheckState::Timeout(msg),
                };
            }
            Err(e) => {
                return RepoReport {
                    path: path.to_path_buf(),
                    state: CheckState::Error(e.to_string()),
                };
            }
        }
    }
    match git::read_repo_status(path) {
        Ok(status) => RepoReport {
            path: path.to_path_buf(),
            state: CheckState::Status(status),
        },
        Err(GimError::Timeout(msg)) => RepoReport {
            path: path.to_path_buf(),
            state: CheckState::Timeout(msg),
        },
        Err(GimError::Git(msg)) => RepoReport {
            path: path.to_path_buf(),
            state: CheckState::Error(msg),
        },
        Err(e) => RepoReport {
            path: path.to_path_buf(),
            state: CheckState::Error(e.to_string()),
        },
    }
}

#[derive(Debug, Clone)]
pub enum PullState {
    Updated { commits: usize },
    UpToDate,
    Skipped(String),
    Diverged,
    Timeout(String),
    AuthNetwork(String),
    Missing,
    Error(String),
}

#[derive(Debug, Clone)]
pub struct PullReport {
    pub path: PathBuf,
    pub state: PullState,
}

impl PullReport {
    pub fn is_problem(&self) -> bool {
        !matches!(self.state, PullState::Updated { .. } | PullState::UpToDate)
    }
    pub fn is_up_to_date(&self) -> bool {
        matches!(self.state, PullState::UpToDate)
    }
}

pub fn run_pull(repos: &[PathBuf], config: &Config) -> Vec<PullReport> {
    let timeout = Duration::from_secs(config.timeout_secs);
    run_parallel(repos, config.jobs, move |path| pull_one(path, timeout))
}

fn pull_one(path: &Path, timeout: Duration) -> PullReport {
    if !path.exists() {
        return PullReport {
            path: path.to_path_buf(),
            state: PullState::Missing,
        };
    }

    let status = match git::read_repo_status(path) {
        Ok(s) => s,
        Err(GimError::Timeout(msg)) => {
            return PullReport {
                path: path.to_path_buf(),
                state: PullState::Timeout(msg),
            };
        }
        Err(e) => {
            return PullReport {
                path: path.to_path_buf(),
                state: PullState::Error(e.to_string()),
            };
        }
    };

    if status.is_dirty() {
        return PullReport {
            path: path.to_path_buf(),
            state: PullState::Skipped("dirty".to_string()),
        };
    }
    if matches!(status.branch, git::Branch::Detached) {
        return PullReport {
            path: path.to_path_buf(),
            state: PullState::Skipped("detached".to_string()),
        };
    }
    if !status.has_upstream {
        return PullReport {
            path: path.to_path_buf(),
            state: PullState::Skipped("no-upstream".to_string()),
        };
    }

    match git::pull_ff_only(path, timeout) {
        Ok(PullResult::Updated { commits }) => PullReport {
            path: path.to_path_buf(),
            state: PullState::Updated { commits },
        },
        Ok(PullResult::UpToDate) => PullReport {
            path: path.to_path_buf(),
            state: PullState::UpToDate,
        },
        Err(GimError::Timeout(msg)) => PullReport {
            path: path.to_path_buf(),
            state: PullState::Timeout(msg),
        },
        Err(GimError::Git(msg)) => {
            if msg == "diverged" || msg.contains("diverged") {
                PullReport {
                    path: path.to_path_buf(),
                    state: PullState::Diverged,
                }
            } else if msg.starts_with("auth/network error") {
                PullReport {
                    path: path.to_path_buf(),
                    state: PullState::AuthNetwork(msg),
                }
            } else {
                // fallback: classify common network/auth messages
                let lower = msg.to_lowercase();
                if lower.contains("could not resolve")
                    || lower.contains("connection")
                    || lower.contains("authentication")
                    || lower.contains("permission denied")
                    || lower.contains("network")
                {
                    PullReport {
                        path: path.to_path_buf(),
                        state: PullState::AuthNetwork(msg),
                    }
                } else {
                    PullReport {
                        path: path.to_path_buf(),
                        state: PullState::Error(msg),
                    }
                }
            }
        }
        Err(e) => PullReport {
            path: path.to_path_buf(),
            state: PullState::Error(e.to_string()),
        },
    }
}

fn run_parallel<T, F>(repos: &[PathBuf], jobs: usize, f: F) -> Vec<T>
where
    T: Send + 'static,
    F: Fn(&Path) -> T + Sync + Send,
{
    let jobs = jobs.max(1).min(repos.len().max(1));
    let results: Arc<Mutex<Vec<Option<T>>>> =
        Arc::new(Mutex::new((0..repos.len()).map(|_| None).collect()));
    let next_index = Arc::new(Mutex::new(0usize));
    let f = Arc::new(f);

    thread::scope(|scope| {
        for _ in 0..jobs {
            let next_index = Arc::clone(&next_index);
            let results = Arc::clone(&results);
            let f = Arc::clone(&f);
            scope.spawn(move || {
                loop {
                    let idx = {
                        let mut guard = match next_index.lock() {
                            Ok(g) => g,
                            Err(poisoned) => poisoned.into_inner(),
                        };
                        if *guard >= repos.len() {
                            break;
                        }
                        let i = *guard;
                        *guard += 1;
                        i
                    };

                    let path = &repos[idx];
                    let report = f(path);
                    let mut out = match results.lock() {
                        Ok(g) => g,
                        Err(poisoned) => poisoned.into_inner(),
                    };
                    out[idx] = Some(report);
                }
            });
        }
    });

    let mut guard = match results.lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };
    let mut out = Vec::with_capacity(guard.len());
    for slot in guard.iter_mut() {
        if let Some(report) = slot.take() {
            out.push(report);
        }
    }
    out
}
