# gim

A lightweight CLI radar for local Git repositories. It scans configured root directories, caches repository paths, checks their state in parallel, and performs safe `git pull --ff-only` updates.

## Requirements

- Stable Rust (edition 2024).
- System `git`.
- No external Rust crates.

## Quick start

Create a config with your root directories, scan them, and check the cached repositories:

```sh
gim init ~/code ~/work
gim add ~/code/special-project   # register one repo explicitly
gim scan
gim
```

Running `gim` without arguments is the same as `gim check`.

## Configuration

Config path: `$XDG_CONFIG_HOME/gim/config.toml` or `~/.config/gim/config.toml`.
Cache path: `$XDG_CACHE_HOME/gim/repos` or `~/.cache/gim/repos`.

Example `config.toml`:

```toml
roots = ["~/code", "/srv/work"]
repos = ["~/code/special-project"]
ignore = ["/srv/work/old-legacy"]
ignore_dirs = [".cache", "node_modules", "target", ".local"]
timeout_secs = 15
jobs = 8
```

- `roots` — existing directories to scan recursively for `.git` (either a directory or a worktree file).
- `repos` — existing repositories registered explicitly (merged with scanned ones by `gim scan`).
- `ignore` — existing absolute repository paths to exclude.
- `ignore_dirs` — directory names to skip during traversal.
- `timeout_secs` — timeout for network operations (`fetch`, `pull`).
- `jobs` — maximum number of parallel checks.

Paths in `roots`, `repos` and `ignore` must exist on disk; `gim init`, config parsing and `gim ignore <path>` fail with exit code `2` on missing paths. `roots` and `repos` must be directories. Relative paths (including `../`) are resolved against the current working directory and stored as absolute paths.

`gim add <path>` checks that the path is a git repository, adds it to `repos` in the config and to the cache. `gim ignore <path>` adds a path to `ignore` and removes it from the cache.

## Commands and flags

```text
gim                     Check cached repositories (default command)
gim check               Check cached repositories
  -a, --all             Show clean repositories as well
  -f, --fetch           Fetch remotes before checking status
  -q, --quiet           Print nothing; return exit code only
      --short           Print only the number of problem repositories
      --paths           Print only absolute paths of problem repositories
gim pull                Safe pull (clean repos only, ff-only)
  -a, --all             Show up-to-date repositories as well
  -q, --quiet           Print nothing; return exit code only
      --short           Print only the number of problem repositories
      --paths           Print only absolute paths of problem repositories
gim scan                Rescan roots and update the cache
gim init <root>...      Create a config with the given roots
gim add <path>          Add an existing git repo to config and cache
gim ignore <path>       Exclude a path from checks
gim help                Show help
gim --help              Show help
gim --version           Print version
```

Exit codes:

- `0` — no problems found;
- `1` — problems found (`dirty`, `ahead`/`behind`, `stash`, `no-upstream`, `detached`, `missing`, network errors);
- `2` — configuration, argument, or I/O error.

## Integrations

### Prompt / status bar

```sh
count=$(gim check --short 2>/dev/null || true)
[ -n "$count" ] && [ "$count" -gt 0 ] && printf 'gim:%s ' "$count"
```

### Pick a repository with fzf

```sh
repo=$(gim --paths | fzf --prompt 'gim> ' --preview 'git -C {} status --short --branch')
[ -n "$repo" ] && cd "$repo"
```

### Daily check

```sh
gim check -f || echo 'Some repositories need attention'
```

## Safety

`gim pull` never runs on `dirty` repositories, detached `HEAD`, or repositories without an upstream; it only uses `git pull --ff-only`. Network commands have a timeout and never wait for interactive input (`GIT_TERMINAL_PROMPT=0`, `GIT_SSH_COMMAND=ssh -o BatchMode=yes`).
