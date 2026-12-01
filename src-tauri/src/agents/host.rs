//! Which app a session runs in (Claude, Terminal, iTerm, VS Code, ChatGPT…): the first ancestor
//! of `utter-agent` that is a regular app. «Открыть» brings that app forward.

use crate::agents::event::Agent;
use serde::{Deserialize, Serialize};

/// The app Codex lives in (ChatGPT; the standalone Codex app has the same id).
pub const CODEX_APP: &str = "com.openai.codex";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Host {
    pub pid: i32,
    pub bundle_id: Option<String>,
    pub name: Option<String>,
}

/// One ancestor: pid, bundle id (only for regular apps), name.
pub type Ancestor = (i32, Option<String>, Option<String>);

/// The first ancestor that is a regular app (shells, node and helpers have no bundle id here).
pub fn pick_host(chain: &[Ancestor]) -> Option<Host> {
    chain
        .iter()
        .find(|(_, bundle, _)| bundle.is_some())
        .map(|(pid, bundle_id, name)| Host { pid: *pid, bundle_id: bundle_id.clone(), name: name.clone() })
}

/// The app «Открыть» brings forward: the one found among the helper's parents, else (Codex runs
/// hooks where the helper cannot see its parents — live 2026-11-14) the agent's own app.
pub fn host_to_open(agent: Agent, chain: &[Ancestor]) -> Option<Host> {
    pick_host(chain).or_else(|| match agent {
        Agent::Codex => Some(Host { pid: 0, bundle_id: Some(CODEX_APP.to_string()), name: Some("ChatGPT".to_string()) }),
        Agent::ClaudeCode => None,
    })
}

// ---------- Windows: there are windows, not apps ----------

/// A window «Открыть» may bring forward. `exe`: the program's file name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowInfo {
    pub hwnd: isize,
    pub pid: i32,
    pub exe: String,
}

/// The window to bring forward: the top one of the nearest parent that has any. File Explorer
/// started nearly every program, so it is never the one. Without such a parent (Windows Terminal
/// is not always among them) — the agent's own app, if it has exactly one window: a guess would
/// open somebody else's. `windows` go from top to bottom.
pub fn pick_window(agent: Agent, ancestors: &[i32], windows: &[WindowInfo]) -> Option<isize> {
    let is = |w: &WindowInfo, names: &[&str]| names.iter().any(|n| w.exe.eq_ignore_ascii_case(n));
    let of_parent = ancestors
        .iter()
        .find_map(|pid| windows.iter().find(|w| w.pid == *pid && !is(w, &["explorer.exe"])));
    if let Some(w) = of_parent {
        return Some(w.hwnd);
    }
    let own: &[&str] = match agent {
        Agent::Codex => &["ChatGPT.exe", "Codex.exe"],
        Agent::ClaudeCode => &["Claude.exe"],
    };
    let mut candidates = windows.iter().filter(|w| is(w, own));
    match (candidates.next(), candidates.next()) {
        (Some(only), None) => Some(only.hwnd),
        _ => None,
    }
}

// ---------- The Mac: apps ----------

/// Looks the pids up among running apps; only regular (Dock) apps get a bundle id.
#[cfg(target_os = "macos")]
pub fn parent_chain(ancestors: &[i32]) -> Vec<Ancestor> {
    use objc2_app_kit::{NSApplicationActivationPolicy, NSRunningApplication};
    ancestors
        .iter()
        .map(|&pid| {
            let app = NSRunningApplication::runningApplicationWithProcessIdentifier(pid);
            match app {
                Some(app) if app.activationPolicy() == NSApplicationActivationPolicy::Regular => {
                    let bundle = app.bundleIdentifier().map(|b| b.to_string());
                    let name = app.localizedName().map(|n| n.to_string());
                    (pid, bundle, name)
                }
                _ => (pid, None, None),
            }
        })
        .collect()
}

/// Brings the app forward with its desktop (Space). `open -b` goes through LaunchServices, which
/// switches to the app's full-screen Space; a background app's own `activate` may be refused
/// on macOS 14+ (cooperative activation).
#[cfg(target_os = "macos")]
pub fn activate(host: &Host) {
    let Some(bundle) = host.bundle_id.as_deref() else { return };
    if let Err(e) = std::process::Command::new("/usr/bin/open").args(["-b", bundle]).spawn() {
        tracing::warn!("could not open {bundle}: {e}");
    }
}

#[cfg(not(target_os = "macos"))]
pub fn activate(host: &Host) {
    tracing::info!(?host, "opening an app this way is the Mac's");
}

#[cfg(not(target_os = "macos"))]
pub fn parent_chain(ancestors: &[i32]) -> Vec<Ancestor> {
    ancestors.iter().map(|&pid| (pid, None, None)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_host_skips_shells() {
        let chain = vec![
            (30, None, Some("zsh".to_string())),
            (20, None, Some("node".to_string())),
            (10, Some("com.anthropic.claudefordesktop".to_string()), Some("Claude".to_string())),
            (1, Some("com.apple.launchd".to_string()), None),
        ];
        assert_eq!(
            pick_host(&chain),
            Some(Host { pid: 10, bundle_id: Some("com.anthropic.claudefordesktop".into()), name: Some("Claude".into()) })
        );
        assert_eq!(pick_host(&chain[..2]), None);
    }

    /// Windows, top to bottom: (hwnd, pid, program).
    fn windows(list: &[(isize, i32, &str)]) -> Vec<WindowInfo> {
        list.iter().map(|&(hwnd, pid, exe)| WindowInfo { hwnd, pid, exe: exe.to_string() }).collect()
    }

    #[test]
    fn the_nearest_parents_top_window_is_opened() {
        let open = windows(&[(1, 10, "Code.exe"), (2, 20, "WindowsTerminal.exe"), (3, 20, "WindowsTerminal.exe")]);
        assert_eq!(pick_window(Agent::ClaudeCode, &[30, 20, 10], &open), Some(2));
        assert_eq!(pick_window(Agent::Codex, &[10, 20], &open), Some(1));
    }

    #[test]
    fn explorer_started_everything_and_is_never_opened() {
        for name in ["explorer.exe", "Explorer.EXE"] {
            let open = windows(&[(1, 10, name), (2, 5, "Code.exe")]);
            assert_eq!(pick_window(Agent::ClaudeCode, &[20, 10], &open), None);
            assert_eq!(pick_window(Agent::ClaudeCode, &[20, 10, 5], &open), Some(2));
        }
    }

    #[test]
    fn without_a_parent_the_agents_only_window_is_opened() {
        for exe in ["ChatGPT.exe", "Codex.exe", "codex.exe"] {
            let open = windows(&[(1, 10, "chrome.exe"), (2, 20, exe)]);
            assert_eq!(pick_window(Agent::Codex, &[99], &open), Some(2), "{exe}");
            assert_eq!(pick_window(Agent::ClaudeCode, &[99], &open), None, "{exe}");
        }
        let open = windows(&[(1, 10, "Claude.exe")]);
        assert_eq!(pick_window(Agent::ClaudeCode, &[], &open), Some(1));
        assert_eq!(pick_window(Agent::Codex, &[], &open), None);
    }

    #[test]
    fn no_window_is_guessed() {
        // Which of two is the right one is unknown, and so is whose a terminal is.
        let open = windows(&[(1, 10, "ChatGPT.exe"), (2, 20, "Codex.exe")]);
        assert_eq!(pick_window(Agent::Codex, &[99], &open), None);
        let open = windows(&[(1, 10, "Claude.exe"), (2, 10, "Claude.exe")]);
        assert_eq!(pick_window(Agent::ClaudeCode, &[99], &open), None);
        let open = windows(&[(1, 10, "WindowsTerminal.exe")]);
        assert_eq!(pick_window(Agent::ClaudeCode, &[99], &open), None);
        assert_eq!(pick_window(Agent::Codex, &[99], &open), None);
    }

    #[test]
    fn codex_falls_back_to_its_app() {
        // Live 2026-11-14: Codex runs hooks where the helper cannot see its parents, so «Открыть»
        // found nothing. Codex lives in the ChatGPT app (bundle id com.openai.codex).
        let codex = host_to_open(Agent::Codex, &[]).unwrap();
        assert_eq!(codex.bundle_id.as_deref(), Some(CODEX_APP));
        assert_eq!(host_to_open(Agent::ClaudeCode, &[]), None);
        // A found app still wins.
        let chain = vec![(10, Some("com.googlecode.iterm2".to_string()), Some("iTerm2".to_string()))];
        assert_eq!(host_to_open(Agent::Codex, &chain).unwrap().bundle_id.as_deref(), Some("com.googlecode.iterm2"));
    }
}
