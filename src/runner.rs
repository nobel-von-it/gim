use crate::GimError;
use crate::config::Config;
use crate::git::{self, PullResult, RepoStatus};
use std::path::PathBuf;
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
struct RepoTask {
    path: PathBuf,
    foreign: bool,
}

fn build_tasks(repos: &[PathBuf], user_names: &[String], include_foreign: bool) -> Vec<RepoTask> {
    repos
        .iter()
        .map(|path| RepoTask {
            path: path.clone(),
            foreign: !git::is_own_repo(path, user_names),
        })
        .filter(|task| include_foreign || !task.foreign)
        .collect()
}

#[derive(Debug, Clone)]
pub struct RepoReport {
    pub path: PathBuf,
    pub state: CheckState,
    pub foreign: bool,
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
    user_names: &[String],
    include_foreign: bool,
) -> Vec<RepoReport> {
    let tasks = build_tasks(repos, user_names, include_foreign);
    run_parallel(&tasks, jobs, move |task| check_one(task, fetch, timeout))
}

fn check_one(task: &RepoTask, fetch: bool, timeout: Duration) -> RepoReport {
    let path = &task.path;
    if !path.exists() {
        return RepoReport {
            path: path.clone(),
            state: CheckState::Missing,
            foreign: task.foreign,
        };
    }
    if fetch {
        match git::fetch_quiet(path, timeout) {
            Ok(()) => {}
            Err(GimError::Timeout(msg)) => {
                return RepoReport {
                    path: path.clone(),
                    state: CheckState::Timeout(msg),
                    foreign: task.foreign,
                };
            }
            Err(e) => {
                return RepoReport {
                    path: path.clone(),
                    state: CheckState::Error(e.to_string()),
                    foreign: task.foreign,
                };
            }
        }
    }
    match git::read_repo_status(path) {
        Ok(status) => RepoReport {
            path: path.clone(),
            state: CheckState::Status(status),
            foreign: task.foreign,
        },
        Err(GimError::Timeout(msg)) => RepoReport {
            path: path.clone(),
            state: CheckState::Timeout(msg),
            foreign: task.foreign,
        },
        Err(GimError::Git(msg)) => RepoReport {
            path: path.clone(),
            state: CheckState::Error(msg),
            foreign: task.foreign,
        },
        Err(e) => RepoReport {
            path: path.clone(),
            state: CheckState::Error(e.to_string()),
            foreign: task.foreign,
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
    pub foreign: bool,
}

impl PullReport {
    pub fn is_problem(&self) -> bool {
        !matches!(self.state, PullState::Updated { .. } | PullState::UpToDate)
    }
    pub fn is_up_to_date(&self) -> bool {
        matches!(self.state, PullState::UpToDate)
    }
}

pub fn run_pull(repos: &[PathBuf], config: &Config, include_foreign: bool) -> Vec<PullReport> {
    let tasks = build_tasks(repos, &config.user_names, include_foreign);
    let timeout = Duration::from_secs(config.timeout_secs);
    run_parallel(&tasks, config.jobs, move |task| pull_one(task, timeout))
}

fn pull_one(task: &RepoTask, timeout: Duration) -> PullReport {
    let path = &task.path;
    if !path.exists() {
        return PullReport {
            path: path.clone(),
            state: PullState::Missing,
            foreign: task.foreign,
        };
    }

    let status = match git::read_repo_status(path) {
        Ok(s) => s,
        Err(GimError::Timeout(msg)) => {
            return PullReport {
                path: path.clone(),
                state: PullState::Timeout(msg),
                foreign: task.foreign,
            };
        }
        Err(e) => {
            return PullReport {
                path: path.clone(),
                state: PullState::Error(e.to_string()),
                foreign: task.foreign,
            };
        }
    };

    if status.is_dirty() {
        return PullReport {
            path: path.clone(),
            state: PullState::Skipped("dirty".to_string()),
            foreign: task.foreign,
        };
    }
    if matches!(status.branch, git::Branch::Detached) {
        return PullReport {
            path: path.clone(),
            state: PullState::Skipped("detached".to_string()),
            foreign: task.foreign,
        };
    }
    if !status.has_upstream {
        return PullReport {
            path: path.clone(),
            state: PullState::Skipped("no-upstream".to_string()),
            foreign: task.foreign,
        };
    }

    match git::pull_ff_only(path, timeout) {
        Ok(PullResult::Updated { commits }) => PullReport {
            path: path.clone(),
            state: PullState::Updated { commits },
            foreign: task.foreign,
        },
        Ok(PullResult::UpToDate) => PullReport {
            path: path.clone(),
            state: PullState::UpToDate,
            foreign: task.foreign,
        },
        Err(GimError::Timeout(msg)) => PullReport {
            path: path.clone(),
            state: PullState::Timeout(msg),
            foreign: task.foreign,
        },
        Err(GimError::Git(msg)) => {
            if msg == "diverged" || msg.contains("diverged") {
                PullReport {
                    path: path.clone(),
                    state: PullState::Diverged,
                    foreign: task.foreign,
                }
            } else if msg.starts_with("auth/network error") {
                PullReport {
                    path: path.clone(),
                    state: PullState::AuthNetwork(msg),
                    foreign: task.foreign,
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
                        path: path.clone(),
                        state: PullState::AuthNetwork(msg),
                        foreign: task.foreign,
                    }
                } else {
                    PullReport {
                        path: path.clone(),
                        state: PullState::Error(msg),
                        foreign: task.foreign,
                    }
                }
            }
        }
        Err(e) => PullReport {
            path: path.clone(),
            state: PullState::Error(e.to_string()),
            foreign: task.foreign,
        },
    }
}

fn run_parallel<T, F>(tasks: &[RepoTask], jobs: usize, f: F) -> Vec<T>
where
    T: Send + 'static,
    F: Fn(&RepoTask) -> T + Sync + Send,
{
    let jobs = jobs.max(1).min(tasks.len().max(1));
    let results: Arc<Mutex<Vec<Option<T>>>> =
        Arc::new(Mutex::new((0..tasks.len()).map(|_| None).collect()));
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
                        if *guard >= tasks.len() {
                            break;
                        }
                        let i = *guard;
                        *guard += 1;
                        i
                    };

                    let task = &tasks[idx];
                    let report = f(task);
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
