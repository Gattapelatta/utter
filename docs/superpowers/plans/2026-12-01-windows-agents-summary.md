# Utter для Windows (только агенты) — итоги плана

План `2026-12-01-windows-agents.md`, спецификация `../specs/2026-12-01-windows-agents-design.md` (итоги проверок — §10). Ветка `feat/windows-agents`, **не слита и не выпущена**: вторая сборка ждёт проверки пользователем по `../../qa/windows-checklist.md`.

**Вторая сборка (остров открывается быстрее, спецификация §11):** коммит `609a1d3`, [запуск 46676759344](https://github.com/Gattapelatta/utter/actions/runs/46676759344), `utter-windows-609a1d3`, SHA-256 `c8c21655bda35b90ae5db947a6adcc162aa2b40ee2845823484ecf72a35f97e2`, хранится до 2026-12-15.

**Первая сборка:** коммит `13996b8`, [запуск 46668609743](https://github.com/Gattapelatta/utter/actions/runs/46668609743), файл `utter-windows-13996b8` → `Utter_0.3.0_x64-setup.exe`, SHA-256 `e32e13c140e8e10016ebb4627105803ffff784ff69b53bab84e87c978539409e`, хранится до 2026-12-15.

## Исправлено по финальной проверке (свежий ревьюер, opus; fable требует платных кредитов)

- I1 text size — text_size_is_what_the_page_has_beyond_the_display, larger_text_makes_the_whole_island_larger_in_the_middle, «tells how large the page is…» and smoke text_size (a real click too) RED→GREEN
- I2 a card and full screen (Windows only) — a_card_keeps_the_window_when_the_rest_goes and smoke card_then_fullscreen RED→GREEN
- I3 diagnostics — report_keeps_the_facts_of_the_start (on the Mac fails with the fix taken out, passes with it; green on Windows); input_that_cannot_be_read_leaves_one_line and the_islands_facts_for_the_diagnostics GREEN on Windows, never seen RED there (no Windows run between the tests and the fix)
- I4 the false «file damaged» — the_page_gets_the_writes_own_error, only_a_damaged_file_is_called_damaged_on_windows and the page's test RED→GREEN
- I5 quick clicks (mouse, 50 ms) — an_open_island_looks_for_clicks_more_often_on_windows_only and smoke quick_click RED (4 of 8, 2 underneath) → GREEN (8 of 8, 0 underneath)

RED у тестов Rust по I1, I2, I4 и I5 значит, что без новых функций они не собирались. Сами по себе без исправлений падали два теста страниц и три проверки установленной программы (на старом установщике `82cee38`).

## Решения по ходу (Ruling)

- Task 1: Ruling: the probe prints the hex of stdin, not SHA-256, and the shell matrix is written in Rust, not shells.ps1 — exact bytes are a stronger check with no dependencies, and PowerShell script encoding cannot corrupt Cyrillic paths — cost if wrong: none (throwaway code).
- Task 1: Ruling: for a home folder with a space, shorten only the home folder (codex_exec_base(home, short_home)), not the whole path as the plan said — the fully short path hides the `utter-agent` mark (hooks could not be found or removed, and would be added twice) and its ~1 suffix may change on file replacement (lost Codex trust); the new form was probed, 20/20 — cost if wrong: Codex not connected for user names with a space.
- Task 2: Ruling: added .gitattributes (`* text=auto eol=lf`; renormalizing changes no other file) — Windows must see the same bytes, include_str! files too — cost if wrong: a file that needs CRLF must be listed.
- Task 2: Ruling: the Island voice-level test waits 1000 ms instead of 700; its expected values are unchanged — the old wait sat on the threshold — cost if wrong: none for the product (test only).
- Task 2: Ruling: the endpoint test is renamed endpoint_follows_env with its function; its Mac values are unchanged. Six service tests about Unix links, Codex connection or permission bits are cfg(unix); Task 4/5 add Windows tests for their parts — cost if wrong: a Windows gap until then.
- Task 2: Ruling: the first is cfg(unix) (Task 4 tests the Windows form); the second gets a 5 s test limit, same expected value — cost if wrong: none for the product (tests only); the next WIN run checks the hypothesis.
- Task 2: Ruling: windows.yml runs `vitest run --testTimeout=20000` instead of `pnpm test`; assertions and the Mac's limits are unchanged — cost if wrong: a real hang on Windows is reported 15 s later. The refused-port hypothesis is still unchecked (Rust did not run).
- Task 2: Ruling: the 300 ms limits stay and the full check is run again; if the flake comes back, investigate instead of rerunning — cost if wrong: a rare real delay of the helper would be seen later.
- Task 3: Ruling: the Windows helper tests are in tests/utter_agent_windows.rs (windows.yml runs both files); tests/utter_agent.rs stays as it is for Unix — cost if wrong: none.
- Task 3: Ruling: extra tests event_from_a_client_already_gone_is_kept (ConnectNamedPipe reports ERROR_NO_DATA when the helper has already exited; its event must not be lost), answer_reaches_the_helper, a_client_that_never_closes_is_not_waited_for_long — cost if wrong: none.
- Task 3: Ruling: the test now frees the pipe with a second instance, as Listener does, and also asserts that the client was still waiting — cost if wrong: none for the product.
- Task 4: Ruling: existing Claude tests in install.rs now pass Shell explicitly (call only, expected values unchanged), so they test the Mac's form on both systems — cost if wrong: none.
- Task 4: Ruling: extra tests — the hook run without a shell from «Иван Петров», a failed swap restores the old helper, a file that can be read but not replaced stays as it was with nothing left beside it, a failed write says why, config.toml is untouched on Windows — cost if wrong: none.
- Task 4: Ruling: the unused import is removed, not put under cfg(unix) as HANDOFF said — `use super::*` already brings HookStyle on both systems — cost if wrong: none (tests only).
- Task 5: Ruling: codex_exec_base takes only a folder on a drive (`X:\…`); a network home (\\server\…) gets None — it was never tried in the shells — cost if wrong: Codex not connected there, and Utter says so.
- Task 5: Ruling: short_path lives in win_user.rs (Win32 only in cfg(windows) files); service.rs only calls it. The shell matrix is in tests/utter_agent_windows.rs (Task 3's ruling) — cost if wrong: none.
- Task 6: Ruling: the process list lives in a new cfg(windows) file win_proc.rs, compiled into the helper too (Win32 only in such files) — cost if wrong: none.
- Task 6: Ruling: bring_forward works on its own thread and uses ShowWindowAsync — a hung program must not freeze Utter's main thread — cost if wrong: none.
- Task 6: Ruling: Task 12 must also click «Открыть» for real: with WebView2 the last input may belong to msedgewebview2.exe, and then Windows may refuse SetForegroundWindow (the window only flashes) — cost if wrong: «Открыть» only flashes on the taskbar.
- Task 6 (helper test flake): Ruling: the 300 ms limits are unchanged — cost if wrong: none for the product. A user may get one such macOS check at the first event after an update (not measured).
- Task 7: Ruling: on Windows Utter shows/hides/places the overlay and switches click-through only through win.rs, never through tao's flag calls (the plan had set_click_through call set_ignore_cursor_events first); a source test guards set_ignore_cursor_events. WS_EX_APPWINDOW is cleared (it would put the island on the taskbar) — cost if wrong: Task 12's live hover/focus checks fail.
- Task 7: Ruling: added win::hide and win::place, island_rules::WINDOW (checked against tauri.conf.json) and overlay::screen_event — cost if wrong: none.
- Task 7: Ruling: afterEach(cleanup) in those four files (it unmounts inside act and flushes deferred effects) — fixed from the stack trace, not from a reproduction; expected values unchanged — cost if wrong: the rare error comes back, then investigate again.
- Task 8: Ruling: PointerRules has one more field, only_shown (Windows: a hidden island is not hovered, so a pointer left there in a full-screen game does not open it) — cost if wrong: none.
- Task 8: Ruling: on Windows the pointer is read in the window's own points straight from Win32 (the HWND is remembered at configure; scale from GetDpiForWindow): no main-thread round trip at 10 Hz and no 1 s frame cache, so a moved island needs no separate reset — cost if wrong: none.
- Task 9: Ruling: the temporary page was used instead of overlay.html, whose DevStates cannot show agents; DevStates got the «floating» button — cost if wrong: none.
- Task 9: Ruling: added agentTop and restDropCentre, shared by the shape, the ears and the cards — cost if wrong: none (the Mac's exact values are tested).
- Task 10: Ruling: About's «Твой голос — текстом в любом окне» is replaced without dictation by the approved onboarding.agents_welcome_body (no new wording) — cost if wrong: one line of text.
- Task 10: Ruling: in the Windows menu «Пауза» comes and goes together with its separator (pause_block), so refresh always ends at menu_parts — cost if wrong: none.
- Task 11: Ruling: the workflow also checks that utter-agent.exe is in the installer and is a console program (utter.exe a windowed one) — cost if wrong: none.
- Task 11: Ruling: windows-sys gets Wdk_System_SystemServices + Win32_System_SystemInformation for RtlGetVersion; if the user's folder cannot be hidden, the report is withheld instead of sent with it — cost if wrong: one unusable report.
- Task 12: Ruling: the «can it fail» run (a missing installer) stays in windows.yml as its own step instead of one throwaway red run — cost if wrong: a few seconds per run.
- Task 12: Ruling: added the `open` check (a real click on «Открыть», Task 6's risk); the white button is found by colour in the screenshot, not by a fixed place; second_start also takes a picture of the settings window — cost if wrong: none.
- Task 12: Ruling: the fixed smoke.ps1 was first run on the throwaway branch spike/windows-ci with the installer from run 46631497167 (f8525cf; its spike.yml got `actions: read` to download it; windows.yml is unchanged) — cost if wrong: none, the full WIN run repeats it.
- Task 13: Ruling: the first review attempt (model fable) ended at once with «Fable 5.2 requires usage credits» — no findings; nothing was bought. The same review goes to a fresh reviewer on opus, the most capable model available without extra payment — cost if wrong: a somewhat weaker second pair of eyes.
- Final: Ruling: I1 — the island grows with Windows' «Text size» (window, place and pointer use display scale × text scale, measured from the page's devicePixelRatio), instead of undoing the user's setting by zoom; at 100 % nothing changes — cost if wrong: a larger island for people who chose larger text.
- Final: Ruling: I5 — while the island is open, Windows reads the pointer more often than every 100 ms, only to decide whether it takes clicks; the hover rules (300 ms dwell, +8 pt, 100 ms reads) stay; this departs from the 100 ms line of spec §4.2. A click at the very moment the pointer lands, and touch, stay a known risk — cost if wrong: some CPU while the island is open.
- Final: Ruling: I4 — one new Windows text for «not connected, the file itself is fine» (no helper / cannot be read or written / hooks gone), the exact reason is in the diagnostics; the Mac's text is unchanged — cost if wrong: one sentence of wording.
- Final: Ruling: quick_click requires 8 of 8 only 50 ms after the pointer reaches the button; a click with no pause is measured and written down, not required — cost if wrong: an instant click or a touch may still reach the window underneath.
- Final: Ruling: hooks stay after uninstall, no self-update, no signing — left for the public release, as spec §8 says — cost if wrong: hooks remain after an uninstall (the helper does nothing without Utter)
- Final: Ruling: WSL, ARM, CLAUDE_CONFIG_DIR and CODEX_HOME stay unsupported (spec §5.5, §8) — cost if wrong: agents started that way are not seen
- Final: Ruling: one of several windows of the same program may be the wrong one for «Открыть» (spec §5.6) — cost if wrong: another window of that program comes forward
- Final: Ruling: no card over some exclusive full-screen games (spec §4.3) — cost if wrong: the request is answered in the agent itself
- Final: Ruling: malware of the same user, sandboxed programs and pipe-owner PID tricks stay outside the pipe's protection (spec §5.2 draws the line at the user) — cost if wrong: such a program could read events or answer requests
- Final: Ruling: another local user may take the pipe's name and so stop Utter from connecting; the helper refuses such a server (recovery: M2) — cost if wrong: no agents until Utter restarts
- Final: Ruling: an antivirus that removes the helper breaks the hooks until Utter copies it again; now the page says «not connected» — cost if wrong: hook errors in the agent
- Final: Ruling: Claude Code without `args` or with other step tools, black console flashes, smoothness, the tray, real Windows 10/11, display scale 125–200 %, a second monitor, RDP, sleep and an Explorer restart can only be checked on a real PC — cost if wrong: found by the user's check (RDP, sleep and Explorer are not in the checklist)
- Final: Ruling: a maximized app without a title bar counts as full screen (spec §4.3) — cost if wrong: the island hides over such an app
- Final: Ruling: the bad NSIS download stays unexplained; the hash check stopped it — cost if wrong: none for the build (its own download passed the check)
- Final: Ruling: the reviewer did not look at the Mac pictures; the pixel comparison with its control stands for them — cost if wrong: a visual difference on the Mac outside the five pictures
- Final: Ruling: the same card bug (I2) stays on the Mac: the user decided to leave it for now (2026-12-01) — cost if wrong: there a card open before full screen may vanish

## Отложенные мелочи

- M1 Alt+Tab / Task View may hide the island for a moment (not confirmed)
- M2 a pipe name taken at the start is not tried again until Utter restarts
- M3 old helper backups are deleted before the new copy has succeeded
- M4 the source test against tao covers only set_ignore_cursor_events
- M5 an island under other windows while it still has the «on top» style is not raised
- M6 open_settings and overlay_action are synchronous commands that can create a window (the Windows pages do not reach them)
- M8 the rest — «events» does not prove steps, «restart» does not use «Выйти», «hooks» looks only at Stop, the first-run window is never opened, second_start sends no permission request (M8's empty-log check is done, so is M7)
- M9 connecting rewrites a CRLF settings file with LF and pretty-printed JSON
- M10 a tightened Windows ACL of settings.json may be replaced by the folder's
- M11 Utter as administrator and an ordinary agent may not reach each other (untested; the checklist says to start both normally)
- M12 the start-up entry is not quoted, and opening Utter enables it again after Task Manager disabled it
- M13 commands use Windows' generic monospace font (looks; needs the user's word)
- M14 a small Mac change: settings files with a BOM are now read and edited, and a failed rename removes its temporary file
- «asset not found: favicon.ico» and «agents pipe, answering … 232» in the log; the first start took 56 s on one very slow GitHub machine (7–8 s in the two later measured runs)
