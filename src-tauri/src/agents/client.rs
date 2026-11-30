//! The helper's side: hands one event to Utter and, if asked, waits for the answer.
//!
//! Like `wire.rs`, this file is also compiled into the `utter-agent` binary (`#[path]`).

use super::wire::Reply;
use std::path::Path;
#[cfg(unix)]
use std::time::Duration;

/// Connecting and handing over an event.
#[cfg(unix)]
const SEND_TIMEOUT: Duration = Duration::from_millis(300);
/// Waiting for the user's answer; Claude Code's own limit for this hook is 120 s.
#[cfg(unix)]
const REPLY_TIMEOUT: Duration = Duration::from_secs(110);

/// What went wrong while handing an event over: which stage, and the system's error code.
#[derive(Debug, PartialEq, Eq)]
pub struct SendError {
    pub stage: &'static str,
    pub code: i32,
}

impl SendError {
    fn new(stage: &'static str, e: &std::io::Error) -> Self {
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

#[cfg(windows)]
pub fn exchange(_endpoint: &Path, _line: &str, _wants_reply: bool) -> Result<Option<Reply>, SendError> {
    Err(SendError::new("connect", &std::io::ErrorKind::Unsupported.into()))
}
