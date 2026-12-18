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
user_names = ["nobel-von-it", "nimirus"]
ignore = ["/srv/work/old-legacy"]
ignore_dirs = [".cache", "node_modules", "target", ".local"]
timeout_secs = 15
jobs = 8
```

- `roots` — existing directories to scan recursively for `.git` (either a directory or a worktree file).
- `repos` — existing repositories registered explicitly (merged with scanned ones by `gim scan`).
- `user_names` — git host usernames considered "ours" (owner of the first path segment in a remote URL). Defaults to `git config --global user.name`; use `gim users` to edit.
- `ignore` — existing absolute repository paths to exclude.
- `ignore_dirs` — directory names to skip during traversal.
- `timeout_secs` — timeout for network operations (`fetch`, `pull`).
- `jobs` — maximum number of parallel checks.

Paths in `roots`, `repos` and `ignore` must exist on disk; `gim init`, config parsing and `gim ignore <path>` fail with exit code `2` on missing paths. `roots` and `repos` must be directories. Relative paths (including `../`) are resolved against the current working directory and stored as absolute paths.

`gim add <path>` checks that the path is a git repository, adds it to `repos` in the config and to the cache. `gim ignore <path>` adds a path to `ignore` and removes it from the cache.

The normal output is grouped into `clean`, `dirty` and `foreign` sections (separated by a blank line), sorted by repository name and aligned on the longest name. If a line does not fit, badge names are shortened first (`dirty` → `d`, `no-upstream` → `no-u`, `foreign` → `f`), then the path is truncated with `...`. If even a short path will not fit, the name column is dropped for all lines and alignment switches to paths; the branch name is shortened only as a final step. In a real terminal the width is taken from `stty size` (`$COLUMNS` can be stale and is only a fallback); for piped output `$COLUMNS` is used when set, otherwise output is treated as wide so full paths are preserved. One column is left unused so a full line never triggers terminal auto-wrap. `--quiet`, `--short` and `--paths` are unaffected.

By default `gim check` and `gim pull` skip repositories whose remotes belong to someone else (for example a cloned `neovim` source): they are not checked, not counted as problems and not printed. Local-only repositories (no remotes) are always treated as ours. If `user_names` is empty, nothing is filtered. Pass `-a, --all` to include foreign repositories; they are marked with the `foreign` badge. `gim users add <name>` / `gim users remove <name>` / `gim users list` edit the owner list.

## Commands and flags

```text
gim                     Check cached repositories (default command)
gim check               Check cached repositories
  -a, --all             Show clean and foreign repositories as well
  -f, --fetch           Fetch remotes before checking status
  -q, --quiet           Print nothing; return exit code only
      --short           Print only the number of problem repositories
      --paths           Print only absolute paths of problem repositories
gim info [--fetch] <name>  Show full state of one cached repository by name
gim pull                Safe pull (clean repos only, ff-only)
  -a, --all             Include up-to-date and foreign repositories
  -q, --quiet           Print nothing; return exit code only
      --short           Print only the number of problem repositories
      --paths           Print only absolute paths of problem repositories
gim scan                Rescan roots and update the cache
gim init <root>...      Create a config with the given roots
gim add <path>          Add an existing git repo to config and cache
gim users [list]        Show owner names used by the default filter
gim users add|remove <name>...  Edit owner names
gim ignore <path>       Exclude a path from checks
gim help                Show help
gim --help              Show help
gim --version           Print version
```

`gim info <name>` looks up a cached repository by its directory name and prints its path, owner, `HEAD`, branch, upstream, ahead/behind counts, detailed change counters, stash count and remotes. It includes foreign repositories too. An unknown or ambiguous name is an argument error (exit code `2`). Add `-f, --fetch` to refresh remote-tracking refs before showing the state.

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
