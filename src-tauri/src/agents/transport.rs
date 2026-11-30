//! Utter's side of the line to `utter-agent`: where it listens and takes connections.

use std::io;
use std::path::Path;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt};

pub use imp::{Listener, Stream};

#[cfg(unix)]
mod imp {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    pub type Stream = tokio::net::UnixStream;

    pub struct Listener(tokio::net::UnixListener);

    impl Listener {
        pub fn bind(path: &Path) -> io::Result<Listener> {
            // A socket file left by a crashed Utter would make bind fail.
            let _ = std::fs::remove_file(path);
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let listener = tokio::net::UnixListener::bind(path)?;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
            Ok(Listener(listener))
        }

        pub async fn accept(&mut self) -> io::Result<Stream> {
            self.0.accept().await.map(|(stream, _)| stream)
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use crate::agents::win_user;
    use std::path::PathBuf;
    use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
    use windows_sys::Win32::Foundation::ERROR_NO_DATA;

    pub type Stream = NamedPipeServer;

    /// A pipe has one instance per client: `next` waits for the next one.
    pub struct Listener {
        path: PathBuf,
        sid: String,
        next: NamedPipeServer,
    }

    /// Only this user on this computer may open it. `first`: fails if anyone already holds the name.
    fn create(path: &Path, sid: &str, first: bool) -> io::Result<NamedPipeServer> {
        win_user::with_only(sid, |attributes| {
            let mut options = ServerOptions::new();
            options.first_pipe_instance(first).reject_remote_clients(true);
            // SAFETY: `attributes` points at valid SECURITY_ATTRIBUTES for the whole call.
            unsafe { options.create_with_security_attributes_raw(path, attributes) }
        })
    }

    impl Listener {
        pub fn bind(path: &Path) -> io::Result<Listener> {
            let sid = win_user::current_sid()?;
            let next = create(path, &sid, true)?;
            Ok(Listener { path: path.to_path_buf(), sid, next })
        }

        pub async fn accept(&mut self) -> io::Result<Stream> {
            let connected = match self.next.connect().await {
                // The helper has handed its event over and gone: what it wrote is still there to read.
                Err(e) if e.raw_os_error() == Some(ERROR_NO_DATA as i32) => Ok(()),
                other => other,
            };
            // The next instance first: clients that come meanwhile find one. It also replaces an
            // instance that failed. The name is never free while this one lives.
            let next = create(&self.path, &self.sid, false)?;
            let taken = std::mem::replace(&mut self.next, next);
            connected.map(|()| taken)
        }
    }
}

/// After an answer, before the connection is dropped: on Windows that would throw away what the
/// helper has not read yet, so wait until it closes its end (at most 1 s). A Unix socket keeps it.
pub async fn wait_closed<R: AsyncRead + Unpin>(read: &mut R) {
    if cfg!(windows) {
        let mut rest = [0u8; 1];
        let _ = tokio::time::timeout(Duration::from_secs(1), read.read(&mut rest)).await;
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::agents::client::exchange;
    use crate::agents::win_user;
    use crate::agents::wire::Reply;
    use std::collections::BTreeSet;
    use std::io::{BufRead, BufReader as StdReader, Write};
    use std::os::windows::io::AsRawHandle;
    use std::path::PathBuf;
    use std::time::Instant;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::windows::named_pipe::ServerOptions;
    use tokio::task::spawn_blocking;

    const QUICK: Duration = Duration::from_millis(400);

    fn pipe(test: &str) -> PathBuf {
        PathBuf::from(format!(r"\\.\pipe\utter-test-{}-{test}", std::process::id()))
    }

    /// A client without the helper's limits.
    fn raw_client(path: &Path) -> std::fs::File {
        std::fs::OpenOptions::new().read(true).write(true).open(path).unwrap()
    }

    async fn read_line(stream: &mut BufReader<Stream>) -> String {
        let mut line = String::new();
        stream.read_line(&mut line).await.unwrap();
        line
    }

    #[tokio::test]
    async fn event_arrives_whole() {
        let path = pipe("whole");
        let mut listener = Listener::bind(&path).unwrap();
        let sent = format!("{{\"text\":\"{}\"}}\n", "Привет ".repeat(20_000));
        let (p, l) = (path.clone(), sent.clone());
        let client = spawn_blocking(move || exchange(&p, &l, false));
        let mut stream = BufReader::new(listener.accept().await.unwrap());
        assert!(read_line(&mut stream).await == sent, "the line changed on the way");
        assert_eq!(client.await.unwrap(), Ok(None));
    }

    #[tokio::test]
    async fn event_from_a_client_already_gone_is_kept() {
        // The helper hands an ordinary event over and exits, maybe before Utter takes it.
        let path = pipe("gone-first");
        let mut listener = Listener::bind(&path).unwrap();
        let mut client = raw_client(&path);
        client.write_all(b"one\n").unwrap();
        drop(client);
        let mut stream = BufReader::new(listener.accept().await.unwrap());
        assert_eq!(read_line(&mut stream).await, "one\n");
        // And the next client is taken as usual.
        let p = path.clone();
        let client = spawn_blocking(move || exchange(&p, "two\n", false));
        let mut stream = BufReader::new(listener.accept().await.unwrap());
        assert_eq!(read_line(&mut stream).await, "two\n");
        assert_eq!(client.await.unwrap(), Ok(None));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn twenty_at_once() {
        let path = pipe("twenty");
        let mut listener = Listener::bind(&path).unwrap();
        let server = tokio::spawn(async move {
            let mut readers = Vec::new();
            for _ in 0..20 {
                let stream = listener.accept().await.unwrap();
                readers.push(tokio::spawn(async move { read_line(&mut BufReader::new(stream)).await }));
            }
            let mut got = BTreeSet::new();
            for r in readers {
                got.insert(r.await.unwrap());
            }
            got
        });
        let clients: Vec<_> = (0..20)
            .map(|i| {
                let p = path.clone();
                spawn_blocking(move || exchange(&p, &format!("event {i:02}\n"), false))
            })
            .collect();
        for c in clients {
            assert_eq!(c.await.unwrap(), Ok(None));
        }
        let want: BTreeSet<String> = (0..20).map(|i| format!("event {i:02}\n")).collect();
        assert_eq!(server.await.unwrap(), want);
    }

    #[tokio::test]
    async fn answer_reaches_the_helper() {
        let path = pipe("answer");
        let mut listener = Listener::bind(&path).unwrap();
        let p = path.clone();
        let client = spawn_blocking(move || exchange(&p, "ask\n", true));
        let mut stream = BufReader::new(listener.accept().await.unwrap());
        assert_eq!(read_line(&mut stream).await, "ask\n");
        // The user thinks longer than handing over may take.
        tokio::time::sleep(Duration::from_millis(600)).await;
        stream.write_all(Reply::Allow { always: true }.to_line().as_bytes()).await.unwrap();
        wait_closed(&mut stream).await;
        assert_eq!(client.await.unwrap(), Ok(Some(Reply::Allow { always: true })));
    }

    #[tokio::test]
    async fn reply_survives_a_slow_reader() {
        let path = pipe("slow");
        let mut listener = Listener::bind(&path).unwrap();
        let p = path.clone();
        let client = spawn_blocking(move || {
            let mut c = raw_client(&p);
            c.write_all(b"ask\n").unwrap();
            std::thread::sleep(Duration::from_millis(500));
            let mut line = String::new();
            StdReader::new(c).read_line(&mut line).unwrap();
            line
        });
        let mut stream = BufReader::new(listener.accept().await.unwrap());
        assert_eq!(read_line(&mut stream).await, "ask\n");
        stream.write_all(Reply::Allow { always: false }.to_line().as_bytes()).await.unwrap();
        wait_closed(&mut stream).await;
        drop(stream);
        let line = client.await.unwrap();
        assert_eq!(serde_json::from_str::<Reply>(&line).unwrap(), Reply::Allow { always: false });
    }

    #[tokio::test]
    async fn a_client_that_never_closes_is_not_waited_for_long() {
        let path = pipe("stays");
        let mut listener = Listener::bind(&path).unwrap();
        let _client = raw_client(&path);
        let mut stream = listener.accept().await.unwrap();
        let start = Instant::now();
        wait_closed(&mut stream).await;
        assert!(start.elapsed() < Duration::from_millis(1500), "{:?}", start.elapsed());
    }

    #[tokio::test]
    async fn client_gone_is_noticed() {
        let path = pipe("gone");
        let mut listener = Listener::bind(&path).unwrap();
        let mut client = raw_client(&path);
        client.write_all(b"ask\n").unwrap();
        let mut stream = BufReader::new(listener.accept().await.unwrap());
        assert_eq!(read_line(&mut stream).await, "ask\n");
        drop(client);
        let mut rest = [0u8; 1];
        let read = tokio::time::timeout(Duration::from_secs(1), stream.read(&mut rest)).await.expect("noticed within 1 s");
        assert!(matches!(read, Ok(0) | Err(_)), "{read:?}");
    }

    #[test]
    fn no_utter_is_quick() {
        let start = Instant::now();
        let e = exchange(&pipe("nobody"), "x\n", true).unwrap_err();
        assert_eq!((e.stage, e.code), ("connect", 2));
        assert!(start.elapsed() < QUICK, "{:?}", start.elapsed());
    }

    #[tokio::test]
    async fn stuck_server_is_quick() {
        let path = pipe("stuck");
        let mut listener = Listener::bind(&path).unwrap();
        let p = path.clone();
        let client = spawn_blocking(move || {
            let start = Instant::now();
            (exchange(&p, &"x".repeat(4 << 20), true), start.elapsed())
        });
        let _never_read = listener.accept().await.unwrap();
        let (result, took) = client.await.unwrap();
        assert_eq!(result.unwrap_err().stage, "timeout");
        assert!(took < QUICK, "{took:?}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn busy_pipe_is_retried() {
        // As in `Listener`, a new instance takes the next client. One instance used again would not
        // do here: mio keeps the end of its last client and gives it to the first read of the next.
        let path = pipe("retried");
        let first = ServerOptions::new().first_pipe_instance(true).max_instances(2).create(&path).unwrap();
        let _occupant = raw_client(&path);
        first.connect().await.unwrap();
        let p = path.clone();
        let client = spawn_blocking(move || exchange(&p, "late\n", false));
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!client.is_finished(), "it waits while every instance is busy");
        let second = ServerOptions::new().max_instances(2).create(&path).unwrap();
        // An error here: the client has already written and gone (see `Listener::accept`).
        let _ = second.connect().await;
        let mut line = String::new();
        BufReader::new(second).read_line(&mut line).await.unwrap();
        assert_eq!(line, "late\n");
        assert_eq!(client.await.unwrap(), Ok(None));
    }

    #[tokio::test]
    async fn busy_pipe_gives_up() {
        let path = pipe("gives-up");
        let server = ServerOptions::new().first_pipe_instance(true).max_instances(1).create(&path).unwrap();
        let _occupant = raw_client(&path);
        server.connect().await.unwrap();
        let start = Instant::now();
        let p = path.clone();
        let e = spawn_blocking(move || exchange(&p, "x\n", false)).await.unwrap().unwrap_err();
        assert_eq!((e.stage, e.code), ("connect", 231));
        assert!(start.elapsed() < QUICK, "{:?}", start.elapsed());
    }

    #[tokio::test]
    async fn second_owner_is_refused() {
        // Another program holding the name could answer permission requests.
        let path = pipe("owner");
        let _first = Listener::bind(&path).unwrap();
        assert!(Listener::bind(&path).is_err());
    }

    #[tokio::test]
    async fn pipe_is_only_for_this_user() {
        let path = pipe("acl");
        let mut listener = Listener::bind(&path).unwrap();
        let only_me = win_user::normal_sddl(&format!("D:P(A;;FA;;;{})", win_user::current_sid().unwrap())).unwrap();
        let _client = raw_client(&path);
        // The first instance, and the one made when it was taken.
        let first = listener.accept().await.unwrap();
        assert_eq!(win_user::dacl_of(first.as_raw_handle()).unwrap(), only_me);
        let _client2 = raw_client(&path);
        let second = listener.accept().await.unwrap();
        assert_eq!(win_user::dacl_of(second.as_raw_handle()).unwrap(), only_me);
    }
}
