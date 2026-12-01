//! The agents service inside Utter: takes events from `utter-agent` over the socket, keeps the
//! registry, sends `overlay://agents` to the island, connects and disconnects the agents.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;

pub use super::broker::Reply;
use super::broker::Broker;
use super::event::{parse_claude, parse_codex, parse_hook, Agent, EventKind, SessionKey};
use super::helper_copy;
use super::install::{self, Detected, HookStyle};
use super::registry::{AgentView, Card, Registry};
use super::wire::{home_dir, Request, Source};
use crate::app::island_rules::PointerRules;
use crate::app::overlay_rest::Rect;
use crate::app::tray::Lang;
use crate::settings::{AgentSettings, Settings};

/// The longest line `utter-agent` may send (a huge last message is still well below this).
const LINE_MAX: u64 = 4 << 20;

// ---------- Connecting the agents ----------

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "message", rename_all = "snake_case")]
pub enum Link {
    Off,
    On,
    /// Switched on, but the agent is not on this Mac.
    Missing,
    /// Switched on, but its settings file could not be used (and was left alone).
    Broken(String),
    /// Windows: switched on but not connected, though nothing is wrong with the agent's settings
    /// file itself: no helper, or the file could not be read or written. With the reason.
    NotConnected(String),
    /// Codex on Windows: no command for the path to the user's folder works in every shell.
    UnsupportedPath,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AgentsStatus {
    pub detected: Detected,
    pub claude_code: Link,
    pub codex: Link,
    /// Codex has run one of Utter's hooks at least once: the user trusted them.
    pub codex_heard: bool,
}

const MARK: &str = "utter-agent";

fn claude_file(home: &Path) -> PathBuf {
    home.join(".claude/settings.json")
}

fn codex_file(home: &Path) -> PathBuf {
    home.join(".codex/hooks.json")
}

/// Codex's config: Utter only takes its older `notify` entry out of it.
fn codex_config_file(home: &Path) -> PathBuf {
    home.join(".codex/config.toml")
}

/// The link Codex's hooks run: Utter points it at its own helper at every start, so the hooks'
/// text — and the user's trust in it — never changes when Utter moves.
pub fn codex_helper_link(home: &Path) -> PathBuf {
    home.join(".codex/utter/utter-agent")
}

/// Points `link` at `helper` (atomically: a new link renamed over the old one).
fn point_link(link: &Path, helper: &str) -> Result<(), String> {
    if std::fs::read_link(link).is_ok_and(|t| t == Path::new(helper)) {
        return Ok(());
    }
    let dir = link.parent().ok_or("no folder")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(".utter-agent.new");
    let _ = std::fs::remove_file(&tmp);
    symlink(helper, &tmp).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, link).map_err(|e| e.to_string())
}

#[cfg(unix)]
fn symlink(to: &str, at: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(to, at)
}

/// Links may need special rights on Windows: Utter keeps a copy of the helper there instead.
#[cfg(not(unix))]
fn symlink(_to: &str, _at: &Path) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

/// Kept next to the link (not in the settings, which the page saves whole): Codex has run a hook.
fn heard_marker(home: &Path) -> PathBuf {
    home.join(".codex/utter/heard")
}

/// The first hook event from Codex leaves the marker; `notify` and Claude Code's events do not.
pub fn mark_heard(home: &Path, req: &Request) {
    if req.source != Source::Codex || req.event == "notify" {
        return;
    }
    let marker = heard_marker(home);
    if !marker.exists() {
        if let Some(dir) = marker.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(&marker, b"");
    }
}

fn remove_link(link: &Path) {
    if std::fs::symlink_metadata(link).is_ok_and(|m| m.file_type().is_symlink()) {
        let _ = std::fs::remove_file(link);
        if let Some(dir) = link.parent() {
            let _ = std::fs::remove_dir(dir); // only when empty
        }
    }
}

/// A UTF-8 mark at the start of a file (some Windows editors put it there): JSON and TOML readers
/// do not take it. [`read`] leaves it out, [`write`] keeps it.
const BOM: &str = "\u{feff}";

/// `Ok(None)`: no file.
fn read(path: &Path) -> Result<Option<String>, String> {
    match std::fs::read_to_string(path) {
        Ok(t) => Ok(Some(t.strip_prefix(BOM).map(str::to_string).unwrap_or(t))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// Writes through a symlink (dotfile managers keep these files as links), atomically, keeping
/// the file's permissions: these files may hold tokens (review 2026-11-10).
fn write(path: &Path, text: &str) -> Result<(), String> {
    let real = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mode = file_mode(&real);
    let marked = std::fs::read(&real).is_ok_and(|now| now.starts_with(BOM.as_bytes()));
    let text = if marked { format!("{BOM}{text}") } else { text.to_string() };
    crate::settings::write_atomic_mode(&real, text.as_bytes(), mode).map_err(|e| e.to_string())
}

#[cfg(unix)]
fn file_mode(path: &Path) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).ok().map(|m| m.permissions().mode() & 0o7777)
}

#[cfg(not(unix))]
fn file_mode(_path: &Path) -> Option<u32> {
    None
}

/// Not connected for another reason than a damaged file. The Mac's page shows both alike.
fn not_connected(why: String) -> Link {
    if cfg!(windows) {
        Link::NotConnected(why)
    } else {
        Link::Broken(why)
    }
}

fn claude_link(home: &Path, helper: &str, on: bool, found: bool) -> Link {
    if !on {
        return Link::Off;
    }
    if !found {
        return Link::Missing;
    }
    match read(&claude_file(home)) {
        Err(e) => not_connected(e),
        Ok(text) => {
            let text = text.unwrap_or_default();
            let style = HookStyle::current();
            if install::claude_installed(&text, helper, style) {
                Link::On
            } else {
                match install::claude_install(Some(&text), helper, style) {
                    Err(install::InstallError::Corrupt(e)) => Link::Broken(e),
                    Ok(_) => not_connected(NOT_CONNECTED.into()),
                }
            }
        }
    }
}

/// What Codex's hooks run, up to ` codex-hook <Event>`: the link on the Mac, the helper's copy on
/// Windows (`None`: see `Link::UnsupportedPath`).
#[cfg(not(windows))]
fn codex_base(home: &Path) -> Option<String> {
    Some(install::codex_shell_base(&codex_helper_link(home).to_string_lossy()))
}

#[cfg(windows)]
fn codex_base(home: &Path) -> Option<String> {
    let short = super::win_user::short_path(home);
    install::codex_exec_base(home.to_str()?, short.as_deref())
}

fn codex_link(home: &Path, on: bool, found: bool) -> Link {
    if !on {
        return Link::Off;
    }
    if !found {
        return Link::Missing;
    }
    let Some(base) = codex_base(home) else { return Link::UnsupportedPath };
    match read(&codex_file(home)) {
        Err(e) => not_connected(e),
        Ok(text) => {
            let text = text.unwrap_or_default();
            if install::codex_hooks_installed(&text, &base) {
                Link::On
            } else {
                match install::codex_hooks_install(Some(&text), &base) {
                    Err(install::InstallError::Corrupt(e)) => Link::Broken(e),
                    Ok(_) => not_connected(NOT_CONNECTED.into()),
                }
            }
        }
    }
}

/// The file is fine, but Utter's hooks are not all in it.
const NOT_CONNECTED: &str = "not connected";

/// Why the agents' files could not be written the last time Utter tried.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Failures {
    pub claude: Option<String>,
    pub codex: Option<String>,
}

/// The page asks later, when nothing is written: it gets the reason from [`reconcile`].
static FAILURES: Mutex<Failures> = Mutex::new(Failures { claude: None, codex: None });

/// "Not connected" with the reason, where there is one.
fn with_failures(mut status: AgentsStatus, failures: &Failures) -> AgentsStatus {
    for (link, why) in [(&mut status.claude_code, &failures.claude), (&mut status.codex, &failures.codex)] {
        if let (true, Some(why)) = (*link == not_connected(NOT_CONNECTED.into()), why) {
            *link = not_connected(why.clone());
        }
    }
    status
}

/// Where each agent stands, without changing anything.
pub fn status_in(home: &Path, helper: &str, s: &AgentSettings, detected: Detected) -> AgentsStatus {
    AgentsStatus {
        detected,
        claude_code: claude_link(home, helper, s.claude_code, detected.claude_code),
        codex: codex_link(home, s.codex, detected.codex),
        codex_heard: heard_marker(home).exists(),
    }
}

/// Makes the agents' files match the settings: connects what is on (or fixes a moved path),
/// takes Utter out of what is off. Writes only when something changes. Returns the status and
/// Codex's previous `notify` to keep in the settings.
pub fn apply_in(
    home: &Path,
    helper: &str,
    s: &AgentSettings,
    prev: Option<Vec<String>>,
    detected: Detected,
) -> (AgentsStatus, Option<Vec<String>>) {
    let (status, kept, _) = apply_and_tell(home, helper, s, prev, detected);
    (status, kept)
}

/// [`apply_in`], and what could not be written.
fn apply_and_tell(
    home: &Path,
    helper: &str,
    s: &AgentSettings,
    prev: Option<Vec<String>>,
    detected: Detected,
) -> (AgentsStatus, Option<Vec<String>>, Failures) {
    let claude = claude_file(home);
    let style = HookStyle::current();
    let mut claude_error = None;
    if let Ok(text) = read(&claude) {
        if s.claude_code && detected.claude_code {
            let current = text.unwrap_or_default();
            if !install::claude_installed(&current, helper, style) {
                if let Ok(out) = install::claude_install(Some(&current), helper, style) {
                    if let Err(e) = write(&claude, &out) {
                        tracing::warn!("claude settings not written: {e}");
                        claude_error = Some(e);
                    }
                }
            }
        } else if let Some(current) = text.filter(|t| t.contains(MARK)) {
            if let Ok(out) = install::claude_uninstall(&current) {
                let _ = write(&claude, &out).map_err(|e| tracing::warn!("claude settings not written: {e}"));
            }
        }
    }
    let link = codex_helper_link(home);
    let hooks = codex_file(home);
    let mut codex_error = None;
    if s.codex && detected.codex {
        // The link is the Mac's way: on Windows the hooks run the helper's copy.
        if !cfg!(windows) {
            if let Err(e) = point_link(&link, helper) {
                tracing::warn!("codex helper link not made: {e}");
            }
        }
        match (codex_base(home), read(&hooks)) {
            (Some(base), Ok(text)) => {
                let current = text.unwrap_or_default();
                if !install::codex_hooks_installed(&current, &base) {
                    if let Ok(out) = install::codex_hooks_install(Some(&current), &base) {
                        if let Err(e) = write(&hooks, &out) {
                            tracing::warn!("codex hooks not written: {e}");
                            codex_error = Some(e);
                        }
                    }
                }
            }
            (None, _) => tracing::warn!("codex not connected: the path to the user's folder is not supported"),
            (_, Err(_)) => {}
        }
    } else {
        if let Ok(Some(current)) = read(&hooks) {
            if current.contains(MARK) {
                if let Ok(out) = install::codex_hooks_uninstall(&current) {
                    let _ = write(&hooks, &out).map_err(|e| tracing::warn!("codex hooks not written: {e}"));
                }
            }
        }
        remove_link(&link);
    }
    // Before 2026-11-13 Utter sat in Codex's `notify`: give it back as it was (never on Windows).
    let config = codex_config_file(home);
    if let Ok(Some(current)) = read(&config) {
        if current.contains(MARK) && !cfg!(windows) {
            let out = install::codex_uninstall(&current, prev.as_deref());
            let _ = write(&config, &out).map_err(|e| tracing::warn!("codex config not written: {e}"));
        }
    }
    let kept = None;
    let failures = Failures { claude: claude_error, codex: codex_error };
    (with_failures(status_in(home, helper, s, detected), &failures), kept, failures)
}

/// A path the hooks may point at: not the disk image and not macOS's temporary copy of an app
/// opened from Downloads (AppTranslocation) — both vanish (review 2026-11-10).
/// (The Mac's question: on Windows the hooks always run the copy in the user's folder.)
pub fn stable_helper(path: &str) -> bool {
    !path.starts_with("/Volumes/") && !path.contains("/AppTranslocation/")
}

/// Windows: brings the copy the hooks run up to date. An earlier copy still works (the protocol
/// is the same), so a failure only goes to the log.
fn refresh_helper() {
    if !cfg!(windows) {
        return;
    }
    let home = home_dir();
    let Some(src) = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join("utter-agent.exe"))) else { return };
    if home.as_os_str().is_empty() {
        tracing::warn!("no user folder: no helper copy");
        return;
    }
    match helper_copy::refresh(&src, &helper_copy::path(&home)) {
        Ok(outcome) => tracing::info!(?outcome, "helper copy"),
        Err(e) => tracing::warn!("helper copy not updated: {e}"),
    }
}

/// The copy in the user's folder (see `helper_copy`).
#[cfg(windows)]
fn helper_path() -> Option<String> {
    let home = home_dir();
    let path = helper_copy::path(&home);
    (!home.as_os_str().is_empty() && path.is_file()).then(|| path.to_string_lossy().into_owned())
}

/// `utter-agent` next to Utter's own binary, if the hooks may point at it.
#[cfg(not(windows))]
fn helper_path() -> Option<String> {
    let path = std::env::current_exe().ok()?.parent()?.join("utter-agent");
    let path = path.exists().then(|| path.to_string_lossy().into_owned())?;
    if !stable_helper(&path) {
        tracing::warn!(path, "Utter runs from a temporary place: agents not connected");
        return None;
    }
    Some(path)
}

/// Applies the agents part of the settings to the agents' files; returns the settings with
/// Codex's previous `notify` up to date. Called at startup and before every settings save.
pub fn reconcile(mut next: Settings) -> Settings {
    refresh_helper();
    let Some(helper) = helper_path() else {
        tracing::warn!("utter-agent not found next to Utter: agents not connected");
        return next;
    };
    let home = home_dir();
    let detected = install::detect(&home);
    let (status, prev, failures) =
        apply_and_tell(&home, &helper, &next.agents, next.agents_codex_prev_notify.take(), detected);
    *FAILURES.lock().unwrap_or_else(|e| e.into_inner()) = failures;
    tracing::info!(?status, "agents connected");
    next.agents_codex_prev_notify = prev;
    next
}

pub fn status(s: &AgentSettings) -> AgentsStatus {
    let home = home_dir();
    let failures = FAILURES.lock().unwrap_or_else(|e| e.into_inner()).clone();
    status_at(&home, helper_path().as_deref(), s, install::detect(&home), &failures)
}

fn status_at(home: &Path, helper: Option<&str>, s: &AgentSettings, detected: Detected, failures: &Failures) -> AgentsStatus {
    match helper {
        Some(helper) => with_failures(status_in(home, helper, s, detected), failures),
        None => {
            let broken = |on| if on { not_connected("utter-agent not found".into()) } else { Link::Off };
            AgentsStatus { detected, claude_code: broken(s.claude_code), codex: broken(s.codex), codex_heard: heard_marker(home).exists() }
        }
    }
}

// ---------- Events and permissions ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    Allow,
    Always,
    Deny,
    /// «Открыть»: no decision here, Claude Code asks in its own window.
    Open,
}

pub enum Incoming {
    /// Not an event the Drop shows.
    Ignored,
    /// The view changed.
    Updated,
    /// Answer the helper right away.
    Reply(Reply),
    /// A permission request: answer the helper when `rx` resolves.
    Ask { id: u64, rx: oneshot::Receiver<Reply> },
}

#[derive(Default)]
pub struct Core {
    reg: Mutex<Registry>,
    pub broker: Broker,
    /// The helper's ancestors per session: where «Открыть» looks for the app.
    ancestors: Mutex<HashMap<SessionKey, Vec<i32>>>,
}

impl Core {
    fn reg(&self) -> std::sync::MutexGuard<'_, Registry> {
        self.reg.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn receive(&self, req: Request, lang: Lang, now: Instant) -> Incoming {
        let event = match req.source {
            Source::Claude => parse_claude(&req.event, &req.payload, lang),
            // `notify`: Utter's older way in, until the first start of this version takes it out.
            Source::Codex if req.event == "notify" => parse_codex(&req.payload),
            Source::Codex => parse_hook(Agent::Codex, &req.event, &req.payload, lang),
        };
        let Some(event) = event else {
            return if req.wants_reply { Incoming::Reply(Reply::NoDecision) } else { Incoming::Ignored };
        };
        if !req.ancestors.is_empty() {
            if let Ok(mut a) = self.ancestors.lock() {
                a.insert(event.key.clone(), req.ancestors.clone());
            }
        }
        if event.kind == EventKind::Ended {
            // The session's open requests end with it; nobody will click them.
            let open = self.reg().permission_ids(&event.key);
            self.reg().apply(event.clone(), now);
            for id in open {
                self.broker.answer(id, Reply::NoDecision);
            }
            if let Ok(mut a) = self.ancestors.lock() {
                a.remove(&event.key);
            }
            return if req.wants_reply { Incoming::Reply(Reply::NoDecision) } else { Incoming::Updated };
        }
        let id = self.reg().apply(event, now);
        if let Some(id) = id {
            return Incoming::Ask { id, rx: self.broker.open(id) };
        }
        if req.wants_reply {
            return Incoming::Reply(Reply::NoDecision);
        }
        Incoming::Updated
    }

    /// `idle`: no dictation on screen, so the top card is visible and its time runs.
    pub fn tick(&self, now: Instant, idle: bool) {
        let mut reg = self.reg();
        if idle {
            reg.card_shown(now);
            if let Some(Card::Permission { id, .. }) = reg.view().card {
                self.broker.shown(id, now);
            }
        }
        reg.tick(now);
        for id in self.broker.expire(now) {
            reg.resolve_permission(id);
        }
    }

    pub fn answer(&self, id: u64, choice: Choice) {
        let reply = match choice {
            Choice::Allow => Reply::Allow { always: false },
            Choice::Always => Reply::Allow { always: true },
            Choice::Deny => Reply::Deny,
            Choice::Open => Reply::NoDecision,
        };
        self.broker.answer(id, reply);
        self.reg().resolve_permission(id);
    }

    /// The helper went away (Esc in Claude Code, its own timeout): no answer, no card.
    pub fn abandon(&self, id: u64) {
        self.broker.answer(id, Reply::NoDecision);
        self.reg().resolve_permission(id);
    }

    pub fn set_paused(&self, on: bool, now: Instant) {
        for id in self.reg().set_paused(on, now) {
            self.broker.answer(id, Reply::NoDecision);
        }
    }

    pub fn paused(&self) -> bool {
        self.reg().view().paused
    }

    /// Agents switched off: their sessions, cards and waiting requests go.
    pub fn forget_disabled(&self, s: &AgentSettings) {
        use crate::agents::event::Agent;
        for (agent, on) in [(Agent::ClaudeCode, s.claude_code), (Agent::Codex, s.codex)] {
            if !on {
                for id in self.reg().forget_agent(agent) {
                    self.broker.answer(id, Reply::NoDecision);
                }
            }
        }
    }

    pub fn dismiss(&self, now: Instant) {
        self.reg().dismiss_card(now);
    }

    pub fn seen(&self, key: &SessionKey) {
        self.reg().mark_seen(key);
    }

    pub fn ancestors(&self, key: &SessionKey) -> Option<Vec<i32>> {
        self.ancestors.lock().ok()?.get(key).cloned()
    }

    pub fn view(&self) -> AgentView {
        self.reg().view()
    }
}

/// The view as the island gets it: with whether an agent is switched on (the user 2026-11-10:
/// the right ear keeps its three colours while one is).
pub fn with_connection(mut view: AgentView, s: &AgentSettings) -> AgentView {
    view.connected = s.claude_code || s.codex;
    view
}

// ---------- Pointer moves near the top ----------

/// How far below a display's top edge pointer moves matter (the window's height, with slack).
pub const BAND: f64 = 240.0;

/// A move `from_top` points below the display's top: is it in the band now, and must the
/// watcher look at once (in the band, or just left it)?
pub fn pointer_band(from_top: f64, was_inside: bool) -> (bool, bool) {
    let inside = from_top < BAND;
    (inside, inside || was_inside)
}

// ---------- How often the watcher looks ----------

/// 100 ms while a card is open or the pointer is over the ears (hover must feel instant);
/// 300 ms with only dots (an unseen green dot may stay for hours); 500 ms with bare ears
/// (pokes); 1 s otherwise. Review 2026-11-10: 10 Hz for a dot was a constant cost.
/// `rules.ears_poll` is the least while the ears (or the capsule) are up.
pub fn watch_period(view: &AgentView, hover: bool, ears: bool, rules: &PointerRules) -> Duration {
    let ms = if view.card.is_some() || hover {
        100
    } else if !view.rows.is_empty() {
        300
    } else {
        1000
    };
    let period = Duration::from_millis(ms);
    if ears {
        period.min(rules.ears_poll)
    } else {
        period
    }
}

/// Whether the pointer matters at all (otherwise it is not even read).
pub fn needs_pointer(view: &AgentView, ears: bool) -> bool {
    !view.rows.is_empty() || view.card.is_some() || ears
}

/// Whether the pointer can open the island or click on it: where only an island on screen can be
/// hovered, one that is hidden (a game on the whole display) does not see the pointer.
pub fn pointer_matters(view: &AgentView, ears: bool, rules: &PointerRules) -> bool {
    needs_pointer(view, ears) && (!rules.only_shown || ears || view.card.is_some())
}

// ---------- Where the pointer counts as "on the Drop" ----------

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
pub struct Zone {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Zone {
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

/// The strip at the top of the screen (the notch's height, with a little slack) where the window
/// never takes clicks: there a full-screen app shows its menu and title bar, and a window taking
/// the clicks kept them from hiding again (the user 2026-11-10).
pub const TOP_STRIP: f64 = crate::app::island_rules::MAC_POINTER.top_strip;

/// The window takes clicks only right over something to click — `zones`, in the window's own
/// points, as the island page reports them — and never in the top strip (the Mac's).
pub fn takes_clicks(win: Rect, cursor: (f64, f64), zones: &[Zone], rules: &PointerRules) -> bool {
    let (x, y) = (cursor.0 - win.x, cursor.1 - win.y);
    y >= rules.top_strip && zones.iter().any(|z| z.contains(x, y))
}

/// The island is open: a card, or the pointer over the ears with agents to list — or, with an
/// agent connected, an empty list («Агенты свободны») so the Drop can still be poked.
pub fn opens(connected: bool, rows: bool, card: bool, hover: bool) -> bool {
    card || (hover && (rows || connected))
}

/// Where the pointer keeps the island open, or opens it, in the window's screen frame (top-left
/// points). Closed: the ears or the capsule. Open: the whole window, or (with `open_slack`) the
/// island itself — `island`, in the window's own points, once the page has told it — and a little around it.
pub fn hover_zone(win: Rect, open: bool, island: Option<Zone>, rules: &PointerRules) -> Zone {
    let (w, h) = rules.closed;
    let closed = Zone { x: win.x + (win.w - w) / 2.0, y: win.y, w, h };
    if !open {
        return closed;
    }
    let Some(slack) = rules.open_slack else {
        return Zone { x: win.x, y: win.y, w: win.w, h: win.h };
    };
    let z = island.map_or(closed, |i| Zone { x: win.x + i.x, y: win.y + i.y, ..i });
    Zone { x: z.x - slack, y: z.y - slack, w: z.w + 2.0 * slack, h: z.h + 2.0 * slack }
}

// ---------- In the app ----------

pub use glue::*;

mod glue {
    use super::*;
    use crate::agents::{host, transport, wire};
    use crate::app::commands::AppState;
    use crate::app::orchestrator::AppStatus;
    use crate::app::island_rules::{next_look, pointer_rules, HoverDwell};
    use crate::app::{overlay, overlay_rest, tray};
    use tauri::{AppHandle, Emitter, Manager, State};
    use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};

    /// Managed by the app: the service's state.
    pub struct Agents {
        pub core: Arc<Core>,
        shown: Mutex<Shown>,
        /// What the island page tells about itself.
        hits: Mutex<Hits>,
        /// Woken by pointer moves near the top: the island opens without waiting for a poll.
        wake: Arc<tokio::sync::Notify>,
    }

    /// In window points.
    #[derive(Clone, Default)]
    struct Hits {
        /// What can be clicked: buttons, rows, the Drop.
        zones: Vec<Zone>,
        /// The open island itself.
        island: Option<Zone>,
    }

    /// What the window currently shows for the agents, so only changes go out.
    #[derive(Default)]
    struct Shown {
        view: Option<AgentView>,
        hover: bool,
        clickable: Option<bool>,
        /// The window was brought up for a card while the ears were off (a full-screen app).
        forced: bool,
    }

    fn lang(app: &AppHandle) -> Lang {
        let ui = app.try_state::<AppState>().map(|s| s.shared.settings().ui_language).unwrap_or(crate::settings::UiLanguage::Auto);
        tray::resolve_lang(ui, sys_locale::get_locale().as_deref())
    }

    fn settings(app: &AppHandle) -> Settings {
        app.try_state::<AppState>().map(|s| s.shared.settings()).unwrap_or_default()
    }

    /// The agents part of the settings changed: forget what was switched off, show the rest.
    pub fn settings_changed(app: &AppHandle, s: &AgentSettings) {
        if let Some(agents) = app.try_state::<Agents>() {
            agents.core.forget_disabled(s);
        }
        publish(app);
    }

    /// Sends the view to the island if it changed.
    pub fn publish(app: &AppHandle) {
        let Some(agents) = app.try_state::<Agents>() else { return };
        let view = with_connection(agents.core.view(), &settings(app).agents);
        let mut shown = agents.shown.lock().unwrap_or_else(|e| e.into_inner());
        if shown.view.as_ref() != Some(&view) {
            let _ = app.emit_to(overlay::LABEL, "overlay://agents", &view);
            shown.view = Some(view);
        }
    }

    pub fn spawn(app: AppHandle) {
        let core = Arc::new(Core::default());
        let wake = Arc::new(tokio::sync::Notify::new());
        app.manage(Agents { core: core.clone(), shown: Mutex::new(Shown::default()), hits: Mutex::new(Hits::default()), wake: wake.clone() });
        let _ = app.run_on_main_thread(move || watch_pointer(wake));
        tauri::async_runtime::spawn(listen(app.clone(), core.clone()));
        tauri::async_runtime::spawn(watch(app, core));
    }

    async fn listen(app: AppHandle, core: Arc<Core>) {
        let mut listener = match wire::endpoint().and_then(|path| transport::Listener::bind(&path)) {
            Ok(l) => l,
            Err(e) => {
                tracing::warn!("agents socket not opened: {e}");
                return;
            }
        };
        tracing::info!("agents socket open");
        loop {
            match listener.accept().await {
                Ok(stream) => {
                    tauri::async_runtime::spawn(connection(app.clone(), core.clone(), stream));
                }
                // A persistent error (out of file descriptors) must not spin a core (review 2026-11-10).
                Err(e) => {
                    tracing::warn!("agents socket: {e}");
                    tokio::time::sleep(Duration::from_millis(500)).await;
                }
            }
        }
    }

    fn enabled(s: &Settings, source: Source) -> bool {
        match source {
            Source::Claude => s.agents.claude_code,
            Source::Codex => s.agents.codex,
        }
    }

    async fn connection<S>(app: AppHandle, core: Arc<Core>, stream: S)
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let (read, mut write) = tokio::io::split(stream);
        let mut line = String::new();
        let mut reader = BufReader::new(read.take(LINE_MAX));
        if reader.read_line(&mut line).await.is_err() {
            return;
        }
        let Ok(req) = serde_json::from_str::<Request>(&line) else { return };
        if cfg!(windows) {
            // With the helper's own log, one report tells whether an event was sent at all. Its
            // name only, never what it carries.
            tracing::info!(source = ?req.source, event = wire::event_name(&req.event), "agent event");
        }
        let s = settings(&app);
        if enabled(&s, req.source) {
            mark_heard(&home_dir(), &req);
        }
        let incoming = if enabled(&s, req.source) {
            core.receive(req, lang(&app), Instant::now())
        } else if req.wants_reply {
            Incoming::Reply(Reply::NoDecision)
        } else {
            Incoming::Ignored
        };
        publish(&app);
        let reply = match incoming {
            Incoming::Ignored | Incoming::Updated => None,
            Incoming::Reply(r) => Some(r),
            Incoming::Ask { id, rx } => {
                tracing::info!(id, "agent asks for permission");
                // The helper sends nothing more: anything read here is its end (Esc in Claude
                // Code, its own timeout). Then the card must go (review 2026-11-10).
                let mut rest = [0u8; 1];
                let r = tokio::select! {
                    r = rx => r.unwrap_or(Reply::NoDecision),
                    _ = reader.read(&mut rest) => {
                        core.abandon(id);
                        tracing::info!(id, "the agent stopped waiting");
                        Reply::NoDecision
                    }
                };
                tracing::info!(id, ?r, "permission answered");
                publish(&app);
                Some(r)
            }
        };
        if let Some(r) = reply {
            match write.write_all(r.to_line().as_bytes()).await {
                Ok(()) => transport::wait_closed(&mut reader).await,
                Err(e) if cfg!(windows) => tracing::warn!("agents pipe, answering: {e}"),
                Err(_) => {}
            }
        }
    }

    fn busy(app: &AppHandle) -> bool {
        let pill = app
            .try_state::<overlay_rest::RestPresence>()
            .and_then(|p| p.0.lock().ok().map(|p| p.busy))
            .unwrap_or(false);
        pill || tray::current_status(app) != AppStatus::Idle
    }

    fn ears_shown(app: &AppHandle) -> bool {
        app.try_state::<overlay_rest::RestPresence>().and_then(|p| p.0.lock().ok().map(|p| p.shown)).unwrap_or(false)
    }

    /// A card or the list is open.
    pub fn island_open(app: &AppHandle) -> bool {
        let Some(agents) = app.try_state::<Agents>() else { return false };
        let view = with_connection(agents.core.view(), &settings(app).agents);
        let hover = agents.shown.lock().unwrap_or_else(|e| e.into_inner()).hover;
        opens(view.connected, !view.rows.is_empty(), view.card.is_some(), hover)
    }

    /// Whether a card is open (a permission request, «закончил» …).
    pub fn card_open(app: &AppHandle) -> bool {
        app.try_state::<Agents>().is_some_and(|agents| agents.core.view().card.is_some())
    }

    /// The window's frame and the pointer, in the same points: the screen's on the Mac, the
    /// window's own on Windows (see `point_in_window`).
    #[cfg(not(windows))]
    fn pointer(app: &AppHandle, cache: &FrameCache) -> Option<(Rect, (f64, f64))> {
        let point = overlay_rest::cursor_point()?;
        Some((frame(app, cache)?, point))
    }

    #[cfg(windows)]
    fn pointer(_app: &AppHandle, _cache: &FrameCache) -> Option<(Rect, (f64, f64))> {
        let (w, h) = crate::app::island_rules::WINDOW;
        Some((Rect { x: 0.0, y: 0.0, w, h }, overlay::pointer()?))
    }

    type FrameCache = Mutex<Option<(Rect, Instant)>>;

    /// The overlay window's frame, read at most once a second: each read waits for the main
    /// thread three times, and the frame changes only when the window is placed.
    #[cfg(not(windows))]
    fn frame(app: &AppHandle, cache: &FrameCache) -> Option<Rect> {
        let cached = *cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((r, at)) = cached {
            if at.elapsed() < Duration::from_secs(1) {
                return Some(r);
            }
        }
        // No lock held while waiting for the main thread.
        let r = window_rect(app)?;
        *cache.lock().unwrap_or_else(|e| e.into_inner()) = Some((r, Instant::now()));
        Some(r)
    }

    /// The overlay window's frame in screen points (top-left).
    #[cfg(not(windows))]
    fn window_rect(app: &AppHandle) -> Option<Rect> {
        let w = app.get_webview_window(overlay::LABEL)?;
        let (pos, size, scale) = (w.outer_position().ok()?, w.outer_size().ok()?, w.scale_factor().ok()?);
        Some(Rect { x: pos.x as f64 / scale, y: pos.y as f64 / scale, w: size.width as f64 / scale, h: size.height as f64 / scale })
    }

    /// Between two full looks: whether the window must take clicks now. Only that — hovering has
    /// its own pace.
    fn follow_clicks(app: &AppHandle, agents: &Agents, cache: &FrameCache, rules: &PointerRules) {
        if busy(app) {
            return;
        }
        let clickable = pointer(app, cache).is_some_and(|(win, p)| {
            let zones = agents.hits.lock().unwrap_or_else(|e| e.into_inner()).zones.clone();
            takes_clicks(win, p, &zones, rules)
        });
        let changed = agents.shown.lock().unwrap_or_else(|e| e.into_inner()).clickable.replace(clickable) != Some(clickable);
        if changed {
            if let Some(w) = app.get_webview_window(overlay::LABEL) {
                overlay::set_click_through(&w, !clickable);
            }
        }
    }

    /// Every 100 ms while there are agents, 500 ms while only the ears are up (pokes at the Drop,
    /// spec §3.6), 1 s otherwise: time for cards and permissions, the pointer over the ears,
    /// whether the window takes clicks.
    /// The watcher never holds `shown` while it calls into Tauri: window getters and setters wait
    /// for the main thread, where the agent commands lock `shown` (review 2026-11-10: deadlock).
    async fn watch(app: AppHandle, core: Arc<Core>) {
        let frame_cache: FrameCache = Mutex::new(None);
        let rules = pointer_rules();
        let mut dwell = HoverDwell::default();
        loop {
            let Some(agents) = app.try_state::<Agents>() else {
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            };
            let hover = agents.shown.lock().unwrap_or_else(|e| e.into_inner()).hover;
            let view = core.view();
            let now = Instant::now();
            let period = watch_period(&view, hover, ears_shown(&app), rules);
            // The island opens as soon as the pointer has rested on it, not at the next look.
            let next = now + dwell.left(now, rules.dwell).map_or(period, |left| left.min(period));
            let open = hover || view.card.is_some();
            loop {
                let left = next.saturating_duration_since(Instant::now());
                let nap = next_look(left, open, rules);
                tokio::select! {
                    _ = tokio::time::sleep(nap) => {}
                    _ = agents.wake.notified() => break,
                }
                if nap == left {
                    break;
                }
                follow_clicks(&app, &agents, &frame_cache, rules);
            }
            let idle = !busy(&app);
            core.tick(Instant::now(), idle);
            publish(&app);
            let view = core.view();
            if !idle {
                // The dictation owns the window; take it back when it is over.
                agents.shown.lock().unwrap_or_else(|e| e.into_inner()).clickable = None;
                continue;
            }
            let ears = ears_shown(&app);
            let card = view.card.is_some();
            let connected = with_connection(view.clone(), &settings(&app).agents).connected;
            let open = opens(connected, !view.rows.is_empty(), card, hover);
            let seen = if pointer_matters(&view, ears, rules) { pointer(&app, &frame_cache) } else { None };
            let (over, clickable) = match seen {
                Some((win, p)) => {
                    let hits = agents.hits.lock().unwrap_or_else(|e| e.into_inner()).clone();
                    let over = hover_zone(win, open, hits.island, rules).contains(p.0, p.1);
                    (over, takes_clicks(win, p, &hits.zones, rules))
                }
                None => (false, false),
            };
            let over = dwell.update(over, open, Instant::now(), rules.dwell);
            // Decide under the lock, act after it.
            let (hover_changed, clickable_changed, force_show, force_hide) = {
                let mut shown = agents.shown.lock().unwrap_or_else(|e| e.into_inner());
                let hover_changed = over != shown.hover;
                shown.hover = over;
                let clickable_changed = shown.clickable != Some(clickable);
                shown.clickable = Some(clickable);
                // A card must be seen even when the ears are off (a full-screen app).
                let force_show = card && !shown.forced && !ears;
                let force_hide = !card && shown.forced;
                if force_show {
                    shown.forced = true;
                }
                if force_hide {
                    shown.forced = false;
                }
                (hover_changed, clickable_changed, force_show, force_hide)
            };
            if hover_changed {
                tracing::info!(over, "agents hover");
                let _ = app.emit_to(overlay::LABEL, "overlay://agent-hover", serde_json::json!({ "over": over }));
            }
            if clickable_changed {
                if let Some(w) = app.get_webview_window(overlay::LABEL) {
                    overlay::set_click_through(&w, !clickable);
                }
            }
            if force_show {
                let a = app.clone();
                let _ = app.run_on_main_thread(move || overlay::show_for_agents(&a));
            } else if force_hide {
                let a = app.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(overlay::HIDE_AFTER).await;
                    let b = a.clone();
                    let _ = a.run_on_main_thread(move || {
                        let card_back = b.try_state::<Agents>().is_some_and(|ag| ag.core.view().card.is_some());
                        if !card_back && !ears_shown(&b) && !busy(&b) {
                            overlay::hide_window(&b);
                        }
                    });
                });
            }
        }
    }

    /// Wakes the watcher on every pointer move near the top of a display (and on leaving it), so
    /// hovering the notch opens the island at once (the user 2026-11-10). A global monitor sees
    /// moves over other apps only — exactly where the pointer is when it reaches the notch.
    /// Must run on the main thread.
    #[cfg(target_os = "macos")]
    fn watch_pointer(wake: Arc<tokio::sync::Notify>) {
        use objc2_app_kit::{NSEvent, NSEventMask};
        use std::sync::atomic::{AtomicBool, Ordering};
        let inside = AtomicBool::new(false);
        let block = block2::RcBlock::new(move |_event: std::ptr::NonNull<NSEvent>| {
            let Some((_, y)) = overlay_rest::cursor_point() else { return };
            let top = overlay_rest::cursor_screen().map(|r| r.y).unwrap_or(0.0);
            let (now_inside, look) = pointer_band(y - top, inside.load(Ordering::Relaxed));
            inside.store(now_inside, Ordering::Relaxed);
            if look {
                wake.notify_one();
            }
        });
        let mask = NSEventMask::MouseMoved | NSEventMask::LeftMouseDragged;
        match NSEvent::addGlobalMonitorForEventsMatchingMask_handler(mask, &block) {
            // The monitor lives as long as Utter.
            Some(monitor) => std::mem::forget(monitor),
            None => tracing::warn!("pointer monitor not installed: hover waits for the poll"),
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn watch_pointer(_wake: Arc<tokio::sync::Notify>) {}

    /// «Пауза агентов» from the menu: no cards; open permission requests go back to the agent.
    pub fn set_paused(app: &AppHandle, on: bool) {
        let Some(agents) = app.try_state::<Agents>() else { return };
        agents.core.set_paused(on, Instant::now());
        tracing::info!(on, "agents paused");
        publish(app);
    }

    /// Brings the window the session runs in forward. On its own thread: another program may be
    /// slow to answer. The log has the program and the outcome, never a window's title.
    #[cfg(windows)]
    fn open_host(app: &AppHandle, key: &SessionKey) {
        use crate::agents::win_host;
        let Some(agents) = app.try_state::<Agents>() else { return };
        let ancestors = agents.core.ancestors(key).unwrap_or_default();
        let agent = key.agent;
        std::thread::spawn(move || {
            let windows = win_host::windows();
            let picked = host::pick_window(agent, &ancestors, &windows);
            match picked.and_then(|hwnd| windows.iter().find(|w| w.hwnd == hwnd)) {
                Some(w) => {
                    let outcome = win_host::bring_forward(w.hwnd);
                    tracing::info!(exe = w.exe, ?outcome, "agent window opened");
                }
                None => tracing::info!(?agent, parents = ancestors.len(), windows = windows.len(), "no window for the agent session"),
            }
        });
    }

    /// Brings the app the session runs in forward, with its desktop.
    #[cfg(not(windows))]
    fn open_host(app: &AppHandle, key: &SessionKey) {
        let Some(agents) = app.try_state::<Agents>() else { return };
        let ancestors = agents.core.ancestors(key).unwrap_or_default();
        let agent = key.agent;
        let _ = app.run_on_main_thread(move || {
            let chain = host::parent_chain(&ancestors);
            match host::host_to_open(agent, &chain) {
                Some(h) => {
                    tracing::info!(?h, "opening the agent's app");
                    host::activate(&h);
                }
                None => tracing::info!(parents = ancestors.len(), "no app found for the agent session"),
            }
        });
    }

    #[tauri::command]
    pub fn agents_status(state: State<AppState>) -> AgentsStatus {
        status(&state.shared.settings().agents)
    }

    #[tauri::command]
    pub fn agents_view(app: AppHandle, agents: State<Agents>) -> AgentView {
        with_connection(agents.core.view(), &settings(&app).agents)
    }

    #[tauri::command]
    pub fn agent_permission(app: AppHandle, agents: State<Agents>, id: u64, choice: Choice) {
        let key = match agents.core.view().card {
            Some(Card::Permission { id: i, key, .. }) if i == id => Some(key),
            _ => None,
        };
        agents.core.answer(id, choice);
        if choice == Choice::Open {
            if let Some(key) = key {
                open_host(&app, &key);
            }
        }
        publish(&app);
    }

    #[tauri::command]
    pub fn agent_open(app: AppHandle, agents: State<Agents>, key: SessionKey) {
        tracing::info!(?key, "agent open clicked");
        agents.core.seen(&key);
        open_host(&app, &key);
        publish(&app);
    }

    /// The island page tells where its buttons, rows and the Drop are, and the open island
    /// itself (window points).
    #[tauri::command]
    pub fn agent_hit_zones(agents: State<Agents>, zones: Vec<Zone>, island: Option<Zone>) {
        *agents.hits.lock().unwrap_or_else(|e| e.into_inner()) = Hits { zones, island };
    }

    #[tauri::command]
    pub fn agent_dismiss(app: AppHandle, agents: State<Agents>) {
        agents.core.dismiss(Instant::now());
        publish(&app);
    }

    #[tauri::command]
    pub fn agent_seen(app: AppHandle, agents: State<Agents>, key: SessionKey) {
        agents.core.seen(&key);
        publish(&app);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::wire::{Request, Source};
    use crate::app::island_rules::{FLOATING_POINTER, MAC_POINTER};
    use serde_json::json;

    const HELPER: &str = "/Applications/Utter.app/Contents/MacOS/utter-agent";
    #[cfg(unix)]
    const SKY: &str = "/Applications/OpenAI.app/Contents/Helpers/SkyComputerUseClient";
    const BOTH: Detected = Detected { claude_code: true, codex: true };

    fn home() -> tempfile::TempDir {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir(home.path().join(".claude")).unwrap();
        std::fs::create_dir(home.path().join(".codex")).unwrap();
        home
    }

    fn on(claude_code: bool, codex: bool) -> AgentSettings {
        AgentSettings { claude_code, codex }
    }


    #[cfg(unix)]
    #[test]
    fn apply_settings_on_off_round_trip() {
        let home = home();
        let claude = home.path().join(".claude/settings.json");
        let config = home.path().join(".codex/config.toml");
        let hooks = home.path().join(".codex/hooks.json");
        std::fs::write(&claude, "{\n  \"model\": \"opus\"\n}\n").unwrap();
        // Codex's own `notify` (Computer Use) is not Utter's business any more.
        let config_before = format!("model = \"gpt-5\"\nnotify = [\"{SKY}\", \"turn-ended\"]\n");
        std::fs::write(&config, &config_before).unwrap();

        let (status, prev) = apply_in(home.path(), HELPER, &on(true, true), None, BOTH);
        assert_eq!(status.claude_code, Link::On);
        assert_eq!(status.codex, Link::On);
        assert_eq!(prev, None);
        assert!(install::claude_installed(&std::fs::read_to_string(&claude).unwrap(), HELPER, HookStyle::current()));
        let link = codex_helper_link(home.path());
        assert!(install::codex_hooks_installed(&std::fs::read_to_string(&hooks).unwrap(), &link.to_string_lossy()));
        assert_eq!(std::fs::read_link(&link).unwrap(), Path::new(HELPER));
        assert_eq!(std::fs::read_to_string(&config).unwrap(), config_before);
        // The check alone says the same and changes nothing.
        assert_eq!(status_in(home.path(), HELPER, &on(true, true), BOTH), status);

        let (status, _) = apply_in(home.path(), HELPER, &on(false, false), None, BOTH);
        assert_eq!((status.claude_code, status.codex), (Link::Off, Link::Off));
        let claude_after: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&claude).unwrap()).unwrap();
        assert_eq!(claude_after, json!({"model": "opus"}));
        assert_eq!(std::fs::read_to_string(&hooks).unwrap(), "{}\n");
        assert!(std::fs::symlink_metadata(&link).is_err(), "the link goes with the hooks");
        assert_eq!(std::fs::read_to_string(&config).unwrap(), config_before);
    }

    #[cfg(unix)]
    #[test]
    fn codex_migrates_from_notify() {
        // Before 2026-11-13 Utter sat first in Codex's `notify` and chained the previous command.
        let home = home();
        let config = home.path().join(".codex/config.toml");
        let before = format!("model = \"gpt-5\"\nnotify = [\"{SKY}\", \"turn-ended\"]\n");
        let (old, prev) = install::codex_install(Some(&before), HELPER).unwrap();
        std::fs::write(&config, &old).unwrap();
        let (status, kept) = apply_in(home.path(), HELPER, &on(false, true), prev, BOTH);
        assert_eq!(status.codex, Link::On);
        assert_eq!(kept, None);
        assert_eq!(std::fs::read_to_string(&config).unwrap(), before);
        assert!(home.path().join(".codex/hooks.json").exists());
    }

    #[cfg(unix)]
    #[test]
    fn codex_link_follows_a_moved_helper() {
        let home = home();
        let hooks = home.path().join(".codex/hooks.json");
        apply_in(home.path(), HELPER, &on(false, true), None, BOTH);
        let text = std::fs::read_to_string(&hooks).unwrap();
        let moved = "/Users/me/Desktop/Translate/target/Utter.app/Contents/MacOS/utter-agent";
        let (status, _) = apply_in(home.path(), moved, &on(false, true), None, BOTH);
        assert_eq!(status.codex, Link::On);
        assert_eq!(std::fs::read_link(codex_helper_link(home.path())).unwrap(), Path::new(moved));
        assert_eq!(std::fs::read_to_string(&hooks).unwrap(), text, "the hooks' text, and so Codex's trust, stays");
    }

    #[cfg(unix)]
    #[test]
    fn creates_missing_agent_files() {
        let home = home();
        let (status, prev) = apply_in(home.path(), HELPER, &on(true, true), None, BOTH);
        assert_eq!((status.claude_code, status.codex), (Link::On, Link::On));
        assert_eq!(prev, None);
        assert!(home.path().join(".claude/settings.json").exists());
        assert!(home.path().join(".codex/hooks.json").exists());
        assert!(!home.path().join(".codex/config.toml").exists(), "nothing to take out, nothing written");
    }

    #[test]
    fn broken_file_reports_broken_and_untouched() {
        let home = home();
        let claude = home.path().join(".claude/settings.json");
        std::fs::write(&claude, "{oops").unwrap();
        let (status, _) = apply_in(home.path(), HELPER, &on(true, false), None, BOTH);
        assert!(matches!(status.claude_code, Link::Broken(_)));
        assert_eq!(std::fs::read_to_string(&claude).unwrap(), "{oops");
    }

    #[test]
    fn bom_is_kept() {
        // Notepad and PowerShell 5.1 may put a UTF-8 mark first.
        const BOM: &[u8] = b"\xEF\xBB\xBF";
        let home = home();
        let claude = home.path().join(".claude/settings.json");
        std::fs::write(&claude, [BOM, b"{\r\n  \"model\": \"opus\"\r\n}\r\n"].concat()).unwrap();
        let json_after = |claude: &Path| {
            let bytes = std::fs::read(claude).unwrap();
            let rest = bytes.strip_prefix(BOM).expect("the mark is kept");
            serde_json::from_slice::<serde_json::Value>(rest).expect("one mark, then JSON")
        };
        let (status, _) = apply_in(home.path(), HELPER, &on(true, false), None, BOTH);
        assert_eq!(status.claude_code, Link::On);
        assert_eq!(json_after(&claude)["model"], "opus");
        let (status, _) = apply_in(home.path(), HELPER, &on(false, false), None, BOTH);
        assert_eq!(status.claude_code, Link::Off);
        assert_eq!(json_after(&claude), json!({"model": "opus"}));
    }

    #[test]
    fn corrupt_file_with_bom_is_untouched() {
        let home = home();
        let claude = home.path().join(".claude/settings.json");
        std::fs::write(&claude, b"\xEF\xBB\xBF{oops").unwrap();
        let (status, _) = apply_in(home.path(), HELPER, &on(true, false), None, BOTH);
        assert!(matches!(status.claude_code, Link::Broken(_)));
        assert_eq!(std::fs::read(&claude).unwrap(), b"\xEF\xBB\xBF{oops");
    }

    #[test]
    fn a_failed_write_says_why() {
        // The settings file's place is taken by a folder of the temporary file's name.
        let home = home();
        let claude = home.path().join(".claude/settings.json");
        std::fs::write(&claude, "{}").unwrap();
        for tmp in ["settings.json.tmp", "settings.json.mode.tmp"] {
            std::fs::create_dir(home.path().join(".claude").join(tmp)).unwrap();
        }
        let (status, _) = apply_in(home.path(), HELPER, &on(true, false), None, BOTH);
        let (Link::Broken(why) | Link::NotConnected(why)) = status.claude_code else { panic!("no reason") };
        assert_ne!(why, "not connected", "the write's own error");
        assert_eq!(std::fs::read_to_string(&claude).unwrap(), "{}");
    }

    /// What the settings page asks for later, when nothing is written: still the write's own error.
    #[test]
    fn the_page_gets_the_writes_own_error() {
        let home = home();
        let claude = home.path().join(".claude/settings.json");
        std::fs::write(&claude, "{}").unwrap();
        for tmp in ["settings.json.tmp", "settings.json.mode.tmp"] {
            std::fs::create_dir(home.path().join(".claude").join(tmp)).unwrap();
        }
        let s = on(true, false);
        let (_, _, failures) = apply_and_tell(home.path(), HELPER, &s, None, BOTH);
        let later = status_at(home.path(), Some(HELPER), &s, BOTH, &failures);
        assert_eq!(Some(later.claude_code), failures.claude.clone().map(not_connected), "{failures:?}");
        // Connected after all: no old error.
        let text = install::claude_install(Some("{}"), HELPER, HookStyle::current()).unwrap();
        std::fs::write(&claude, text).unwrap();
        assert_eq!(status_at(home.path(), Some(HELPER), &s, BOTH, &failures).claude_code, Link::On);
        // A damaged file is a damaged file, whatever happened before.
        std::fs::write(&claude, "{oops").unwrap();
        let link = status_at(home.path(), Some(HELPER), &s, BOTH, &failures).claude_code;
        assert!(matches!(&link, Link::Broken(why) if Some(why) != failures.claude.as_ref()), "{link:?}");
    }

    #[test]
    fn only_a_damaged_file_is_called_damaged_on_windows() {
        let home = home();
        let missing = status_at(home.path(), None, &on(true, true), BOTH, &Failures::default());
        assert_eq!(missing.claude_code, not_connected("utter-agent not found".into()));
        assert_eq!(missing.codex, not_connected("utter-agent not found".into()));
        let hooks_gone = status_at(home.path(), Some(HELPER), &on(true, false), BOTH, &Failures::default());
        assert_eq!(hooks_gone.claude_code, not_connected("not connected".into()));
        assert_eq!(matches!(hooks_gone.claude_code, Link::NotConnected(_)), cfg!(windows), "the Mac's page is as before");
        assert_eq!(
            serde_json::to_value(Link::NotConnected("why".into())).unwrap(),
            json!({"kind": "not_connected", "message": "why"})
        );
    }

    /// Opened by another program: 0 — nobody else may even read it; 1 (FILE_SHARE_READ) — read, not replace.
    #[cfg(windows)]
    #[test]
    fn locked_file_is_left_alone() {
        use std::os::windows::fs::OpenOptionsExt;
        for share in [0, 1] {
            let home = home();
            let claude = home.path().join(".claude/settings.json");
            std::fs::write(&claude, "{}").unwrap();
            let lock = std::fs::OpenOptions::new().read(true).share_mode(share).open(&claude).unwrap();
            let (status, _) = apply_in(home.path(), HELPER, &on(true, false), None, BOTH);
            assert!(matches!(status.claude_code, Link::NotConnected(_)), "share {share}: {:?}", status.claude_code);
            drop(lock);
            assert_eq!(std::fs::read_to_string(&claude).unwrap(), "{}");
            assert_eq!(std::fs::read_dir(home.path().join(".claude")).unwrap().count(), 1, "nothing left beside it");
        }
    }

    #[test]
    fn unsupported_path_has_its_own_name_for_the_page() {
        assert_eq!(serde_json::to_value(Link::UnsupportedPath).unwrap(), json!({"kind": "unsupported_path"}));
    }

    /// A user's folder with this name, with both agents in it.
    #[cfg(windows)]
    fn named_home(root: &Path, name: &str) -> PathBuf {
        let home = root.join(name);
        std::fs::create_dir_all(home.join(".claude")).unwrap();
        std::fs::create_dir_all(home.join(".codex")).unwrap();
        home
    }

    #[cfg(windows)]
    #[test]
    fn unsupported_path_writes_nothing() {
        let root = tempfile::tempdir().unwrap();
        let home = named_home(root.path(), "a&b");
        let hooks = home.join(".codex/hooks.json");
        let (status, _) = apply_in(&home, HELPER, &on(true, true), None, BOTH);
        assert_eq!((&status.claude_code, &status.codex), (&Link::On, &Link::UnsupportedPath), "Claude Code needs no shell");
        assert!(!hooks.exists());
        std::fs::write(&hooks, "{\"description\": \"mine\"}").unwrap();
        let (status, _) = apply_in(&home, HELPER, &on(false, true), None, BOTH);
        assert_eq!(status.codex, Link::UnsupportedPath);
        assert_eq!(std::fs::read_to_string(&hooks).unwrap(), "{\"description\": \"mine\"}");
    }

    #[cfg(windows)]
    #[test]
    fn same_codex_command_after_an_update() {
        let root = tempfile::tempdir().unwrap();
        for name in ["me", "Иван Петров"] {
            let home = named_home(root.path(), name);
            let hooks = home.join(".codex/hooks.json");
            let foreign = json!({"hooks": {"Stop": [{"hooks": [{"type": "command", "command": "say done"}]}]}});
            std::fs::write(&hooks, foreign.to_string()).unwrap();
            let copy = helper_copy::path(&home);
            let src = home.join("new.exe");
            let mut texts = Vec::new();
            for version in ["one", "two"] {
                std::fs::write(&src, version).unwrap();
                assert_eq!(helper_copy::refresh(&src, &copy), Ok(helper_copy::CopyOutcome::Updated));
                let (status, _) = apply_in(&home, &copy.to_string_lossy(), &on(false, true), None, BOTH);
                assert_eq!(status.codex, Link::On, "{name}");
                texts.push(std::fs::read_to_string(&hooks).unwrap());
            }
            // Codex trusts a hook by its text.
            assert_eq!(texts[0], texts[1], "{name}");
            assert!(texts[0].contains("/.utter/bin/utter-agent.exe codex-hook Stop"), "{}", texts[0]);
            let (status, _) = apply_in(&home, &copy.to_string_lossy(), &on(false, false), None, BOTH);
            assert_eq!(status.codex, Link::Off);
            let after: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&hooks).unwrap()).unwrap();
            assert_eq!(after, foreign);
            assert!(copy.exists(), "the copy stays");
        }
    }

    #[cfg(windows)]
    #[test]
    fn codex_config_is_not_touched_on_windows() {
        let home = home();
        let config = home.path().join(".codex/config.toml");
        std::fs::write(&config, "notify = [\"utter-agent\", \"codex\"]\n").unwrap();
        apply_in(home.path(), HELPER, &on(true, true), None, BOTH);
        apply_in(home.path(), HELPER, &on(false, false), None, BOTH);
        assert_eq!(std::fs::read_to_string(&config).unwrap(), "notify = [\"utter-agent\", \"codex\"]\n");
    }

    #[test]
    fn missing_agent_is_missing_and_untouched() {
        let home = tempfile::tempdir().unwrap();
        let none = Detected { claude_code: false, codex: false };
        let (status, _) = apply_in(home.path(), HELPER, &on(true, true), None, none);
        assert_eq!((status.claude_code, status.codex), (Link::Missing, Link::Missing));
        assert!(!home.path().join(".claude").exists());
        assert!(!home.path().join(".codex").exists());
    }

    #[cfg(unix)]
    #[test]
    fn writes_through_a_symlinked_settings_file() {
        // Dotfile managers keep ~/.claude/settings.json as a link: the link must stay a link.
        let home = home();
        let real = home.path().join("dotfiles-settings.json");
        std::fs::write(&real, "{}").unwrap();
        let link = home.path().join(".claude/settings.json");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        apply_in(home.path(), HELPER, &on(true, false), None, BOTH);
        assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert!(install::claude_installed(&std::fs::read_to_string(&real).unwrap(), HELPER, HookStyle::current()));
    }

    fn request(event: &str, payload: serde_json::Value) -> Request {
        Request { v: 1, source: Source::Claude, event: event.into(), payload, ancestors: vec![10, 1], wants_reply: event == "PermissionRequest" }
    }

    fn permission() -> Request {
        request(
            "PermissionRequest",
            json!({"session_id":"s","cwd":"/p","tool_name":"Bash","tool_input":{"command":"ls"},
                   "permission_suggestions":[{"type":"addRules"}]}),
        )
    }

    #[tokio::test]
    async fn permission_during_dictation_waits_until_idle() {
        let t = Instant::now();
        let core = Core::default();
        let Incoming::Ask { id, rx } = core.receive(permission(), Lang::En, t) else { panic!() };
        // A dictation is on: the card is not on screen, its 30 s do not run.
        core.tick(t + Duration::from_secs(60), false);
        assert!(core.broker.pending().contains(&id));
        // The dictation ended: shown now, 30 s from here.
        core.tick(t + Duration::from_secs(61), true);
        core.tick(t + Duration::from_secs(90), true);
        assert!(core.broker.pending().contains(&id));
        core.tick(t + Duration::from_secs(91), true);
        assert_eq!(rx.await.unwrap(), Reply::NoDecision);
        assert_eq!(core.view().card, None);
    }

    #[tokio::test]
    async fn answer_reaches_helper_and_clears_card() {
        let t = Instant::now();
        let core = Core::default();
        let Incoming::Ask { id, rx } = core.receive(permission(), Lang::En, t) else { panic!() };
        core.answer(id, Choice::Always);
        assert_eq!(rx.await.unwrap(), Reply::Allow { always: true });
        assert_eq!(core.view().card, None);
    }

    #[test]
    fn paused_request_gets_no_decision_at_once() {
        let t = Instant::now();
        let core = Core::default();
        core.set_paused(true, t);
        assert!(matches!(core.receive(permission(), Lang::En, t), Incoming::Reply(Reply::NoDecision)));
    }

    #[tokio::test]
    async fn pausing_answers_open_requests() {
        let t = Instant::now();
        let core = Core::default();
        let Incoming::Ask { rx, .. } = core.receive(permission(), Lang::En, t) else { panic!() };
        core.set_paused(true, t);
        assert_eq!(rx.await.unwrap(), Reply::NoDecision);
    }

    #[test]
    fn pause_item_toggles_registry() {
        let t = Instant::now();
        let core = Core::default();
        core.set_paused(true, t);
        assert!(core.view().paused);
        assert!(core.paused());
        core.set_paused(false, t);
        assert!(!core.view().paused);
        assert!(!core.paused());
    }

    #[tokio::test]
    async fn helper_gone_clears_card() {
        // Review 2026-11-10: Esc in Claude Code (or its own timeout) closes the helper; the card
        // must go and nobody may answer into the void.
        let t = Instant::now();
        let core = Core::default();
        let Incoming::Ask { id, rx } = core.receive(permission(), Lang::En, t) else { panic!() };
        core.abandon(id);
        assert_eq!(rx.await.unwrap(), Reply::NoDecision);
        assert_eq!(core.view().card, None);
        assert!(core.broker.pending().is_empty());
    }

    #[tokio::test]
    async fn ended_session_answers_its_open_requests() {
        let t = Instant::now();
        let core = Core::default();
        let Incoming::Ask { rx, .. } = core.receive(permission(), Lang::En, t) else { panic!() };
        core.receive(request("SessionEnd", json!({"session_id":"s","cwd":"/p"})), Lang::En, t);
        assert_eq!(rx.await.unwrap(), Reply::NoDecision);
        assert!(core.broker.pending().is_empty());
        assert_eq!(core.ancestors(&SessionKey { agent: crate::agents::event::Agent::ClaudeCode, id: "s".into() }), None);
    }

    #[test]
    fn period_is_fast_only_when_needed() {
        use crate::agents::registry::{AgentRow, SessionState};
        let key = SessionKey { agent: crate::agents::event::Agent::Codex, id: "t".into() };
        let row = AgentRow { key: key.clone(), agent: key.agent, project: "p".into(), state: SessionState::Done, plan: vec![], actions: vec![], seen: false };
        let none = AgentView { rows: vec![], card: None, paused: false, connected: false };
        let dots = AgentView { rows: vec![row.clone()], card: None, paused: false, connected: false };
        let card = AgentView { rows: vec![row], card: Some(Card::Done { key }), paused: false, connected: false };
        // An unseen green dot may stay for hours: no 10 Hz polling for it.
        assert_eq!(watch_period(&dots, false, true, &MAC_POINTER), Duration::from_millis(300));
        assert_eq!(watch_period(&dots, true, true, &MAC_POINTER), Duration::from_millis(100));
        assert_eq!(watch_period(&card, false, true, &MAC_POINTER), Duration::from_millis(100));
        assert_eq!(watch_period(&none, false, true, &MAC_POINTER), Duration::from_millis(500));
        assert_eq!(watch_period(&none, false, false, &MAC_POINTER), Duration::from_millis(1000));
        // Windows has no pointer events to wake by: 10 Hz while the island is on screen.
        assert_eq!(watch_period(&none, false, true, &FLOATING_POINTER), Duration::from_millis(50));
        assert_eq!(watch_period(&dots, false, true, &FLOATING_POINTER), Duration::from_millis(50));
        assert_eq!(watch_period(&dots, false, false, &FLOATING_POINTER), Duration::from_millis(300));
        assert_eq!(watch_period(&none, false, false, &FLOATING_POINTER), Duration::from_millis(1000));
        assert_eq!(watch_period(&card, false, false, &FLOATING_POINTER), Duration::from_millis(100));
        // A hidden floating island (a game on the whole display) is not hovered; the Mac as before.
        assert!(!pointer_matters(&dots, false, &FLOATING_POINTER));
        assert!(pointer_matters(&dots, true, &FLOATING_POINTER));
        assert!(pointer_matters(&card, false, &FLOATING_POINTER));
        assert!(pointer_matters(&dots, false, &MAC_POINTER));
        assert!(!pointer_matters(&none, false, &MAC_POINTER));
        // Nothing to hover: the pointer is not even read.
        assert!(!needs_pointer(&none, false));
        assert!(needs_pointer(&none, true));
        assert!(needs_pointer(&dots, false));
    }

    #[test]
    fn unstable_helper_paths_are_refused() {
        // Run from the disk image or a translocated copy, the hooks would point at a path that
        // vanishes: every Claude Code event would fail and Codex would lose its own notify.
        assert!(!stable_helper("/Volumes/Utter/Utter.app/Contents/MacOS/utter-agent"));
        assert!(!stable_helper("/private/var/folders/x/T/AppTranslocation/ABC/d/Utter.app/Contents/MacOS/utter-agent"));
        assert!(stable_helper("/Applications/Utter.app/Contents/MacOS/utter-agent"));
        assert!(stable_helper("/Users/me/Desktop/Translate/src-tauri/target/release/bundle/macos/Utter.app/Contents/MacOS/utter-agent"));
    }

    #[cfg(unix)]
    #[test]
    fn write_keeps_file_mode() {
        // ~/.claude/settings.json may hold tokens (env, MCP): a 0600 file stays 0600.
        use std::os::unix::fs::PermissionsExt;
        let home = home();
        let claude = home.path().join(".claude/settings.json");
        std::fs::write(&claude, "{}").unwrap();
        std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o600)).unwrap();
        apply_in(home.path(), HELPER, &on(true, false), None, BOTH);
        assert!(install::claude_installed(&std::fs::read_to_string(&claude).unwrap(), HELPER, HookStyle::current()));
        assert_eq!(std::fs::metadata(&claude).unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn view_says_whether_an_agent_is_connected() {
        let core = Core::default();
        assert!(!with_connection(core.view(), &on(false, false)).connected);
        assert!(with_connection(core.view(), &on(true, false)).connected);
        assert!(with_connection(core.view(), &on(false, true)).connected);
    }

    #[test]
    fn question_tools_are_answered_at_once() {
        // AskUserQuestion comes as a permission request, but Utter shows it as «ждёт тебя».
        let t = Instant::now();
        let core = Core::default();
        let req = request("PermissionRequest", json!({"session_id":"s","cwd":"/p","tool_name":"AskUserQuestion"}));
        assert!(matches!(core.receive(req, Lang::En, t), Incoming::Reply(Reply::NoDecision)));
    }

    fn codex_request(event: &str, payload: serde_json::Value) -> Request {
        Request { v: 1, source: Source::Codex, event: event.into(), payload, ancestors: vec![10, 1], wants_reply: event == "PermissionRequest" }
    }

    #[test]
    fn codex_hook_request_is_parsed_as_hook() {
        let t = Instant::now();
        let core = Core::default();
        let req = codex_request("Stop", json!({"session_id":"cx","cwd":"/p","last_assistant_message":"Done."}));
        assert!(matches!(core.receive(req, Lang::En, t), Incoming::Updated));
        let v = core.view();
        assert_eq!(v.rows[0].key, SessionKey { agent: crate::agents::event::Agent::Codex, id: "cx".into() });
        assert_eq!(v.rows[0].state, crate::agents::registry::SessionState::Done);
    }

    #[test]
    fn codex_notify_still_parsed() {
        let t = Instant::now();
        let core = Core::default();
        let req = codex_request("notify", json!({"type":"agent-turn-complete","thread-id":"th","cwd":"/p"}));
        assert!(matches!(core.receive(req, Lang::En, t), Incoming::Updated));
    }

    #[test]
    fn first_codex_hook_event_marks_heard() {
        // Until Codex has run a hook, the user has likely not trusted Utter's hooks yet (spec
        // 2026-11-13 agents-look-and-codex-hooks §3.1): the page shows where to do it.
        let home = home();
        assert!(!status_in(home.path(), HELPER, &on(false, true), BOTH).codex_heard);
        mark_heard(home.path(), &request("Stop", json!({"session_id":"s"})));
        mark_heard(home.path(), &codex_request("notify", json!({})));
        assert!(!status_in(home.path(), HELPER, &on(false, true), BOTH).codex_heard, "Claude and notify do not count");
        mark_heard(home.path(), &codex_request("PreToolUse", json!({"session_id":"cx"})));
        assert!(status_in(home.path(), HELPER, &on(false, true), BOTH).codex_heard);
        // Turning Codex off keeps it: the hooks' text, and so the trust, stays the same.
        apply_in(home.path(), HELPER, &on(false, false), None, BOTH);
        assert!(status_in(home.path(), HELPER, &on(false, true), BOTH).codex_heard);
    }

    #[test]
    fn finished_keeps_ancestors() {
        let t = Instant::now();
        let core = Core::default();
        let req = request("Stop", json!({"session_id":"s","cwd":"/p","last_assistant_message":"All done."}));
        assert!(matches!(core.receive(req, Lang::En, t), Incoming::Updated));
        let key = SessionKey { agent: crate::agents::event::Agent::ClaudeCode, id: "s".into() };
        assert_eq!(core.ancestors(&key), Some(vec![10, 1]));
        assert!(matches!(core.receive(request("Nope", json!({"session_id":"s"})), Lang::En, t), Incoming::Ignored));
    }

    #[test]
    fn moves_near_the_top_wake_the_watcher() {
        // The user 2026-11-10: the island must open the moment the pointer reaches the notch,
        // not on the next poll. Moves in the band wake the watcher, and so does leaving it.
        assert_eq!(pointer_band(10.0, false), (true, true));
        assert_eq!(pointer_band(BAND - 1.0, true), (true, true));
        assert_eq!(pointer_band(BAND + 50.0, true), (false, true));
        assert_eq!(pointer_band(BAND + 50.0, false), (false, false));
    }

    #[test]
    fn only_the_buttons_take_clicks_never_the_top_strip() {
        // The user 2026-11-10: a window taking clicks where a full-screen app shows its menu and
        // title bar kept them from hiding — first at the very top, then over the open island.
        // Clicks only right over a button, a list row or the Drop, and never in the top strip.
        let win = Rect { x: 100.0, y: 0.0, w: 420.0, h: 206.0 };
        let button = Zone { x: 84.0, y: 120.0, w: 80.0, h: 28.0 };
        let high = Zone { x: 84.0, y: 10.0, w: 80.0, h: 40.0 };
        assert!(takes_clicks(win, (200.0, 130.0), &[button], &MAC_POINTER));
        assert!(!takes_clicks(win, (200.0, 100.0), &[button], &MAC_POINTER));
        assert!(!takes_clicks(win, (300.0, 130.0), &[button], &MAC_POINTER));
        assert!(!takes_clicks(win, (200.0, TOP_STRIP - 1.0), &[high], &MAC_POINTER));
        assert!(takes_clicks(win, (200.0, TOP_STRIP), &[high], &MAC_POINTER));
        assert!(!takes_clicks(win, (200.0, 130.0), &[], &MAC_POINTER));
    }

    #[test]
    fn hovering_bare_ears_opens_the_island_when_an_agent_is_connected() {
        assert!(opens(true, false, false, true));
        assert!(!opens(false, false, false, true));
        assert!(opens(false, true, false, true));
        assert!(opens(false, false, true, false));
        assert!(!opens(true, true, false, false));
    }

    #[test]
    fn hover_zone_is_the_ears_or_the_open_island() {
        let win = Rect { x: 100.0, y: 0.0, w: 420.0, h: 206.0 };
        let ears = hover_zone(win, false, None, &MAC_POINTER);
        assert!(ears.contains(310.0, 10.0));
        assert!(!ears.contains(310.0, 60.0));
        assert!(!ears.contains(110.0, 10.0));
        let open = hover_zone(win, true, None, &MAC_POINTER);
        assert!(open.contains(110.0, 150.0));
        assert!(!open.contains(90.0, 10.0));
    }

    const FLOATING: Rect = Rect { x: 0.0, y: 0.0, w: 440.0, h: 230.0 };

    #[test]
    fn floating_island_is_hovered_over_its_capsule() {
        let closed = hover_zone(FLOATING, false, None, &FLOATING_POINTER);
        assert_eq!(closed, Zone { x: 130.0, y: 0.0, w: 180.0, h: 36.0 });
        assert!(closed.contains(130.0, 0.0) && closed.contains(309.9, 35.9));
        assert!(!closed.contains(129.9, 10.0) && !closed.contains(310.0, 10.0) && !closed.contains(200.0, 36.0));
        // An old island rectangle does not matter while it is closed.
        let island = Zone { x: 10.0, y: 0.0, w: 420.0, h: 112.0 };
        assert_eq!(hover_zone(FLOATING, false, Some(island), &FLOATING_POINTER), closed);
    }

    #[test]
    fn floating_island_stays_open_8_points_around_it() {
        let island = Zone { x: 10.0, y: 0.0, w: 420.0, h: 112.0 };
        let open = hover_zone(FLOATING, true, Some(island), &FLOATING_POINTER);
        assert_eq!(open, Zone { x: 2.0, y: -8.0, w: 436.0, h: 128.0 });
        // The page has not told its size yet: the capsule, so it does not close at once.
        let early = hover_zone(FLOATING, true, None, &FLOATING_POINTER);
        assert_eq!(early, Zone { x: 122.0, y: -8.0, w: 196.0, h: 52.0 });
    }

    #[test]
    fn floating_island_takes_clicks_up_to_its_top() {
        let button = Zone { x: 84.0, y: 10.0, w: 80.0, h: 28.0 };
        assert!(takes_clicks(FLOATING, (100.0, 20.0), &[button], &FLOATING_POINTER));
        assert!(!takes_clicks(FLOATING, (100.0, 20.0), &[button], &MAC_POINTER));
        assert!(!takes_clicks(FLOATING, (200.0, 20.0), &[button], &FLOATING_POINTER));
        assert!(!takes_clicks(FLOATING, (220.0, 18.0), &[], &FLOATING_POINTER), "at rest they go through");
    }
}
