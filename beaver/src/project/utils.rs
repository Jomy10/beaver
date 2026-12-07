use std::io::BufRead;
use std::process::Child;
use std::sync::mpsc::{self, Receiver};
use std::{io, thread};

/// Returns a receiver for Stderr output (for use in error messages)
pub fn log_cmd_out(proc: &mut Child, target: &'static str) -> Receiver<String> {
    let stdout = proc.stdout.take().unwrap();
    let stderr = proc.stderr.take().unwrap();

    thread::spawn(move || {
        let reader = io::BufReader::new(stdout);
        let mut lines = reader.lines();

        while let Some(line) = lines.next() {
            let line = line.unwrap();

            log::info!(target: target, "{line}");
        }
    });

    let (stderr_tx, stderr_rx) = mpsc::channel();
    thread::spawn(move || {
        let reader = io::BufReader::new(stderr);
        let mut lines = reader.lines();

        while let Some(line) = lines.next() {
            let line = line.unwrap();

            log::warn!(target: target, "{line}");
            _ = stderr_tx.send(line);
        }
    });

    stderr_rx
}
