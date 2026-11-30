//! The helper's side: hands one event to Utter and, if asked, waits for the answer.
//!
//! Like `wire.rs`, this file is also compiled into the `utter-agent` binary (`#[path]`).

use super::wire::Reply;
use std::path::Path;
use std::time::Duration;

/// Connecting and handing over an event. On Windows 20 ms of the 300 are left for the failure log.
const SEND_TIMEOUT: Duration = Duration::from_millis(if cfg!(windows) { 280 } else { 300 });
/// Waiting for the user's answer; Claude Code's own limit for this hook is 120 s.
const REPLY_TIMEOUT: Duration = Duration::from_secs(110);

/// What went wrong while handing an event over: which stage, and the system's error code.
#[derive(Debug, PartialEq, Eq)]
pub struct SendError {
    pub stage: &'static str,
    pub code: i32,
}

impl SendError {
    pub fn new(stage: &'static str, e: &std::io::Error) -> Self {
        SendError { stage, code: e.raw_os_error().unwrap_or(0) }
    }
}

/// Sends `line`. `Ok(None)`: handed over, nobody waits. `Ok(Some(_))`: Utter's answer, or
/// `NoDecision` when none came in time.
#[cfg(unix)]
pub fn exchange(endpoint: &Path, line: &str, wants_reply: bool) -> Result<Option<Reply>, SendError> {
    use std::io::Write;
    use std::os::unix::net::UnixStream;
    let mut stream = UnixStream::connect(endpoint).map_err(|e| SendError::new("connect", &e))?;
    stream.set_write_timeout(Some(SEND_TIMEOUT)).map_err(|e| SendError::new("send", &e))?;
    stream.write_all(line.as_bytes()).map_err(|e| SendError::new("send", &e))?;
    Ok(wants_reply.then(|| wait_reply(stream)))
}

#[cfg(unix)]
fn wait_reply(stream: std::os::unix::net::UnixStream) -> Reply {
    use std::io::{BufRead, BufReader};
    if stream.set_read_timeout(Some(REPLY_TIMEOUT)).is_err() {
        return Reply::NoDecision;
    }
    let mut line = String::new();
    match BufReader::new(stream).read_line(&mut line) {
        Ok(n) if n > 0 => serde_json::from_str(&line).unwrap_or(Reply::NoDecision),
        _ => Reply::NoDecision,
    }
}

/// The same on Windows. A pipe has no timeouts of its own, so the work is done on another thread
/// and this one waits no longer than it may; the helper then exits, which ends that thread too.
#[cfg(windows)]
pub fn exchange(endpoint: &Path, line: &str, wants_reply: bool) -> Result<Option<Reply>, SendError> {
    use std::sync::mpsc;
    use std::time::Instant;
    let (sent_tx, sent_rx) = mpsc::channel();
    let (reply_tx, reply_rx) = mpsc::channel();
    let (endpoint, line) = (endpoint.to_path_buf(), line.to_string());
    let deadline = Instant::now() + SEND_TIMEOUT;
    std::thread::spawn(move || match pipe::send(&endpoint, &line, deadline) {
        Ok(stream) => {
            let _ = sent_tx.send(Ok(()));
            if wants_reply {
                let _ = reply_tx.send(pipe::read_reply(stream));
            }
        }
        Err(e) => {
            let _ = sent_tx.send(Err(e));
        }
    });
    match sent_rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        Ok(sent) => sent?,
        Err(_) => return Err(SendError { stage: "timeout", code: 0 }),
    }
    Ok(wants_reply.then(|| reply_rx.recv_timeout(REPLY_TIMEOUT).unwrap_or(Reply::NoDecision)))
}

#[cfg(windows)]
mod pipe {
    use super::{server_trusted, Reply, SendError};
    // `win_user` sits beside this file both in Utter and in the helper.
    use super::super::win_user::{current_sid, process_sid, wide};
    use std::fs::File;
    use std::io::{self, BufRead, BufReader, Write};
    use std::os::windows::io::{AsRawHandle, FromRawHandle};
    use std::path::Path;
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::{ERROR_PIPE_BUSY, GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, OPEN_EXISTING, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
    };
    use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;

    const BUSY_PAUSE: Duration = Duration::from_millis(10);

    /// The server may learn who we are, never act as us.
    fn open(endpoint: &Path) -> io::Result<File> {
        let name = wide(&endpoint.to_string_lossy());
        // SAFETY: a NUL-terminated name; no security attributes and no template.
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                std::ptr::null(),
                OPEN_EXISTING,
                SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the call succeeded, so this is an open handle nobody else owns.
        Ok(unsafe { File::from_raw_handle(handle) })
    }

    /// Opens the pipe (all its instances may be busy for a moment).
    fn connect(endpoint: &Path, deadline: Instant) -> io::Result<File> {
        loop {
            match open(endpoint) {
                Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) && Instant::now() + BUSY_PAUSE < deadline => {
                    std::thread::sleep(BUSY_PAUSE);
                }
                done => return done,
            }
        }
    }

    fn server_sid(stream: &File) -> io::Result<String> {
        let mut pid = 0u32;
        // SAFETY: a live pipe handle and a number that can be written.
        if unsafe { GetNamedPipeServerProcessId(stream.as_raw_handle(), &mut pid) } == 0 {
            return Err(io::Error::last_os_error());
        }
        process_sid(pid)
    }

    /// Hands `line` over, but only to a server that runs as the same user: whoever holds the
    /// pipe's name sees what the agent does and could answer its permission requests.
    pub fn send(endpoint: &Path, line: &str, deadline: Instant) -> Result<File, SendError> {
        let mut stream = connect(endpoint, deadline).map_err(|e| SendError::new("connect", &e))?;
        let own = current_sid().map_err(|e| SendError::new("user", &e))?;
        let server = server_sid(&stream);
        let code = server.as_ref().err().and_then(io::Error::raw_os_error).unwrap_or(0);
        if !server_trusted(server, &own) {
            return Err(SendError { stage: "server", code });
        }
        stream.write_all(line.as_bytes()).map_err(|e| SendError::new("send", &e))?;
        Ok(stream)
    }

    pub fn read_reply(stream: File) -> Reply {
        let mut line = String::new();
        match BufReader::new(stream).read_line(&mut line) {
            Ok(n) if n > 0 => serde_json::from_str(&line).unwrap_or(Reply::NoDecision),
            _ => Reply::NoDecision,
        }
    }
}

/// Only a server that surely runs as the same user gets an event.
pub fn server_trusted(server: std::io::Result<String>, own: &str) -> bool {
    matches!(server, Ok(sid) if !sid.is_empty() && sid == own)
}

/// The log starts again once it is bigger than this.
const LOG_MAX: u64 = 64 * 1024;

/// Adds a line to the helper's failure log. A log that cannot be written changes nothing.
pub fn log_failure(path: &Path, line: &str) {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let big = std::fs::metadata(path).is_ok_and(|m| m.len() > LOG_MAX);
    let mut options = std::fs::OpenOptions::new();
    options.create(true);
    if big {
        options.write(true).truncate(true);
    } else {
        options.append(true);
    }
    if let Ok(mut file) = options.open(path) {
        let _ = file.write_all(line.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_same_user_is_trusted() {
        assert!(server_trusted(Ok("S-1-5-21-1".into()), "S-1-5-21-1"));
        assert!(!server_trusted(Ok("S-1-5-21-2".into()), "S-1-5-21-1"));
        assert!(!server_trusted(Ok(String::new()), ""), "nobody is not somebody");
        // Cannot tell who is there: nothing is sent.
        assert!(!server_trusted(Err(std::io::ErrorKind::PermissionDenied.into()), "S-1-5-21-1"));
    }

    #[test]
    fn failure_log_grows_and_starts_again_when_big() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("logs/utter-agent.log");
        log_failure(&path, "one\n");
        log_failure(&path, "two\n");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "one\ntwo\n");
        std::fs::write(&path, vec![b'x'; 64 * 1024 + 1]).unwrap();
        log_failure(&path, "three\n");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "three\n");
    }

    #[test]
    fn failure_log_that_cannot_be_written_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file");
        std::fs::write(&file, "x").unwrap();
        log_failure(&file.join("utter-agent.log"), "one\n"); // its folder is a file
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "x");
    }
}
