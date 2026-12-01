//! `utter-agent` — run by AI agents, tells Utter what they do.
//!
//!   utter-agent claude <HookEvent>          Claude Code hook: the event's JSON on stdin
//!   utter-agent codex-hook <HookEvent>      Codex hook: the same, Codex's fields
//!   utter-agent codex <prev…> <json>        Codex `notify` (Utter before 2026-11-13): then runs the previous command
//!
//! Never slows the agent down: no Utter, or a socket that does not take the event within
//! 300 ms → exit 0 silently. Only `PermissionRequest` waits for an answer, and prints nothing
//! unless the user decided in Utter.

#[path = "../agents/wire.rs"]
#[allow(dead_code)]
mod wire;

#[path = "../agents/client.rs"]
#[allow(dead_code)]
mod client;

#[cfg(windows)]
#[path = "../agents/win_user.rs"]
#[allow(dead_code)]
mod win_user;

#[cfg(windows)]
#[path = "../agents/win_proc.rs"]
#[allow(dead_code)]
mod win_proc;

use std::io::Read;
use wire::{Reply, Request, Source};

/// One line in the helper's log (only Windows has one), never what the event carries.
fn failed(source: Source, event: &str, stage: &str, code: i32) {
    if let Some(path) = wire::helper_log_path() {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        let at = now.map(|d| d.as_secs()).unwrap_or(0).to_string();
        client::log_failure(&path, &wire::log_line(&at, source, event, (stage, code)));
    }
}

fn send(req: &Request) -> Option<Reply> {
    let sent = wire::endpoint()
        .map_err(|e| client::SendError::new("endpoint", &e))
        .and_then(|endpoint| client::exchange(&endpoint, &req.to_line(), req.wants_reply));
    match sent {
        Ok(reply) => reply,
        Err(e) => {
            failed(req.source, &req.event, e.stage, e.code);
            None
        }
    }
}

fn request(source: Source, event: &str, payload: serde_json::Value, wants_reply: bool) -> Request {
    Request {
        v: 1,
        source,
        event: event.to_string(),
        payload,
        ancestors: wire::ancestors(std::process::id() as i32),
        wants_reply,
    }
}

/// A Claude Code or Codex hook. Codex gets no «Always» (it fails closed on
/// `updatedPermissions`) and JSON from `Stop`, which it requires.
fn hook(source: Source, event: &str) {
    let codex = source == Source::Codex;
    if codex && event == "Stop" {
        println!("{}", wire::stop_output());
    }
    let mut input = String::new();
    if let Err(e) = std::io::stdin().read_to_string(&mut input) {
        return failed(source, event, "input", e.raw_os_error().unwrap_or(0));
    }
    let Ok(payload) = serde_json::from_str::<serde_json::Value>(&input) else {
        return failed(source, event, "json", 0);
    };
    let wants_reply = event == "PermissionRequest";
    let suggestion = if codex { None } else { payload.get("permission_suggestions").and_then(|s| s.get(0)).cloned() };
    let Some(reply) = send(&request(source, event, payload, wants_reply)) else { return };
    if let Some(out) = wire::hook_output(&reply, suggestion.as_ref()) {
        println!("{out}");
    }
}

fn codex(args: &[String]) {
    let Some((json, prev)) = args.split_last() else { return };
    let payload = serde_json::from_str(json).unwrap_or_else(|_| serde_json::Value::String(json.clone()));
    let _ = send(&request(Source::Codex, "notify", payload, false));
    // Only the Mac's Utter ever put itself into `notify`.
    #[cfg(not(unix))]
    let _ = prev;
    #[cfg(unix)]
    if let Some((program, rest)) = prev.split_first() {
        use std::os::unix::process::CommandExt;
        // Replaces this process; returns only if the previous command cannot start.
        let _ = std::process::Command::new(program).args(rest).arg(json).exec();
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.split_first() {
        Some((mode, rest)) if mode == "claude" || mode == "codex-hook" => {
            let source = if mode == "claude" { Source::Claude } else { Source::Codex };
            if let Some(event) = rest.first() {
                hook(source, event);
            }
        }
        Some((mode, rest)) if mode == "codex" => codex(rest),
        _ => {}
    }
}
