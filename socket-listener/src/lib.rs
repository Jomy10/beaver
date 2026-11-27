#![cfg_attr(windows, feature(windows_unix_domain_sockets))]

use std::io::{BufRead, BufReader, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use std::io;
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
#[cfg(windows)]
use std::os::windows::net::{UnixListener, UnixStream};
use std::path::Path;

use camino::{Utf8Path, Utf8PathBuf};
use log::error;

pub type Stream = UnixStream;

pub struct SocketListener {
    listener: UnixListener,
    sock: Utf8PathBuf,
}

impl SocketListener {
    pub fn bind(tmp_dir: impl AsRef<Path>) -> io::Result<Self> {
        // let dir = std::env::temp_dir().join(format!("bvr-sock-{}", uuid::Uuid::new_v4()));
        // let mut dirbuilder = fs::DirBuilder::new();
        // #[cfg(unix)]
        // std::os::unix::fs::DirBuilderExt::mode(&mut dirbuilder, 0o700);
        // dirbuilder.create(tmp_dir);

        let sock = tmp_dir.as_ref().join("sock");
        let listener = match UnixListener::bind(&sock) {
            Ok(l) => l,
            Err(e) => return Err(e)
        };

        Ok(Self { listener, sock: Utf8PathBuf::from_path_buf(sock).unwrap() })
    }

    pub fn socket_file(&self) -> &Utf8Path {
        &self.sock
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
                for stream in self.listener.incoming() {
                    if stop.load(Ordering::SeqCst) { break; }
                    let Ok(stream) = stream else { continue };

                    // Run on the same thread, bc we will only run this sequentially
                    // (pool 1)
                    stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
                    let mut line = String::new();
                    if let Err(err) = BufReader::new(&stream).read_line(&mut line) {
                        error!("Error reading from unix socket: {}", err);
                        continue;
                    }
                    stream.set_read_timeout(None).unwrap();

                    let mut w = &stream;
                    let name = line.trim_end();

                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| handler(name)))
                        .map(|v| v.map_err(|err| err.to_string()))
                        .unwrap_or_else(|_| Err(format!("callback {name} panicked")));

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
            res
        })
    }
}
