//! Utter's side of the line to `utter-agent`: where it listens and takes connections.

use std::io;
use std::path::Path;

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

    pub type Stream = tokio::io::DuplexStream;

    pub struct Listener;

    impl Listener {
        pub fn bind(_path: &Path) -> io::Result<Listener> {
            Err(io::ErrorKind::Unsupported.into())
        }

        pub async fn accept(&mut self) -> io::Result<Stream> {
            Err(io::ErrorKind::Unsupported.into())
        }
    }
}
