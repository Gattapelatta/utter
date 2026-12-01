//! The `utter-agent` helper on Windows, as agents run it: a separate process and a named pipe.
#![cfg(windows)]

use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use utter_lib::agents::event::Agent;
use utter_lib::agents::helper_copy::{self, CopyOutcome};
use utter_lib::agents::host::pick_window;
use utter_lib::agents::install::{claude_install, codex_exec_base, codex_hooks_install, HookStyle};
use utter_lib::agents::transport::{wait_closed, Listener};
use utter_lib::agents::{win_host, win_user, wire};

const HELPER: &str = env!("CARGO_BIN_EXE_utter-agent");
const PERMISSION: &str = r#"{"session_id":"abc","cwd":"C:\\p","tool_name":"Bash","tool_input":{"command":"echo secret-payload Привет"}}"#;

fn pipe(test: &str) -> PathBuf {
    PathBuf::from(format!(r"\\.\pipe\utter-helper-test-{}-{test}", std::process::id()))
}

fn run(pipe: &Path, local: &Path, args: &[&str], stdin: &str) -> (Output, Duration) {
    let start = Instant::now();
    let mut child = Command::new(HELPER)
        .args(args)
        .env("UTTER_AGENT_SOCKET", pipe)
        .env("LOCALAPPDATA", local)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    (out, start.elapsed())
}

/// Takes one event, answers it after `wait` if there is an answer, and returns the event.
async fn serve(mut listener: Listener, wait: Duration, answer: Option<&str>) -> serde_json::Value {
    let mut stream = BufReader::new(listener.accept().await.unwrap());
    let mut line = String::new();
    stream.read_line(&mut line).await.unwrap();
    if let Some(answer) = answer {
        tokio::time::sleep(wait).await;
        stream.write_all(answer.as_bytes()).await.unwrap();
        wait_closed(&mut stream).await;
    }
    serde_json::from_str(&line).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_event_reaches_utter() {
    let (path, local) = (pipe("event"), tempfile::tempdir().unwrap());
    let server = tokio::spawn(serve(Listener::bind(&path).unwrap(), Duration::ZERO, None));
    let (out, _) = run(&path, local.path(), &["claude", "Stop"], r#"{"session_id":"a","last_assistant_message":"Готово"}"#);
    assert!(out.status.success());
    assert!(out.stdout.is_empty() && out.stderr.is_empty());
    let req = server.await.unwrap();
    assert_eq!(req["event"], "Stop");
    assert_eq!(req["payload"]["last_assistant_message"], "Готово");
    assert!(!local.path().join("app.utter.desktop").exists(), "nothing failed, nothing logged");
}

#[test]
fn input_that_cannot_be_read_leaves_one_line() {
    for (input, stage) in [(&b"\xFFsecret-payload"[..], "input"), (&b"{oops secret-payload"[..], "json")] {
        let local = tempfile::tempdir().unwrap();
        let mut child = Command::new(HELPER)
            .args(["claude", "Stop"])
            .env("UTTER_AGENT_SOCKET", pipe("unread"))
            .env("LOCALAPPDATA", local.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(input).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success() && out.stdout.is_empty() && out.stderr.is_empty(), "{out:?}");
        let log = std::fs::read_to_string(local.path().join("app.utter.desktop/logs/utter-agent.log")).unwrap();
        assert_eq!(log.lines().count(), 1, "{log}");
        assert!(log.ends_with(&format!(" claude Stop {stage} 0\n")), "{log}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_permission_waits_for_the_answer() {
    let (path, local) = (pipe("permission"), tempfile::tempdir().unwrap());
    let answer = "{\"reply\":\"allow\",\"always\":false}\n";
    let server = tokio::spawn(serve(Listener::bind(&path).unwrap(), Duration::from_millis(500), Some(answer)));
    let (out, took) = run(&path, local.path(), &["claude", "PermissionRequest"], PERMISSION);
    assert!(out.status.success());
    assert!(took >= Duration::from_millis(500), "{took:?}");
    let req = server.await.unwrap();
    assert_eq!(req["wants_reply"], true);
    assert_eq!(req["payload"]["tool_input"]["command"], "echo secret-payload Привет");
    let printed: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(printed["hookSpecificOutput"]["decision"]["behavior"], "allow");
}

#[test]
fn without_utter_it_is_silent_and_logs_why() {
    let (path, local) = (pipe("nobody"), tempfile::tempdir().unwrap());
    let (out, took) = run(&path, local.path(), &["claude", "PermissionRequest"], PERMISSION);
    assert!(out.status.success());
    assert!(out.stdout.is_empty() && out.stderr.is_empty());
    assert!(took < Duration::from_secs(1), "{took:?}");
    let log = std::fs::read_to_string(local.path().join(r"app.utter.desktop\logs\utter-agent.log")).unwrap();
    assert_eq!(log.lines().count(), 1, "{log}");
    assert!(log.ends_with(" claude PermissionRequest connect 2\n"), "{log}");
    assert!(!log.contains("secret-payload"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_claude_hook_runs_from_any_home() {
    // As Claude Code does it: the hook's `command` with its `args`, no shell between them.
    let (path, root) = (pipe("hook"), tempfile::tempdir().unwrap());
    let home = root.path().join("Иван Петров");
    let copy = helper_copy::path(&home);
    assert_eq!(helper_copy::refresh(Path::new(HELPER), &copy), Ok(CopyOutcome::Updated));
    let settings = claude_install(None, &copy.to_string_lossy(), HookStyle::current()).unwrap();
    let settings: serde_json::Value = serde_json::from_str(&settings).unwrap();
    let hook = &settings["hooks"]["Stop"][0]["hooks"][0];
    let args: Vec<&str> = hook["args"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect();

    let server = tokio::spawn(serve(Listener::bind(&path).unwrap(), Duration::ZERO, None));
    let mut child = Command::new(hook["command"].as_str().unwrap())
        .args(args)
        .env("UTTER_AGENT_SOCKET", &path)
        .env("LOCALAPPDATA", root.path())
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(r#"{"session_id":"a"}"#.as_bytes()).unwrap();
    assert!(child.wait().unwrap().success());
    let req = server.await.unwrap();
    assert_eq!((req["source"].as_str(), req["event"].as_str()), (Some("claude"), Some("Stop")));
}

#[test]
fn refresh_replaces_a_running_helper() {
    let home = tempfile::tempdir().unwrap();
    let copy = helper_copy::path(home.path());
    helper_copy::refresh(Path::new(HELPER), &copy).unwrap();
    let start = || {
        Command::new(&copy)
            .args(["claude", "Stop"])
            .env("UTTER_AGENT_SOCKET", pipe("running"))
            .env("LOCALAPPDATA", home.path())
            .stdin(Stdio::piped())
            .spawn()
            .unwrap()
    };
    // At work: it waits for its input.
    let mut old = start();
    // A newer helper: bytes after the end of a program change nothing in how it runs.
    let newer = home.path().join("newer.exe");
    let mut bytes = std::fs::read(HELPER).unwrap();
    bytes.push(0);
    std::fs::write(&newer, &bytes).unwrap();
    assert_eq!(helper_copy::refresh(&newer, &copy), Ok(CopyOutcome::Updated));
    assert!(old.try_wait().unwrap().is_none(), "the helper at work goes on");
    assert!(std::fs::read(&copy).unwrap() == bytes);
    let mut new = start();
    drop(new.stdin.take());
    assert!(new.wait().unwrap().success());
    drop(old.stdin.take());
    assert!(old.wait().unwrap().success());
    // The old file could not go while it ran; the next start takes it away.
    assert_eq!(helper_copy::refresh(&newer, &copy), Ok(CopyOutcome::Unchanged));
    assert_eq!(std::fs::read_dir(copy.parent().unwrap()).unwrap().count(), 1);
}

#[test]
fn codex_stop_prints_json_without_utter() {
    let local = tempfile::tempdir().unwrap();
    let (out, _) = run(&pipe("codex-stop"), local.path(), &["codex-hook", "Stop"], r#"{"session_id":"a"}"#);
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "{}");
}

/// Codex's own way to run `line` in each shell it may use (openai/codex 8fe26467, command_runner.rs).
fn shell(name: &str, line: &str) -> Command {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut command = match name {
        "cmd /C" | "cmd /c" => {
            let mut c = Command::new("cmd.exe");
            c.arg(&name[4..]).raw_arg(format!("\"{line}\""));
            c
        }
        "git bash" => {
            let mut c = Command::new(r"C:\Program Files\Git\bin\bash.exe");
            c.args(["-c", line]);
            c
        }
        powershell => {
            let mut c = Command::new(powershell);
            let tail = "\nif ($?) { exit 0 }\nif ($LASTEXITCODE) { exit $LASTEXITCODE }\nexit 1";
            c.args(["-NoProfile", "-Command", &format!("{line}{tail}")]);
            c
        }
    };
    command.creation_flags(CREATE_NO_WINDOW);
    command
}

#[tokio::test(flavor = "multi_thread")]
async fn codex_command_in_every_shell() {
    let root = tempfile::tempdir().unwrap();
    let answer = "{\"reply\":\"allow\",\"always\":true}\n";
    for (h, name) in ["me", "Ivan Petrov", "Иван", "Иван Петров"].into_iter().enumerate() {
        let home = root.path().join(name);
        let copy = helper_copy::path(&home);
        helper_copy::refresh(Path::new(HELPER), &copy).unwrap();
        let base = codex_exec_base(&home.to_string_lossy(), win_user::short_path(&home).as_deref())
            .unwrap_or_else(|| panic!("no command for {}", home.display()));
        let hooks: serde_json::Value = serde_json::from_str(&codex_hooks_install(None, &base).unwrap()).unwrap();
        let line = hooks["hooks"]["PermissionRequest"][0]["hooks"][0]["command"].as_str().unwrap();
        // A shell that is not there fails the test: it must be tried, not skipped.
        for (i, sh) in ["cmd /C", "cmd /c", "powershell.exe", "pwsh.exe", "git bash"].into_iter().enumerate() {
            let at = format!("{name} | {sh} | {line}");
            let path = pipe(&format!("codex-{h}-{i}"));
            let server = tokio::spawn(serve(Listener::bind(&path).unwrap(), Duration::from_millis(500), Some(answer)));
            let mut child = shell(sh, line)
                .env("UTTER_AGENT_SOCKET", &path)
                .env("LOCALAPPDATA", root.path())
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap_or_else(|e| panic!("{at}: {e}"));
            child.stdin.take().unwrap().write_all(PERMISSION.as_bytes()).unwrap();
            let out = child.wait_with_output().unwrap();
            let said = || format!("{at}\nout: {}\nerr: {}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            assert!(out.status.success() && out.stderr.is_empty(), "{}", said());
            let printed: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{e}: {}", said()));
            // Codex gets no «Always».
            assert_eq!(printed["hookSpecificOutput"]["decision"], serde_json::json!({"behavior": "allow"}), "{}", said());
            let req = tokio::time::timeout(Duration::from_secs(5), server).await.expect("the event came").unwrap();
            assert_eq!((req["source"].as_str(), req["event"].as_str()), (Some("codex"), Some("PermissionRequest")), "{at}");
            assert_eq!(req["payload"], serde_json::from_str::<serde_json::Value>(PERMISSION).unwrap(), "{at}");
        }
    }
}

#[test]
fn own_parent_is_first() {
    let mut child = Command::new(HELPER)
        .args(["claude", "Stop"])
        .env("UTTER_AGENT_SOCKET", pipe("parent"))
        .env("LOCALAPPDATA", tempfile::tempdir().unwrap().path())
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let chain = wire::ancestors(child.id() as i32);
    drop(child.stdin.take());
    assert!(child.wait().unwrap().success());
    assert_eq!(chain.first(), Some(&(std::process::id() as i32)), "{chain:?}");
    assert!(chain.len() > 1, "cargo at least: {chain:?}");
}

#[test]
fn a_programs_window_is_found_and_asked_forward() {
    let script = "Add-Type -AssemblyName System.Windows.Forms; $f = New-Object Windows.Forms.Form; \
                  $f.Text = 'utter-open-test'; [Windows.Forms.Application]::Run($f)";
    let mut child = Command::new("powershell.exe")
        .args(["-NoProfile", "-STA", "-Command", script])
        .creation_flags(0x0800_0000) // no console window
        .spawn()
        .unwrap();
    let pid = child.id() as i32;
    let start = Instant::now();
    let found = loop {
        let windows = win_host::windows();
        assert!(windows.iter().all(|w| w.pid != std::process::id() as i32 && !w.exe.is_empty() && !w.exe.contains('\\')));
        match pick_window(Agent::ClaudeCode, &[pid], &windows) {
            None if start.elapsed() < Duration::from_secs(20) => std::thread::sleep(Duration::from_millis(100)),
            found => break found.map(|hwnd| (hwnd, windows.into_iter().find(|w| w.hwnd == hwnd).unwrap())),
        }
    };
    let brought = found.as_ref().map(|(hwnd, _)| win_host::bring_forward(*hwnd));
    let _ = child.kill();
    let _ = child.wait();
    let (_, window) = found.expect("the window is listed");
    assert_eq!((window.pid, window.exe.to_lowercase().as_str()), (pid, "powershell.exe"));
    // Windows may refuse a program the user did not just use; then the window flashes instead.
    println!("brought: {:?}", brought.unwrap());
}
