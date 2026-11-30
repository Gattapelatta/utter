# Utter для Windows: остров и ИИ-агенты — план реализации

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans (пользователь выбрал Native) to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Собрать и по возможности проверить без компьютера пользователя установщик Utter для Windows 10/11 x64: плавающий остров (вариант B), Claude Code и Codex, без диктовки.

**Architecture:** Правила (наведение, место, выбор окна, хуки) — чистые функции с тестами на обеих системах; вызовы Win32 собраны в небольших модулях под `cfg(windows)`. Помощник и Utter общаются тем же протоколом `v: 1`, меняется только канал: Unix-сокет на Mac, именованный канал на Windows. Один признак `dictation` убирает диктовку из запуска, меню и страниц.

**Tech Stack:** Rust (Tauri 2.12, tokio, `windows-sys` 0.61), React + TypeScript + Motion, Vitest, PowerShell, GitHub Actions, NSIS.

**Spec:** `docs/superpowers/specs/2026-12-01-windows-agents-design.md` (утверждена пользователем 2026-12-01)

## Global Constraints

- Ветка `feat/windows-agents`; коммит и `git push` после каждой задачи. Слияние в `main`, метка версии, выпуск — только с отдельного «да» пользователя. TDD, clippy без предупреждений на обеих системах.
- **Вид, движения, тексты, хуки и сокет Mac не меняются.** Ожидаемые значения в существующих тестах Mac не переписывать; при смене сигнатуры менять только вызов.
- Новая зависимость одна: `windows-sys = "0.61"`, только для Windows, с нужными `features`. Win32 — только в файлах под `cfg(windows)`; у каждого `unsafe` комментарий `SAFETY:`; дескрипторы закрываются при любом исходе.
- Остров: отступ 8 pt от рабочей области; покой 180 × 36, радиус 18; открыт — ширина 420, радиус 30 у всех углов, отступы содержимого сверху и снизу 16 pt; наведение 300 мс; запас при закрытии 8 pt; указатель раз в 100 мс. Глобального перехвата мыши нет.
- Помощник: 300 мс на подключение, проверку и отправку вместе, 110 с на ответ, код выхода всегда 0, программа консольная. Постоянная копия — `%USERPROFILE%\.utter\bin\utter-agent.exe`.
- Журналы и диагностика не содержат команд, текстов агентов и содержимого событий.
- `windows.yml`: `permissions: contents: read`, без секретов, выпусков и меток; файлы хранятся 14 дней. Кнопка `workflow_dispatch` появится только после слияния в `main`; до этого запуск — отправкой ветки или `gh run rerun`.
- Защиту Windows и антивирус не отключать и не просить об этом. Непроверенное называть непроверенным.
- Любой запуск на Mac пользователя — по правилам `CLAUDE.md`: только `pkill -x utter`, перед сборкой предупредить о Связке ключей. Тесты `#[ignore]` не запускать.

**Проверка MAC:**

```bash
export PATH="$HOME/.local/node/bin:$HOME/.cargo/bin:$HOME/.local/bin:$PATH" COREPACK_ENABLE_DOWNLOAD_PROMPT=0
pnpm test && pnpm build && cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings && cargo test --manifest-path src-tauri/Cargo.toml --lib --test utter_agent
```

**Проверка WIN** (после `git push`, в фоне; запуск появляется через несколько секунд — если `RUN` пуст, повторить; при ошибке — `gh run view "$RUN" --log-failed`):

```bash
RUN=$(gh run list --workflow windows.yml --commit "$(git rev-parse HEAD)" --json databaseId --jq '.[0].databaseId'); gh run watch "$RUN" --exit-status --compact
```

Windows-тесты на Mac не запускаются. Для них красный шаг — коммит `test(windows): …`, отправка и падение в WIN **именно по ожидаемой причине**; зелёный — коммит с кодом и успешный WIN. В каждой задаче зелёный результат означает MAC и WIN.

## Review Focus

Спецификация это подразумевает, но отдельно не проверяет; тесты добавлены в названные задачи:

1. **Помощник читает ответ с задержкой** — «Разрешить» не теряется, когда Utter закрывает свою сторону канала (Задача 3, `reply_survives_a_slow_reader`).
2. **`settings.json` с переводами строк Windows (CRLF)** — чужие настройки сохраняются, хуки ставятся один раз (Задача 4, `crlf_settings_keep_foreign_hooks`).
3. **После сна или перезапуска Проводника остров оказался под окнами** — он возвращается наверх без клика и не забирает фокус (Задача 7, `lost_overlay_styles_are_restored`).
4. **Имя пользователя попало в диагностику в другой записи пути** (`\`, `\\` в JSON, `/`, короткая форма, другой регистр) — везде `~` (Задача 11, `home_is_hidden_in_every_path_form`).
5. **Utter запущен второй раз** — остаётся один процесс, открываются настройки, агенты по-прежнему получают ответы (Задача 12, проверка `second_start`).

## Файлы

| Файл | За что отвечает |
|---|---|
| `src-tauri/src/platform.rs` | `DICTATION`, название системы, версия и номер сборки |
| `src-tauri/src/agents/wire.rs` | протокол, адрес канала, цепочка процессов (как и раньше, входит и в помощника) |
| `src-tauri/src/agents/client.rs` | сторона помощника: подключение, сроки, ответ (Unix и Windows) |
| `src-tauri/src/agents/transport.rs` | сторона Utter: приём соединений (Unix и Windows) |
| `src-tauri/src/agents/win_user.rs` | Windows: SID пользователя и процесса, список доступа канала |
| `src-tauri/src/agents/helper_copy.rs` | постоянная копия помощника и её замена |
| `src-tauri/src/agents/win_host.rs` | Windows: список окон, вывод окна вперёд |
| `src-tauri/src/app/island_rules.rs` | чистые правила острова: место, зоны, выдержка 300 мс, полный экран |
| `src-tauri/src/app/win.rs` | Windows: указатель, мониторы, стили и показ окна |
| `.github/workflows/windows.yml`, `scripts/windows/smoke.ps1` | сборка и проверка установленной программы |
| `docs/qa/windows-checklist.md` | проверка пользователем, простыми словами |

---

### Task 1: Две разведки на GitHub — до кода приложения

Код одноразовый: ветка `spike/windows-ci` от `feat/windows-agents`, **никогда не сливается**. В рабочую ветку попадают только результаты.

**Files:**
- Create (только в `spike/windows-ci`): `.github/workflows/spike.yml`, `spike/desktop.ps1`, `spike/shells.ps1`, `spike/echo-hook/` (Rust без зависимостей)
- Modify (в `feat/windows-agents`): спецификация — новый раздел «9. Итоги разведок»

**Interfaces:**
- Produces: значение `DESKTOP` (`yes` / `partial: <что не работает>` / `no`) для Задачи 12; таблица `CODEX_FORMS` (вид пути → проверенная форма команды или «нет») для Задачи 5.

- [ ] **Step 1: Рабочий стол.** `desktop.ps1` на `windows-latest` открывает окно WinForms с `TransparencyKey` поверх яркого окна, делает снимок, через `SendInput` нажимает кнопку. Записывает в JSON: видны ли цвет фона в прозрачной части и цвет кнопки, дошёл ли щелчок, имя сеанса, масштаб, активное окно. Прозрачность самого WebView2 это не доказывает — её проверит Задача 12.
- [ ] **Step 2: Оболочки Codex.** `echo-hook.exe codex-hook Stop` читает весь stdin, ждёт 500 мс, печатает JSON с SHA-256 входа и аргументами, завершается с кодом 0. `shells.ps1` копирует его в `<корень>\.utter\bin\utter-agent.exe` для корней `C:\spike\me`, `C:\spike\Ivan Petrov`, `C:\spike\Иван`, `C:\spike\Иван Петров`. Вход — JSON с «Привет, проверка».
- [ ] **Step 3: Запуск как в Codex** (коммит `8fe26467…`, `command_runner.rs`), через небольшой запускающий код на Rust с `CREATE_NO_WINDOW` и `raw_arg` для cmd:
  - cmd: `/C` и `/c`, затем сырой аргумент `"<команда>"`;
  - `powershell.exe` и `pwsh.exe`: `-NoProfile -Command`, команда + `\nif ($?) { exit 0 }\nif ($LASTEXITCODE) { exit $LASTEXITCODE }\nexit 1`;
  - Git Bash (`C:\Program Files\Git\bin\bash.exe`): `-c <команда>`.

  Кандидаты: (1) полный путь с `/`, без кавычек; (2) то же с путём из `GetShortPathNameW`. Проверка пройдена только при верных SHA-256 и аргументах, ожидании ≥ 500 мс, коде 0 и отсутствии лишнего вывода.
- [ ] **Step 4: Запустить.** Workflow: `on: push` для этой ветки, `contents: read`, результаты — файлом `spike-results`. `git push -u origin spike/windows-ci`, дождаться запуска, `gh run download` в новую пустую папку в scratchpad, открыть снимок и оба JSON. Проверить, что проверка умеет падать: намеренно неверная команда `"<путь>" codex-hook Stop` в PowerShell должна дать FAIL.
- [ ] **Step 5: Решить.** Записать в раздел 9 ссылку на запуск, `DESKTOP` и полную таблицу `CODEX_FORMS`.
  - Обычный путь `C:\spike\me` не прошёл во всех оболочках → **остановить выполнение плана и спросить пользователя про Codex** (спецификация §5.4).
  - Не прошёл другой вид пути → для него «нет»: хук не пишем, Utter показывает причину.
  - `DESKTOP` не `yes` → сообщить пользователю, какие проверки выпадают, и продолжать.
- [ ] **Step 6: Commit** (в `feat/windows-agents`, только документ) `docs(windows): what the two probes on GitHub showed` + push.

### Task 2: Utter собирается на Windows, диктовка не запускается

**Files:**
- Create: `.github/workflows/windows.yml`, `src-tauri/src/platform.rs`, `src-tauri/src/agents/transport.rs`, `src-tauri/src/agents/client.rs`, `src-tauri/tauri.windows.conf.json`
- Modify: `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock`, `src-tauri/src/{lib,permissions,settings}.rs`, `src-tauri/src/agents/{mod,wire,service,host}.rs`, `src-tauri/src/bin/utter-agent.rs`, `src-tauri/src/app/{commands,settings_window}.rs`, `src-tauri/tests/utter_agent.rs`

**Interfaces:**
- Produces: `platform::DICTATION: bool` (= `cfg!(target_os = "macos")`); `platform::version() -> String` — `0.3.0`, а если при сборке задана `UTTER_BUILD`, то `0.3.0 (<UTTER_BUILD>)`; `AppInfo { version, os, dictation: bool }`; `start_route(dictation: bool, onboarding_done: bool, has_key: bool, accessibility: bool)`.
- Produces: `wire::home_dir() -> PathBuf` (`USERPROFILE` на Windows, иначе `HOME`); `wire::endpoint() -> std::io::Result<PathBuf>` вместо `socket_path()`.
- Produces (`client.rs`, подключается к помощнику через `#[path]`, использует `super::wire`): `pub struct SendError { pub stage: &'static str, pub code: i32 }`; `pub fn exchange(endpoint: &Path, line: &str, wants_reply: bool) -> Result<Option<Reply>, SendError>`.
- Produces (`transport.rs`): `Listener::bind(&Path) -> io::Result<Listener>`; `async fn Listener::accept(&mut self) -> io::Result<Stream>`; `type Stream` для каждой системы. `service::connection` принимает `S: AsyncRead + AsyncWrite + Unpin + Send + 'static`.

- [ ] **Step 1: Workflow.** `push` в `feat/windows-agents` и `workflow_dispatch`; `windows-latest`; действия и версии — как в `ci.yml`; порядок: `pnpm install --frozen-lockfile`, `pnpm test`, `pnpm build`, `cargo test --lib --test utter_agent`, `cargo clippy --all-targets -- -D warnings`. Отправить. Expected: WIN FAIL на Unix-коде.
- [ ] **Step 2: Write the failing tests:**

```rust
// settings_window.rs
assert_eq!(start_route(false, true, false, false), None);
assert_eq!(start_route(false, false, false, false), Some("onboarding"));
assert_eq!(start_route(true, true, false, false), Some("provider")); // Mac, как раньше
// platform.rs
assert_eq!(DICTATION, cfg!(target_os = "macos"));
assert_eq!(version_text("0.3.0", None), "0.3.0");
assert_eq!(version_text("0.3.0", Some("abc1234")), "0.3.0 (abc1234)");
```

- [ ] **Step 3: Run** `cargo test --manifest-path src-tauri/Cargo.toml --lib` — Expected: FAIL (нет `platform`, другая сигнатура `start_route`).
- [ ] **Step 4: Implement.**
  - Перенести Unix-канал в `client.rs` и `transport.rs` без изменения поведения. Windows пока возвращает `ErrorKind::Unsupported`. `exec` в `codex()` оставить под `cfg(unix)`: старой схемы `notify` на Windows нет.
  - Права Unix и ссылки — под `cfg(unix)`; на Windows `write_atomic_mode` вызывает `write_atomic`. `host::activate` через `/usr/bin/open` — только для macOS; на Windows пока записывает в журнал, что не поддерживается.
  - `permissions.rs` вне Mac: `microphone() -> PermStatus::Denied`, `request_microphone() -> false`, `accessibility(_) -> false`, `open_accessibility_settings()` ничего не делает.
  - При `DICTATION == false` в `init_core` не запускать `Orchestrator::run`, пересылку уровня звука, `updates::spawn` и чтение ключа. `save_settings` уже терпит закрытый `tx`. Команды диктовки, ключей и обновлений на Windows сразу возвращают пустой ответ или ошибку `"unavailable"`: доступа к микрофону, хранилищу ключей и сети нет, даже если их вызвать напрямую.
  - Тесты именно про Unix (`writes_through_a_symlinked_settings_file`, `write_keeps_file_mode`, тесты ссылки Codex, адрес сокета, `parent_id`) — под `cfg(unix)`. Остальные тесты должны работать на обеих системах, а не отключаться. Тесты `tests/utter_agent.rs` до Задачи 3 — под `cfg(unix)`.
  - `tauri.windows.conf.json`: `bundle.targets: ["nsis"]`, `bundle.windows.webviewInstallMode: {"type":"downloadBootstrapper","silent":true}`, `bundle.windows.nsis: {"installMode":"currentUser","languages":["Russian","English"]}`.
- [ ] **Step 5: Run** MAC, затем push и WIN — Expected: PASS, 0 предупреждений.
- [ ] **Step 6: Commit** `feat(windows): Utter builds on Windows without dictation` + push.

### Task 3: Защищённый канал между помощником и Utter

**Files:**
- Create: `src-tauri/src/agents/win_user.rs`
- Modify: `src-tauri/Cargo.toml`, `src-tauri/src/agents/{mod,client,transport,wire,service}.rs`, `src-tauri/src/bin/utter-agent.rs`
- Test: Windows-модули в `transport.rs` и `win_user.rs`, `src-tauri/tests/utter_agent.rs`

**Interfaces:**
- Consumes: `exchange`, `SendError`, `Listener`, `endpoint` (Задача 2).
- Produces: `win_user::current_sid() -> io::Result<String>`; `win_user::process_sid(pid: u32) -> io::Result<String>`; `win_user::pipe_sddl(sid: &str) -> String` (= `D:P(A;;GA;;;<SID>)`); `client::server_trusted(server: io::Result<String>, own: &str) -> bool`; `wire::helper_log_path() -> Option<PathBuf>` — на Windows `%LOCALAPPDATA%\app.utter.desktop\logs\utter-agent.log`, на Mac `None`; `wire::log_line(at: &str, source: Source, event: &str, e: (&str, i32)) -> String`.
- Адрес: `\\.\pipe\app.utter.desktop.agents.<SID>` или значение `UTTER_AGENT_SOCKET`.

- [ ] **Step 1: Write the failing tests.**
  - Для обеих систем: `server_trusted(Ok("S-1-5-21-1".into()), "S-1-5-21-1")` — `true`; другой SID и `Err` — `false`. `log_line` не содержит ничего, кроме времени, агента, события, этапа и кода.
  - `#[cfg(windows)]`, каждый тест со своим именем канала:

| Тест | Ожидание |
|---|---|
| `event_arrives_whole` | JSON с кириллицей, > 64 КБ, получен без изменений |
| `twenty_at_once` | 20 одновременных `exchange` — все 20 получены |
| `reply_survives_a_slow_reader` | сервер ответил и завершил соединение, клиент читает через 500 мс → `Allow { always: false }` |
| `client_gone_is_noticed` | клиент закрыт в ожидании → чтение сервера завершается за ≤ 1 с |
| `no_utter_is_quick` | канала нет → `Err`, ≤ 400 мс |
| `stuck_server_is_quick` | сервер не читает, строка 4 МБ → `Err`, ≤ 400 мс |
| `busy_pipe_is_retried` | экземпляр занят, освобождается через 100 мс → успех |
| `busy_pipe_gives_up` | экземпляр занят всё время → `Err`, ≤ 400 мс |
| `second_owner_is_refused` | второй `Listener::bind` с тем же именем → `Err` |
| `pipe_is_only_for_this_user` | в DACL созданного канала ровно одна запись — текущий SID; наследование отключено |

  - `tests/utter_agent.rs` на Windows: настоящий помощник — событие, разрешение и ответ; без Utter — пустой вывод, код 0, ≤ 1 с вместе с запуском процесса и одна строка журнала без слова `secret-payload` из входа. Сервер с чужим SID в CI не создаётся: решение проверяет `server_trusted`.
- [ ] **Step 2: Run** push + WIN — Expected: FAIL (`Unsupported` или нет функций).
- [ ] **Step 3: Implement.**
  - **Сервер:** tokio `ServerOptions`, `first_pipe_instance(true)` только для первого экземпляра, `reject_remote_clients(true)`, дескриптор безопасности из SDDL через `create_with_security_attributes_raw`. После соединения сначала создаётся следующий экземпляр, затем `accept` возвращает текущий. После ответа — `flush` и ожидание, пока клиент закроет канал, не дольше 1 с.
  - **Клиент:** `CreateFileW` с `SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION`; `ERROR_PIPE_BUSY` — повтор каждые 10 мс в пределах общего срока. Затем `GetNamedPipeServerProcessId` → `process_sid` → `server_trusted`; только после этого отправка. Обмен идёт в отдельном потоке; главный ждёт результат отправки ≤ 300 мс, затем ответ ≤ 110 с. По истечении срока помощник завершает процесс с кодом 0.
  - **Журналы:** помощник пишет только сбои; при размере > 64 КБ файл начинается заново; ошибка записи игнорируется. Запись идёт в том же общем сроке 300 мс. Utter пишет имя и источник каждого события, например `agent event source=Claude event="Stop"`, и ошибки канала с кодом.
- [ ] **Step 4: Run** MAC и WIN — Expected: PASS, 0 предупреждений.
- [ ] **Step 5: Commit** `feat(windows): a pipe only this user can reach, with the same time limits` + push.

### Task 4: Постоянная копия помощника и Claude Code

**Files:**
- Create: `src-tauri/src/agents/helper_copy.rs`
- Modify: `src-tauri/src/agents/{mod,install,service}.rs`

**Interfaces:**
- Produces: `helper_copy::path(home: &Path) -> PathBuf` (= `home/.utter/bin/utter-agent.exe`); `enum CopyOutcome { Unchanged, Updated }`; `helper_copy::refresh(src: &Path, dst: &Path) -> Result<CopyOutcome, String>`.
- Produces (`install.rs`): `enum HookStyle { Shell, Exec }` с `HookStyle::current()` (Windows — `Exec`); `struct HookCommand { command: String, args: Option<Vec<String>> }`; `claude_hook(helper: &str, event: &str, style: HookStyle) -> HookCommand`; параметр `style: HookStyle` последним у `claude_install` и `claude_installed`. `HookSet.command: &dyn Fn(&str) -> HookCommand`.
- `service::helper_path() -> Option<String>`: на Mac прежний путь и проверка временной папки; на Windows — путь копии после `refresh`. Если обновить не удалось, но рабочая копия есть, используется она.

- [ ] **Step 1: Write the failing tests.**

```rust
// install.rs — на обеих системах
let h = r"C:\Users\Иван Петров\.utter\bin\utter-agent.exe";
let out = claude_install(None, h, HookStyle::Exec).unwrap();
let hook = &json_of(&out)["hooks"]["Stop"][0]["hooks"][0];
assert_eq!(hook["command"], h);
assert_eq!(hook["args"], json!(["claude", "Stop"]));
assert!(claude_installed(&out, h, HookStyle::Exec));
assert!(!claude_installed(&out.replace("\"Stop\"\n", "\"Other\"\n"), h, HookStyle::Exec)); // args сравниваются
assert_eq!(claude_install(Some(&out), h, HookStyle::Exec).unwrap(), out); // не дублирует
```

  - `shell_style_is_unchanged`: прежняя строка `[ -x … ] && … || true`, поля `args` нет.
  - `crlf_settings_keep_foreign_hooks`: файл с CRLF и чужим хуком `Stop` (в том числе с собственными `args`) → чужой сохранён, наш ровно один; после снятия остаётся только чужой.
  - `bom_is_kept` (`service.rs`): `apply_in` для `settings.json` с начальным `EF BB BF` подключает хуки, после включения и выключения метка на месте. Испорченный файл с BOM не меняется ни на байт.
  - Windows: `locked_file_is_left_alone` — `settings.json` открыт без общего доступа → `apply_in` возвращает `Link::Broken`, после закрытия содержимое файла прежнее.
  - `refresh_*`: нового файла нет → `Updated`; то же содержимое → `Unchanged`, время изменения прежнее; другое содержимое → `Updated`; нет исходника → `Err`, старая копия цела; оставшийся `utter-agent.old-*.exe` удаляется при следующем запуске. Windows: `refresh_replaces_a_running_helper` — работающая копия ждёт stdin, `refresh` заменяет файл, процесс жив, новый запуск использует новый файл.
- [ ] **Step 2: Run** `cargo test --manifest-path src-tauri/Cargo.toml --lib agents::`, затем push + WIN — Expected: FAIL (нет `HookStyle` и `refresh`).
- [ ] **Step 3: Implement.** BOM снимается и возвращается в `read`/`write` файлов агентов, `install.rs` получает чистый текст. Замена: полный новый файл рядом → старый в `utter-agent.old-<pid>.exe` → новый на место; если последний шаг не удался, старый возвращается. Выключение агентов копию не удаляет. Ошибку записи файла агента возвращать из `apply_in` в `Link::Broken`, а не только писать в журнал. На Windows `apply_in` не ставит Codex до Задачи 5 и не трогает `config.toml`. `detect` на Windows смотрит только на папки `.claude` и `.codex`.
- [ ] **Step 4: Run** MAC и WIN — Expected: PASS, 0 предупреждений.
- [ ] **Step 5: Commit** `feat(windows): connect Claude Code without a shell, through a lasting helper copy` + push.

### Task 5: Codex

Только если в Задаче 1 прошёл обычный путь.

**Files:**
- Modify: `src-tauri/src/agents/{install,service}.rs`, `src-tauri/tests/utter_agent.rs`, `src/lib/types.ts`, `src/settings/sections/AgentToggles.tsx`, `src/i18n/{ru,en}.json`
- Test: там же, `src/settings/sections/Agents.test.tsx`

**Interfaces:**
- Consumes: `CODEX_FORMS` (Задача 1), `helper_copy::path`, `HookStyle`.
- Produces: часть команды до ` codex-hook <Event>` — `install::codex_shell_base(link: &str) -> String` (Mac, прежний текст) и `install::codex_exec_base(home: &str, short_home: Option<&str>) -> Option<String>` (Windows; сокращается **только папка пользователя**, см. спецификацию §9). `codex_hooks_install` и `codex_hooks_installed` принимают эту часть (`base: &str`) вместо `link`. `service::short_path(&Path) -> Option<String>` (`GetShortPathNameW`) вызывается для папки пользователя. `Link::UnsupportedPath` → TS `{ kind: "unsupported_path" }`.

- [ ] **Step 1: Write the failing tests.** Mac (`codex_shell_base`): значения прежние — путь без пробела без кавычек, с пробелом в кавычках. `codex_exec_base`:

| Папка пользователя | Короткая папка | Ожидание |
|---|---|---|
| `C:\Users\me` | нет | `Some("C:/Users/me/.utter/bin/utter-agent.exe")` |
| `C:\Users\Ivan Petrov` | `C:\Users\IVANPE~1` | `Some("C:/Users/IVANPE~1/.utter/bin/utter-agent.exe")` — в тексте есть `utter-agent` |
| `C:\Users\Ivan Petrov` | `C:\Users\Ivan Petrov` (коротких имён нет) | `None` |
| `C:\Users\Ivan Petrov` | нет | `None` |
| `C:\Users\Иван` | нет | `Some("C:/Users/Иван/.utter/bin/utter-agent.exe")` |
| с `&`, `'`, `(`, `%`, `!`, `;`, `$` или `` ` `` (отдельный случай на каждый) | любая, если в исходной есть такой символ | `None` |

  - `service.rs`: `unsupported_path_writes_nothing` — `hooks.json` не создан или не изменён, статус `UnsupportedPath`; `same_command_after_update` — после обновления копии текст `hooks.json` тот же; выключение убирает только наши хуки.
  - Vitest: для `unsupported_path` — красная строка `agents.codex_unsupported_path`, подсказки о доверии нет. RU «Не смог подключить Codex: путь к папке пользователя не поддерживается», EN «Couldn't connect Codex: the path to your user folder isn't supported».
  - Windows, `tests/utter_agent.rs`: `codex_command_in_every_shell` — настоящий помощник, сервер канала с ответом через 500 мс, `PermissionRequest` с кириллицей, все оболочки из Задачи 1 и поддержанные виды путей. Событие приходит целиком, stdout — только JSON `allow`, код 0. Нет ожидаемой оболочки → тест падает, а не пропускается.
- [ ] **Step 2: Run** целевые тесты локально, push + WIN — Expected: FAIL (нет `codex_exec_base` и `UnsupportedPath`).
- [ ] **Step 3: Implement** `codex_exec_base` по проверенным формам `CODEX_FORMS`. Разрешённые символы — буквы Unicode, цифры и `:/._-~`; пробел допустим только в исходном пути, когда берётся короткий. Доверие хукам и пометка `heard` — как сейчас.
- [ ] **Step 4: Run** MAC и WIN — Expected: PASS. Если настоящий помощник не проходит для **обычного** пути, остановиться, как в Задаче 1. Другой вид пути — заменить на «нет» в разделе 9 и в тестах.
- [ ] **Step 5: Commit** `feat(windows): connect Codex with a command every shell understands` + push.

### Task 6: «Открыть»

**Files:**
- Create: `src-tauri/src/agents/win_host.rs`
- Modify: `src-tauri/Cargo.toml`, `src-tauri/src/agents/{mod,wire,host,service}.rs`

**Interfaces:**
- Produces (`wire.rs`): `struct Proc { pub pid: i32, pub parent: i32, pub started: u64 }`; `chain_of(pid: i32, find: impl Fn(i32) -> Option<Proc>) -> Vec<i32>`; `ancestors(pid)` на Windows — `CreateToolhelp32Snapshot` и `GetProcessTimes`.
- Produces (`host.rs`): `struct WindowInfo { pub hwnd: isize, pub pid: i32, pub exe: String }`; `pick_window(agent: Agent, ancestors: &[i32], windows: &[WindowInfo]) -> Option<isize>`, окна — сверху вниз.
- Produces (`win_host.rs`): `windows() -> Vec<WindowInfo>` — видимые, верхнего уровня, без владельца, с заголовком, не `WS_EX_TOOLWINDOW`, не наши; `enum Brought { Front, Flashed }`; `bring_forward(hwnd: isize) -> Brought`.

- [ ] **Step 1: Write the failing tests** (обе системы):
  - `chain_of`: обычная цепочка; родитель запущен **позже** потомка → цепочка обрывается перед ним; цикл и > 32 процессов → остановка; неизвестное время запуска → тоже остановка.
  - `pick_window`: ближайший предок важнее дальнего; `explorer.exe` в любом регистре пропускается; у предка два окна → верхнее; предков нет, одно окно `ChatGPT.exe` или `Codex.exe` для Codex → оно; одно окно `Claude.exe` для Claude Code → оно; два подходящих окна → `None`; только `WindowsTerminal.exe` не из цепочки → `None`.
  - Windows: `own_parent_is_first` — `ancestors(дочерний процесс)[0]` равен номеру тестового процесса.
- [ ] **Step 2: Run** `cargo test --manifest-path src-tauri/Cargo.toml --lib agents::`, push + WIN — Expected: FAIL.
- [ ] **Step 3: Implement.** `open_host` на Windows: `windows` → `pick_window` → `bring_forward` (`IsIconic` → `SW_RESTORE`, `SetForegroundWindow`; если активным стало не это окно — `FlashWindowEx`). Журнал: найденная программа и исход или `no window`, без заголовков окон. Mac-ветка прежняя.
- [ ] **Step 4: Run** MAC и WIN — Expected: PASS, 0 предупреждений.
- [ ] **Step 5: Commit** `feat(windows): Open brings the agent's window forward` + push.

### Task 7: Окно острова: место, фокус, полный экран

**Files:**
- Create: `src-tauri/src/app/island_rules.rs`, `src-tauri/src/app/win.rs`
- Modify: `src-tauri/Cargo.toml`, `src-tauri/src/app/{mod,overlay,overlay_rest}.rs`, `src-tauri/src/agents/service.rs`

**Interfaces:**
- Produces (`island_rules.rs`, обе системы): `struct PxRect { x: i32, y: i32, w: i32, h: i32 }`; `floating_origin(work: PxRect, scale: f64) -> (i32, i32)` (окно 440 pt, отступ 8 pt); `display_key(id: isize, work: PxRect, scale: f64) -> u32`; `held_display(current: u32, placed: Option<u32>, island_open: bool) -> u32`; `struct Foreground { rect: PxRect, class: String, caption: bool, own: bool }`; `foreground_fullscreen(f: &Foreground, monitor: PxRect) -> bool`; `wanted_ex_style(current: u32, click_through: bool) -> u32`.
- Produces (`win.rs`): `struct Monitor { id: isize, bounds: PxRect, work: PxRect, scale: f64 }`; `cursor() -> Option<(i32, i32)>`; `monitor_at((i32, i32)) -> Option<Monitor>`; `configure(hwnd: isize)`; `show(hwnd: isize)`; `keep_on_top(hwnd: isize, click_through: bool)`; `probe(enabled: bool) -> RestFacts`.
- Produces: `overlay::set_click_through(w: &WebviewWindow, on: bool)` — единственное место вызова `set_ignore_cursor_events`; `service::island_open(app: &AppHandle) -> bool`. `overlay://screen` = `{ notch, floating: bool }`.

- [ ] **Step 1: Write the failing tests:**

```rust
// место: 100 %, 150 %, панель задач сверху (48 px), монитор слева и выше главного
assert_eq!(floating_origin(PxRect { x: 0, y: 0, w: 1920, h: 1040 }, 1.0), (740, 8));
assert_eq!(floating_origin(PxRect { x: 0, y: 0, w: 1920, h: 1020 }, 1.5), (630, 12));
assert_eq!(floating_origin(PxRect { x: 0, y: 48, w: 1920, h: 1032 }, 1.0), (740, 56));
assert_eq!(floating_origin(PxRect { x: -2560, y: -400, w: 2560, h: 1400 }, 1.25), (-1555, -390));
// открытый остров сначала закрывается, потом переезжает
assert_eq!(held_display(2, Some(1), true), 1);
assert_eq!(held_display(2, Some(1), false), 2);
assert_eq!(held_display(2, None, true), 2);
```

  - `display_key` отличается при смене монитора, рабочей области или масштаба и одинаков для тех же значений.
  - `foreground_fullscreen`: закрывает весь монитор без заголовка → `true`; `caption` → `false`; классы `Progman` и `WorkerW` → `false`; `own` → `false`; другой монитор → `false`; только рабочая область → `false`.
  - `lost_overlay_styles_are_restored`: `wanted_ex_style(0, false)` содержит `NOACTIVATE | TOOLWINDOW | TOPMOST`; с `true` добавляются `TRANSPARENT | LAYERED`; посторонние биты сохраняются, повторный вызов ничего не меняет. На Windows тест снимает `TOPMOST` с настоящего тестового окна, вызывает `keep_on_top` → стиль вернулся, активное окно прежнее.
- [ ] **Step 2: Run** `cargo test --manifest-path src-tauri/Cargo.toml --lib app::`, push + WIN — Expected: FAIL.
- [ ] **Step 3: Implement.**
  - Место: физические пиксели через `SetWindowPos(… SWP_NOACTIVATE)`, после переезда — логический размер 440 × 230 и повторная проверка места. Наблюдатель сравнивает дисплей через `held_display`, только на Windows.
  - Показ — `SW_SHOWNOACTIVATE` и `HWND_TOPMOST`, скрытие — `SW_HIDE`. Наблюдатель раз в 2 с вызывает `keep_on_top`, если окно показано; `set_click_through` делает это после каждого переключения. Смены стилей требуют `SWP_FRAMECHANGED`, а `HWND_TOPMOST` ставится через `SetWindowPos`, не одной записью стиля.
  - `probe`: `SHQueryUserNotificationState` (`QUNS_RUNNING_D3D_FULL_SCREEN`, `QUNS_PRESENTATION_MODE`) или `foreground_fullscreen`. `QUNS_BUSY` сам по себе полный экран не доказывает. Блокировка — не удалось открыть `OpenInputDesktop` или рабочий стол называется не `Default`.
  - Журнал при изменении: мониторы, масштаб, место, причина показа или скрытия, коды ошибок Win32.
  - `MA_NOACTIVATE` пока не добавлять: нужен ли он, покажет Задача 12.
- [ ] **Step 4: Run** MAC и WIN — Expected: PASS, 0 предупреждений.
- [ ] **Step 5: Commit** `feat(windows): the island window floats on top and never takes focus` + push.

### Task 8: Наведение и щелчки

**Files:**
- Modify: `src-tauri/src/app/island_rules.rs`, `src-tauri/src/agents/service.rs`, `src/lib/ipc.ts`, `src/overlay/Stage.tsx`
- Test: там же, `src/overlay/agents/AgentStage.test.tsx`

**Interfaces:**
- Consumes: `win::cursor` и рамка окна (Задача 7).
- Produces: `struct PointerRules { closed: (f64, f64), top_strip: f64, dwell: Duration, open_slack: Option<f64>, ears_poll: Duration }`; `MAC_POINTER` = `(260, 40)`, 36, 0 мс, `None`, 500 мс; `FLOATING_POINTER` = `(180, 36)`, 0, 300 мс, `Some(8.0)`, 100 мс.
- Produces: `HoverDwell::update(&mut self, over: bool, open: bool, now: Instant, dwell: Duration) -> bool`; `point_in_window(cursor: (i32, i32), origin: (i32, i32), scale: f64) -> (f64, f64)`.
- Изменяются: `takes_clicks(win, cursor, zones, rules: &PointerRules)`; `hover_zone(win, open, island: Option<Zone>, rules: &PointerRules)`; `watch_period(view, hover, ears, rules: &PointerRules)`; команда `agent_hit_zones(zones: Vec<Zone>, island: Option<Zone>)`; `ipc.agentHitZones(zones, island: Zone | null)`.

- [ ] **Step 1: Write the failing tests.**

```rust
let t = Instant::now();
let ms = Duration::from_millis;
let mut d = HoverDwell::default();
assert!(!d.update(true, false, t, ms(300)));
assert!(!d.update(true, false, t + ms(299), ms(300)));
assert!(d.update(true, false, t + ms(300), ms(300)));
assert!(d.update(true, true, t + ms(310), ms(300)));   // открытый не ждёт снова
assert!(!d.update(false, true, t + ms(320), ms(300))); // вышли — закрыт сразу
assert!(!d.update(true, false, t + ms(330), ms(300))); // отсчёт с нуля
assert!(HoverDwell::default().update(true, false, t, ms(0))); // Mac: сразу
```

  - `point_in_window` при масштабе 1, 1.25, 1.5 и 2, в том числе для `cursor = (-1500, -350)`, `origin = (-1555, -390)`, `scale = 1.25` → `(44.0, 32.0)`.
  - Плавающий остров: окно 440 × 230; закрытая зона — x 130–310, y 0–36; открытая при `island = (10, 0, 420, 112)` — эта рамка + 8 pt со всех сторон; без `island` — капсула + 8 pt. Щелчок на y 20 внутри зоны ловится, а на Mac нет. При пустых зонах щелчки всегда проходят насквозь.
  - `watch_period`: с `FLOATING_POINTER` 100 мс, пока остров показан; с `MAC_POINTER` прежние значения.
  - Vitest: при открытом списке страница передаёт `island = { x: 10, y: 0, w: 420, h: agentHeight }` (в jsdom сдвиг берётся из подменённого `getBoundingClientRect`), при закрытии — `[]` и `null`. Если изменилась только высота, зоны отправляются снова.
- [ ] **Step 2: Run** `cargo test --manifest-path src-tauri/Cargo.toml --lib` и `pnpm test AgentStage` — Expected: FAIL.
- [ ] **Step 3: Implement.** Выбирать правила по системе в одном месте. На Windows передавать прежним функциям окно `Rect { x: 0, y: 0, w: 440, h: 230 }` и точку из `point_in_window`; на Mac — прежние экранные точки. Пока остров показан, наблюдатель на Windows опрашивает указатель каждые 100 мс. Наведение и отсчёт сбрасываются, когда остров скрыт или переехал. Карточка не ждёт 300 мс.
- [ ] **Step 4: Run** MAC и WIN — Expected: PASS, 0 предупреждений.
- [ ] **Step 5: Commit** `feat(windows): the island opens after a 300 ms hover and lets other clicks through` + push.

### Task 9: Форма острова B

**Files:**
- Modify: `src/overlay/drop/islandMotion.ts`, `src/overlay/drop/Island.tsx` (только если нужна новая форма), `src/overlay/agents/{AgentEars,AgentCard}.tsx`, `src/overlay/Overlay.tsx`, `src/lib/ipc.ts`
- Test: `src/overlay/drop/{islandMotion.test.ts,Island.test.tsx,islandExit.test.tsx}`, `src/overlay/agents/{AgentCard,AgentStage}.test.tsx`, `src/overlay/Overlay.test.tsx`

**Interfaces:**
- Consumes: `overlay://screen` `{ notch, floating }` (Задача 7).
- Produces: `type Notch = { width: number; height: number; floating?: boolean } | null`; `FLOATING: NonNullable<Notch>` = `{ width: 0, height: 0, floating: true }`; `type Box = { w; h; r; top?: number }`, где `top` — радиус верхних углов (по умолчанию 0); `agentBox(h: number, notch: Notch): Box`; все числа варианта B — в `FLOATING_ISLAND = { rest: { w: 180, h: 36, r: 18, top: 18 }, dropX: 21, gridRight: 14, openR: 30, pad: 16 }`.

- [ ] **Step 1: Write the failing tests:**

```ts
expect(clip(restBox(FLOATING))).toBe("inset(0px 120px 170px 120px round 18px 18px 18px 18px)");
expect(clip(agentBox(112, FLOATING))).toBe("inset(0px 0px 94px 0px round 30px 30px 30px 30px)");
expect(clip(agentBox(112, { width: 179, height: 32 }))).toBe("inset(0px 0px 94px 0px round 0px 0px 30px 30px)");
expect(foldedBox(FLOATING)).toEqual({ w: 36, h: 0, r: 0, top: 0 });
expect(restDropOffset(FLOATING)).toEqual({ x: 141 - 164, y: 18 - 61, scale: 26 / 48 });
expect(agentDropCentre(FLOATING)).toEqual({ x: 46, y: 38 });
```

  - У всех форм (`rest`, `folded`, `agent`) с `FLOATING` и с вырезом строка `clip-path` содержит те же функции и то же количество чисел: шаблон один, Motion может интерполировать. Для Mac и экрана без выреза точные прежние строки.
  - `AgentEars` с `FLOATING`: центры точек сетки — x 273 и 283, y 13 и 23; порядок цветов прежний; точка состояния — `left = 148`, `top = 25`; мерцает только текущий цвет. При `dot = null` точки состояния нет, четыре цвета остаются.
  - `AgentCard`: у `FLOATING` верхний и нижний отступы 16 pt, высота для каждого вида карточки содержит все строки и кнопки и не больше 206. Mac-высоты прежние.
  - `Overlay`: `{ notch: null, floating: true }` рисует вариант B; `{ notch: null, floating: false }` и старое сообщение без `floating` — прежнюю форму без выреза. При скрытии форма приходит к `foldedBox(FLOATING)`. С «Уменьшением движения» длительность 0,15 с.
- [ ] **Step 2: Run** `pnpm test src/overlay` — Expected: FAIL (нет `FLOATING`).
- [ ] **Step 3: Implement.** Сначала проверять `floating`, потом наличие выреза: `FLOATING` — непустой объект. Числа B — только в `FLOATING_ISLAND`. Пружины, цвета, «Лесенка» и пасхалка не меняются. В `DevStates` добавить кнопку `floating`.
- [ ] **Step 4: Run** MAC и WIN. Открыть `overlay.html` через встроенный браузер, проверить расположение (`read_page`, `javascript_tool`) и снимки покоя, списка и карточки. Плавность этим не проверяется. Expected: тесты PASS, в консоли нет новых ошибок.
- [ ] **Step 5: Commit** `feat(windows): island B — floating, all corners round` + push.

### Task 10: Знакомство, настройки и меню без диктовки

**Files:**
- Modify: `src/lib/{store,ipc}.ts`, `src/settings/{App,Sidebar}.tsx`, `src/settings/{routes,devMock}.ts`, `src/settings/sections/{General,About,AgentToggles}.tsx`, `src/settings/onboarding/{Onboarding.tsx,steps.ts}`, `src/i18n/{ru,en}.json`, `src-tauri/src/app/tray.rs`
- Test: `src/lib/store.test.ts`, `src/settings/App.test.tsx`, `src/settings/sections/{sections1,About,Agents}.test.tsx`, `src/settings/onboarding/onboarding.test.tsx`, `tray.rs`

**Interfaces:**
- Consumes: `AppInfo.dictation` (Задача 2).
- Produces: `useApp(s => s.dictation): boolean` — читается в `init()` **до** появления `settings`; если ответа нет, `true`. `navRoutes(dictation: boolean): Route[]`; `allowedRoute(r: Route, dictation: boolean): Route`; `stepsFor(agentsFound: boolean, dictation: boolean): StepId[]`.
- Produces (`tray.rs`): `enum MenuPart { Status, Separator, Mode, Style, Pause, History, Settings, Updates, Quit }`; `menu_parts(dictation: bool, pause: bool) -> Vec<MenuPart>`.

- [ ] **Step 1: Write the failing tests:**

```ts
expect(navRoutes(false)).toEqual(["general", "agents", "about"]);
expect(navRoutes(true)).toEqual(NAV_ROUTES);
expect(allowedRoute("history", false)).toBe("general");
expect(allowedRoute("onboarding", false)).toBe("onboarding");
expect(stepsFor(true, false)).toEqual(["welcome", "agents"]);
expect(stepsFor(false, false)).toEqual(["welcome", "agents"]);
```

```rust
use MenuPart::*;
assert_eq!(menu_parts(false, true), vec![Pause, Separator, Settings, Separator, Quit]);
assert_eq!(menu_parts(false, false), vec![Settings, Separator, Quit]);
assert_eq!(menu_parts(true, true), vec![Status, Separator, Mode, Style, Separator, History, Settings, Updates, Pause, Separator, Quit]);
```

  - Без диктовки: «Основные» содержат ровно автозапуск, остров, тему и язык, нет `Usage`; «О программе» без обновлений и вызовов `update_state`/`check_updates`; прямой переход и событие `ui://navigate` на `history` открывают «Основные»; полосы 52 pt над боковой панелью нет.
  - Знакомство без диктовки: нет примера диктовки и вызовов `permissions_status`, `api_key_mask`, `request_microphone`; тему можно выбрать; «Готово» на шаге агентов завершает знакомство. Если агентов нет, вместо переключателей — `agents.none_found`, «Готово» работает. На Mac порядок шагов, кнопки и тексты прежние.
  - Тексты (новые ключи; прежние не меняются):

| Ключ | RU | EN |
|---|---|---|
| `general.island` | Остров на экране | Island on screen |
| `general.island_hint` | Капля ждёт вверху экрана | The Drop waits at the top of the screen |
| `agents.missing_pc` | Не нашёл {agent} на этом компьютере | {agent} is not on this computer |
| `agents.none_found` | Не нашёл Claude Code и Codex. Установи их и открой раздел „Агенты“ | Claude Code and Codex aren't on this computer. Install them, then open Agents. |
| `onboarding.agents_welcome_title` | Капля следит за агентами | The Drop watches your agents |
| `onboarding.agents_welcome_body` | Увидишь, когда Claude Code или Codex работает, ждёт или закончил. | See when Claude Code or Codex is working, waiting, or done. |

- [ ] **Step 2: Run** `pnpm test src/settings src/lib` и `cargo test --manifest-path src-tauri/Cargo.toml --lib app::tray` — Expected: FAIL.
- [ ] **Step 3: Implement.** Система определяется только по `dictation`, не по user agent. «Остров на экране» меняет `notch_drop`. Последний шаг — `index === steps.length - 1`. Место «Паузы» в меню вычисляется по `menu_parts`, `PAUSE_AT` удаляется. На Windows значок меню — цветной значок приложения (`app.default_window_icon()`), не шаблон; `draw` его не заменяет. На Mac меню и значок прежние.
- [ ] **Step 4: Run** MAC и WIN — Expected: PASS, 0 предупреждений.
- [ ] **Step 5: Commit** `feat(windows): onboarding, settings and the tray are about agents only` + push.

### Task 11: Установщик и диагностика

**Files:**
- Modify: `.github/workflows/windows.yml`, `src-tauri/Cargo.toml`, `src-tauri/src/platform.rs`, `src-tauri/src/app/{commands,diagnostics}.rs`, `src-tauri/src/lib.rs`

**Interfaces:**
- Produces: `platform::windows_name(build: u32) -> &'static str` (≥ 22000 — `Windows 11`, иначе `Windows 10`); `platform::os_text() -> String`, например `Windows 11 · 26100 · x64`; `diagnostics::hide_home(text: &str, homes: &[String]) -> String`; `struct DiagnosticsExtra { pub lines: Vec<(String, String)>, pub helper_log: String, pub homes: Vec<String> }`; `report(settings, log_dir, extra: &DiagnosticsExtra)`.
- Produces: файл запуска `utter-windows-<короткий коммит>`: `Utter_0.3.0_x64-setup.exe` и `SHA256SUMS.txt`.

- [ ] **Step 1: Write the failing tests:**
  - `windows_name(19045) == "Windows 10"`, `windows_name(22000) == "Windows 11"`.
  - `home_is_hidden_in_every_path_form`: для `C:\Users\Иван Петров` и короткой формы `C:\Users\5D29~1` — `\`, `\\`, `/`, другой регистр латиницы и кириллицы → `~`; `C:\Users\Иван Петрович` не меняется (проверяется граница имени).
  - Отчёт содержит версию со сборкой, название системы, версию WebView2, состояние агентов, наличие копии помощника, последние 200 строк обоих журналов; нет папки пользователя и ключей (`redact`). Если журнала помощника нет — `нет записей`. На Mac с пустым `DiagnosticsExtra` отчёт прежний.
- [ ] **Step 2: Run** `cargo test --manifest-path src-tauri/Cargo.toml --lib diagnostics`, затем то же с фильтром `platform` — Expected: FAIL (нет `hide_home` и `windows_name`).
- [ ] **Step 3: Implement.** Номер сборки Windows — `RtlGetVersion`, версия WebView2 — `tauri::webview_version()`. Название системы и версия сборки пишутся в журнал при запуске и видны в «О программе». На Mac `os` остаётся прежним.
- [ ] **Step 4: Собрать установщик.** В workflow после тестов: `UTTER_BUILD` = первые 7 символов `GITHUB_SHA`; `pnpm tauri build --bundles nsis`; `Get-FileHash -Algorithm SHA256`; сохранить установщик и хеш. `dumpbin /dependents` (путь через `vswhere`) для **обеих** программ: если есть `VCRUNTIME140.dll`, `VCRUNTIME140_1.dll` или `MSVCP140.dll`, шаг падает; если сама `dumpbin` не найдена — тоже. При зависимости добавить к сборке `RUSTFLAGS=-C target-feature=+crt-static` и проверить снова.
- [ ] **Step 5: Run** MAC и WIN. Скачать файл запуска в новую пустую папку в scratchpad, проверить имя, размер и `shasum -a 256` против `SHA256SUMS.txt`; программу на Mac не запускать. Expected: PASS, хеши совпали.
- [ ] **Step 6: Commit** `feat(windows): installer and diagnostics that explain a failure in one report` + push.

### Task 12: Проверка установленной программы на GitHub

**Files:**
- Create: `scripts/windows/smoke.ps1`, `docs/qa/windows-checklist.md`
- Modify: `.github/workflows/windows.yml`; `src-tauri/src/app/win.rs` (только если щелчок забирает фокус)

**Interfaces:**
- Consumes: установщик (Задача 11), `DESKTOP` (Задача 1).
- Produces: `smoke.ps1 -Installer <path> -Out <dir> -Desktop yes|partial|no`; `<Out>/results.json` — для каждой проверки `pass`, `fail` или `not_checked` с причиной. Любой `fail` или отсутствующая обязательная проверка завершает скрипт с ошибкой. `not_checked` допустим только для проверок, которые исключает `DESKTOP`.

- [ ] **Step 1: Write the script.** Он работает только при `GITHUB_ACTIONS=true`, иначе сразу завершается: он меняет файлы в папке пользователя. Процессы закрывает по запомненному PID, не по шаблону имени. В `finally` всегда сохраняет журналы и снимки. Настройки готовит до запуска: знакомство пройдено, Claude Code и Codex включены, папки `.claude` и `.codex` есть, в обоих файлах есть чужой хук. Обязательные проверки:

| Проверка | Успех |
|---|---|
| `install` | установка `/S` без прав администратора (код 0), обе `.exe` и запись об удалении на месте |
| `start` | процесс жив 10 с, в журнале есть версия сборки и `agents socket open`, нет `panic` |
| `hooks` | постоянная копия совпадает с установленной; хуки указывают на неё; чужие хуки на месте |
| `events` | через **постоянную копию**: Claude Code — работа с шагами, ожидание, вопрос, завершение; Codex — работа с шагами, вопрос и завершение; в журнале все события, но нет слова `secret-payload` |
| `permission_pending` | помощник ждёт; после завершения его процесса запрос исчезает (журнал: `stopped waiting`) |
| `second_start` | второй запуск завершился, прежний PID жив, новое событие доходит |
| `restart` | Utter закрыт и запущен снова, хуки не изменились, новое событие доходит |
| `idle` | 60 с: средний процент CPU (доля одного ядра) и память Utter и его дочерних WebView2; цифры записаны, порога нет |
| `uninstall` | удаление `/S`, программ нет; постоянная копия без Utter молча завершается с кодом 0 |

- [ ] **Step 2: Проверки рабочего стола** (если позволяет `DESKTOP`). Под островом — тестовое окно WinForms яркого цвета, которое считает щелчки и запоминает активацию. Место кнопок берётся из журнала `overlay placed` и размеров формы. Перед каждым шагом — новая фейковая сессия, после — `SessionEnd`.

| Проверка | Успех |
|---|---|
| `shots` | снимки покоя, списка с шагами, «ждёт», «спрашивает», «закончил» и разрешения; вне острова виден цвет тестового окна, внутри — чёрный; углы прозрачны |
| `click_through` | щелчок в центр капсулы дошёл до тестового окна |
| `hover` | мышь 150 мс на капсуле → закрыт; 700 мс → открыт; вышла → закрыт |
| `allow` | щелчок по «Разрешить» → помощник печатает `behavior: allow`; активное окно до и после одно и то же |
| `fullscreen` | окно без рамки на весь экран → капсула скрыта; новая карточка видна; после закрытия окна капсула вернулась |

- [ ] **Step 3: Подключить скрипт** после сборки, результаты сохранять через `if: always()`. Сначала передать заведомо отсутствующий установщик. Expected: `install = fail`, шаг красный. Затем вернуть настоящий путь.
- [ ] **Step 4: Run** WIN, скачать результаты, прочитать `results.json` и журналы, **самому открыть каждый снимок** и сравнить с вариантом B. Если щелчок забирает фокус: сначала записать сообщения окна и найти причину, затем добавить `WM_MOUSEACTIVATE` → `MA_NOACTIVATE` через `SetWindowSubclass` и повторить `allow`. Другие дефекты — через `superpowers:systematic-debugging`, с тестом на причину. Expected: нет `fail`, а `not_checked` есть только у исключённых проверок.
- [ ] **Step 5: Чек-лист** `docs/qa/windows-checklist.md` по спецификации §7: короткие строки, одно действие — один ожидаемый результат. Включить: где скачать файл (нужен вход в GitHub, файл в ZIP), как сверить SHA-256 командой `Get-FileHash`, что значит синее предупреждение SmartScreen, **не отключать антивирус**, как прислать диагностику. Если файл заблокировал антивирус — остановиться и прислать снимок экрана.
- [ ] **Step 6: Commit** `test(windows): install, use and remove the real app on GitHub` + push, затем WIN — PASS.

### Task 13: Финальная проверка и передача сборки

**Files:**
- Modify: спецификация (итоги — раздел 9), `docs/superpowers/HANDOFF.md`, `CLAUDE.md`

- [ ] **Step 1: Mac.** Проверка MAC; `gh run list --workflow ci.yml --commit "$(git rev-parse HEAD)"` — успех. Предупредить пользователя о Связке ключей, собрать через `scripts/dev-bundle.sh`. Снять окно острова **до изменений (из `main`)** и после: покой, список, карточка, черновик диктовки через `debug-draft.txt`. Сравнить форму, отступы и цвета; проверить щелчок «Открыть» по журналу. Тестовую сессию закрыть через `SessionEnd`. Без снимков «до» и «после» не писать, что вид Mac проверен.
- [ ] **Step 2: Свежая проверка** всего изменения `main...feat/windows-agents` одним новым ревьюером (Native). Отдельно попросить проверить безопасность канала, `unsafe` и дескрипторы, блокировки в `service.rs` (не держать `shown` при вызовах Tauri), сохранность чужих хуков, неизменность Mac. Важные замечания исправить с тестами, мелкие — исправить или записать.
- [ ] **Step 3: Повторить** MAC и WIN на **последнем** коммите с кодом. Пользователю передаётся только сборка этого коммита: скачать её файл и ещё раз сверить SHA-256.
- [ ] **Step 4: Записать итоги:** что проверено и где (Windows Server на GitHub — **не** Windows 10/11), `not_checked`, CPU и память, отложенные мелочи, ссылка на запуск, коммит, SHA-256 и срок хранения 14 дней. Обновить HANDOFF и `CLAUDE.md`: «первая сборка ждёт проверки пользователем». После правок только в документах сборку не менять.
- [ ] **Step 5: Commit** `docs(windows): first build is ready for the user's check` + push.
- [ ] **Step 6: Передать пользователю** простыми словами: ссылку на запуск и имя файла, хеш, чек-лист, непроверенное. **Не сливать и не выпускать.** Ветка открыта до его проверки. Отчёт об ошибке сначала разбирать по диагностике, а не угадывать. После исправлений повторить Задачу 13 и только потом отдать новую сборку. Когда пользователь всё подтвердит — `superpowers:finishing-a-development-branch`; слияние — с отдельного «да».

## Когда останавливаемся и спрашиваем пользователя

- Codex не работает даже для обычного пути (Задачи 1 и 5).
- Безопасность канала не удаётся обеспечить так, как описано в спецификации §5.2. Упрощать её нельзя.
- Для решения нужно изменить вид или поведение Mac-версии, вариант B или правила наведения.
- Для проверки нужны платный сервис, секрет, публичный выпуск или отключение защиты.

## Покрытие спецификации

| Спецификация | Задачи |
|---|---|
| §2, «Не доказано» и §7, разведки | 1 |
| §3 Что входит | 2, 10 |
| §4.1 Форма | 7 (место), 9 |
| §4.2 Наведение и щелчки | 8 |
| §4.3 Окно | 7, 12 |
| §5.1 Копия помощника | 4 |
| §5.2 Канал | 2, 3 |
| §5.3 Claude Code, §5.5 Файлы агентов | 4 |
| §5.4 Codex | 1, 5 |
| §5.6 «Открыть» | 6 |
| §6 Сборка и диагностика | 2, 3 (журналы), 7 (журнал окна), 11 |
| §7 Проверки | тесты в каждой задаче, 12, 13 |
| §8 Не входит | нет задач; обязательное до публичного выпуска — отдельный план |
