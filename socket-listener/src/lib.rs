#![cfg_attr(windows, feature(windows_unix_domain_sockets))]

use std::io::{self, BufRead};
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
#[cfg(windows)]
use std::os::windows::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

use log::*;

pub type Stream = UnixStream;

pub struct SocketListener {
    listener: UnixListener,
    sock: PathBuf,
}

impl SocketListener {
    pub fn bind(socket_file: impl AsRef<Path>) -> io::Result<Self> {
        // let dir = std::env::temp_dir().join(format!("bvr-sock-{}", uuid::Uuid::new_v4()));
        // let mut dirbuilder = fs::DirBuilder::new();
        // #[cfg(unix)]
        // std::os::unix::fs::DirBuilderExt::mode(&mut dirbuilder, 0o700);
        // dirbuilder.create(tmp_dir);

        // let sock = tmp_dir.as_ref().join("sock");
        let listener = match UnixListener::bind(socket_file.as_ref()) {
            Ok(l) => l,
            Err(e) => return Err(e)
        };

        Ok(Self { listener, sock: socket_file.as_ref().to_path_buf() })
    }

    /// Listen until the `work` is done
    pub fn listen_until<E: ToString, T>(&self,
        handler: impl Fn(&str) -> Result<(), E> + Sync,
        work: impl FnOnce() -> T
    ) -> T {
        let stop = AtomicBool::new(false);
        let handler = &handler;

        std::thread::scope(|s| {
            s.spawn(|| {
                // Wait for incoming connection
                for stream in self.listener.incoming() {
                    if stop.load(Ordering::SeqCst) { break; }
                    let stream = match stream {
                        Ok(stream) => stream,
                        Err(err) => {
                            error!("{err}");
                            continue;
                        },
                    };

                    // Run on the same thread, bc we will only run this sequentially
                    // (pool 1)
                    stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
                    let mut line = String::new();
                    if let Err(err) = io::BufReader::new(&stream).read_line(&mut line) {
                        error!("Error reading from unix socket: {}", err);
                        continue;
                    }
                    stream.set_read_timeout(None).unwrap();

                    let mut w = &stream;
                    let cmd = line.trim_end();

                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| handler(cmd)))
                        .map(|v| v.map_err(|err| err.to_string()))
                        .unwrap_or_else(|_| Err(format!("callback {cmd} panicked")));

                    if let Err(err) = match result {
                        Ok(()) => writeln!(w, "ok"),
                        Err(e) => writeln!(w, "err {}", e.replace("\n", " | "))
                    } {
                        error!("Error writing to unix socket: {}", err);
                    }
                }
            });

            let res = work();

            stop.store(true, Ordering::SeqCst);
            // Wake the listener so that the thread returns
            let _ = std::os::unix::net::UnixStream::connect(&self.sock);
            res
        })
    }
}

#[derive(Debug)]
pub enum SendError {
    Io(io::Error),
    Worker(String),
}

impl From<io::Error> for SendError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

impl std::fmt::Display for SendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SendError::Io(err) => err.fmt(f),
            SendError::Worker(str) => {
                f.write_str("Callback worker failed: ")?;
                f.write_str(str)
            },
        }
    }
}

pub fn send(socket: impl AsRef<Path>, data: &str) -> Result<(), SendError> {
    let mut stream = UnixStream::connect(socket)?;
    stream.set_read_timeout(None)?;
    stream.write_all(data.as_bytes())?;
    if !data.ends_with('\n') {
        stream.write_all(b"\n")?;
    }
    stream.flush()?;

    let mut reply = String::new();
    io::BufReader::new(&stream).read_line(&mut reply)?;
    match reply.trim_end() {
        "ok" => Ok(()),
        err => Err(SendError::Worker(err.strip_prefix("err ").unwrap_or(err).to_string()))
    }
}
