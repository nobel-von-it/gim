# TESTS.md — Спецификация тестов для `gim`

Этот документ задаёт точный список тестов, которые обязаны существовать и проходить (`cargo test`).
Агент не имеет права пропускать тесты, помечать их `#[ignore]` или ослаблять проверки (`assert`), чтобы «подогнать» под баг.

---

## Общие правила написания тестов

1. **Полная изоляция окружения:**
   * Все интеграционные тесты работают во временных директориях (`std::env::temp_dir().join(format!("gim_test_{}_{}", std::process::id(), counter))`) и удаляют их в конце (через RAII-структуру `TempDir` с `impl Drop`).
   * Никогда не читать и не перезаписывать реальные `~/.config/gim` и `~/.cache/gim`. В тестах передавать пути явно или переопределять `XDG_CONFIG_HOME` / `XDG_CACHE_HOME`.
   * Никаких запросов в интернет. Для тестов `fetch` и `pull` использовать локальный `git init --bare` в качестве `origin`.
2. **Обязательная настройка тестовых Git-репозиториев:**
   * Создавать репы с явной веткой: `git init -b main`.
   * В каждой тестовой репе сразу задавать локального автора, иначе `git commit` упадёт в чистом окружении:
     ```bash
     git config user.name "Test User"
     git config user.email "test@example.com"
     ```

---

## 1. Unit-тесты: `config.rs`

1. **`test_parse_valid_config`**
   * **Вход:** строка TOML с `roots = ["~/code", "/tmp/work"]`, `ignore = ["/tmp/work/old"]`, `ignore_dirs = [".cache", "target"]`, `timeout_secs = 20`, `jobs = 4`, плюс комментарии `# ...` и пустые строки.
   * **Ожидание:** все поля распарсены точно; `~/code` развёрнут в `<HOME>/code`.
2. **`test_parse_minimal_config_defaults`**
   * **Вход:** только `roots = ["/tmp/code"]`.
   * **Ожидание:** `ignore` пустой, `ignore_dirs` содержит дефолтный список (`.cache`, `node_modules`, `target`, `.local`), `timeout_secs == 15`, `jobs == 8`.
3. **`test_parse_invalid_config_returns_err`**
   * **Вход:** битый синтаксис (`roots = ["/tmp/code"` без закрывающей скобки или `timeout_secs = "abc"`).
   * **Ожидание:** возвращается `Err(GimError::Config(...))`, без паники.

---

## 2. Интеграционные тесты: `scanner.rs`

Подготовка файловой структуры во временной папке `root/`:
* `root/repo_normal/.git/` (обычная директория `.git`)
* `root/repo_normal/nested_repo/.git/` (вложенный репозиторий — **не должен** попасть в результат, так как спуск прекращается на `repo_normal`)
* `root/repo_worktree/.git` (обычный **файл** с текстом `gitdir: /some/path`)
* `root/node_modules/some_pkg/.git/` (внутри `ignore_dirs`)
* `root/ignored_repo/.git/` (путь указан в `config.ignore`)
* `root/broken_link` -> симлинк на несуществующий путь `/nonexistent/path/12345`

Тесты:
1. **`test_scanner_finds_valid_repos_and_skips_ignored`**
   * **Ожидание:** найдены ровно 2 пути: `root/repo_normal` и `root/repo_worktree`.
   * `nested_repo`, `node_modules/some_pkg`, `ignored_repo` отсутствуют.
   * Битый симлинк `broken_link` не вызывает панику и не прерывает сканирование.
2. **`test_scanner_cache_write_and_read`**
   * **Действие:** записать результат в кэш-файл, затем прочитать обратно.
   * **Ожидание:** список отсортирован по алфавиту, без дубликатов, совпадает с исходным.
3. **`test_scanner_missing_root_does_not_panic`**
   * **Вход:** в `roots` указана несуществующая директория `/tmp/definitely_missing_gim_dir`.
   * **Ожидание:** сканер не паникует (пропускает или возвращает контролируемую ошибку/предупреждение).

---

## 3. Unit-тесты: `git.rs` (Парсер `porcelain=v2`)

Проверять функцию парсинга напрямую на строковых фикстурах (без запуска `git`):

1. **`test_parse_clean_repo`**
   * **Вход:**
     ```text
     # branch.oid 1234567890abcdef
     # branch.head main
     # branch.upstream origin/main
     # branch.ab +0 -0
     ```
   * **Ожидание:** `branch = Named("main")`, `has_upstream = true`, `ahead = 0`, `behind = 0`, `dirty = false`, `is_clean() == true`.

2. **`test_parse_ahead_behind_and_dirty`**
   * **Вход:**
     ```text
     # branch.oid 1234567890abcdef
     # branch.head feat/test
     # branch.upstream origin/feat/test
     # branch.ab +3 -2
     1 M. N... 100644 100644 100644 aaa bbb src/main.rs
     1 .M N... 100644 100644 100644 ccc ddd README.md
     ? untracked.txt
     ```
   * **Ожидание:** `ahead == 3`, `behind == 2`, `staged == 1`, `unstaged == 1`, `untracked == 1`, `is_clean() == false`.

3. **`test_parse_detached_head`**
   * **Вход:**
     ```text
     # branch.oid 1234567890abcdef
     # branch.head (detached)
     ```
   * **Ожидание:** `branch = Detached`, `is_clean() == false`.

4. **`test_parse_no_upstream`**
   * **Вход:**
     ```text
     # branch.oid 1234567890abcdef
     # branch.head local-only
     ```
   * **Ожидание:** `branch = Named("local-only")`, `has_upstream = false`, `is_clean() == false`.

5. **`test_parse_initial_empty_repo`**
   * **Вход:**
     ```text
     # branch.oid (initial)
     # branch.head main
     ```
   * **Ожидание:** парсинг успешен, `branch = Named("main")`, `has_upstream = false`.

6. **`test_parse_unmerged_conflict`**
   * **Вход:** строка, начинающаяся с `u UU ...`.
   * **Ожидание:** `conflicts == 1`, `is_clean() == false`.

---

## 4. Интеграционные тесты: `gim check`, флаги и Exit Codes

Запускать скомпилированный бинарник (`env!("CARGO_BIN_EXE_gim")`) или публичную функцию CLI:

1. **`test_check_all_clean_exit_0`**
   * **Setup:** 1 репозиторий с коммитом, привязанный к локальному `origin.git`, всё запушено.
   * **Действие:** `gim check`.
   * **Ожидание:** exit code `0`, stdout пустой (чистые скрыты).
   * **Действие:** `gim check --all`.
   * **Ожидание:** exit code `0`, в stdout есть имя/путь репозитория.

2. **`test_check_dirty_and_stash_exit_1`**
   * **Setup:**
     * `repo_dirty`: создан untracked-файл `foo.txt`.
     * `repo_stash`: изменен файл и сделан `git stash push -m "wip"`.
   * **Действие:** `gim check`.
   * **Ожидание:** exit code `1`; в stdout для `repo_dirty` указан `dirty`, для `repo_stash` указан `stash:1`.

3. **`test_check_script_flags`**
   * На том же окружении (2 проблемных репы):
   * `gim check --quiet`: exit code `1`, stdout **строго пустой**.
   * `gim check --short`: exit code `1`, stdout равен `"2\n"`.
   * `gim check --paths`: exit code `1`, stdout содержит ровно 2 строки с абсолютными путями к `repo_dirty` и `repo_stash`.

4. **`test_check_missing_cached_repo`**
   * **Setup:** в кэше записан путь к репозиторию, который затем удалён с диска.
   * **Действие:** `gim check`.
   * **Ожидание:** программа не паникует, в выводе помечает путь как `missing`, exit code `1`.

---

## 5. Интеграционные тесты: `gim check -f` и `gim pull`

Общий setup для каждого теста в этом блоке:
* `origin.git` (`git init --bare -b main`)
* `clone_a` (`git clone origin.git clone_a`, первый коммит `init`, `git push -u origin main`)
* `clone_b` (`git clone origin.git clone_b`)
* В кэше `gim` зарегистрирован только `clone_b`.

Тесты:

1. **`test_check_with_fetch_detects_behind`**
   * **Действие:** в `clone_a` сделать новый коммит и `git push`.
   * Запустить `gim check` (без `-f`) на `clone_b` -> exit code `0` (офлайн ещё не знает о коммите).
   * Запустить `gim check -f` на `clone_b` -> exit code `1`, в выводе `clone_b` помечен как `↓1` (behind 1).

2. **`test_pull_fast_forward_success`**
   * **Действие:** в `clone_a` сделать 2 коммита и `git push`. Запустить `gim pull` на `clone_b`.
   * **Ожидание:** exit code `0`, в выводе `updated` (`+2`), `git rev-parse HEAD` в `clone_b` совпадает с `clone_a`.
   * Повторный `gim pull` -> exit code `0`, stdout пустой (`up-to-date` скрыт без `-a`).

3. **`test_pull_skips_dirty_repo`**
   * **Действие:** в `clone_a` сделать коммит и `git push`. В `clone_b` изменить отслеживаемый файл без коммита. Запустить `gim pull`.
   * **Ожидание:** exit code `1`, в выводе `skipped` (причина `dirty`), локальные правки в `clone_b` не потеряны, `HEAD` в `clone_b` не изменился.

4. **`test_pull_refuses_diverged_branch`**
   * **Действие:** в `clone_a` сделать коммит `A` и `git push`. В `clone_b` сделать другой коммит `B` (не пушить). Запустить `gim pull`.
   * **Ожидание:** exit code `1`, в выводе `diverged`, merge-коммит не создан, `HEAD` в `clone_b` остался на коммите `B`.

5. **`test_command_timeout`**
   * **Действие:** вызвать внутреннюю функцию запуска команды с таймаутом `1s` на команде `sleep 5` (или аналоге).
   * **Ожидание:** функция возвращает `Err(GimError::Timeout)` быстрее чем за 2 секунды, дочерний процесс убит.
