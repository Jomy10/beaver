#![allow(unused)] // For Beaver 5.0

use std::collections::HashSet;
use std::io::{BufWriter, Read, Write};
use std::thread::JoinHandle;
use std::{fs, io};
use std::path::PathBuf;

use log::*;

macro_rules! mb {
    ($v: literal) => {
        $v * 1_000_000
    };
}

// TODO: instead of HashSet and then writing -> Write directly to buffered writer
// on drop, close the file & check size, if bigger than 128mb -> dedup entries
//
// On clean -> delete file
#[derive(Debug)]
pub struct CleanList {
    write_thread: Option<JoinHandle<Result<(), io::Error>>>,
    tx: Option<std::sync::mpsc::Sender<String>>,
    // writer: BufWriter<File>,
    // list: Mutex<HashSet<String>>,
    storage_file: PathBuf
}

impl CleanList {
    pub fn new(file: PathBuf) -> crate::Result<Self> {
        let f = fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(&file)?;

        let (tx, rx) = std::sync::mpsc::channel::<String>();

        // TODO: in the future, use async -> tokio green threads?
        let t = std::thread::spawn(move || {
            let mut w = BufWriter::new(f);
            while let Ok(file) = rx.recv() {
                if let Err(err) = w.write(file.as_bytes())
                    .and_then(|_| w.write(b"\n"))
                {
                    error!("Couldn't write file to clean list: {}", err);
                    continue;
                }
            }
            w.flush()
        });

        Ok(Self {
            write_thread: Some(t),
            tx: Some(tx),
            storage_file: file
        })
    }

    pub fn add_file(&self, str: String) {
        match self.tx.as_ref().unwrap().send(str) {
            Ok(_) => {},
            Err(err) => error!("Couldn't add file to CleanList: {}", err)
        }
    }

    pub fn clean_files(&self) -> crate::Result<()> {
        let mut f = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&self.storage_file)?;

        let mut data = Vec::new();
        f.read_to_end(&mut data)?;
        let files = Self::read_files(data.as_slice())?;

        for file in files {
            if let Err(err) = fs::remove_file(file) {
                trace!("Cannot delete file in clean list: {}", err);
            }
        }

        // Truncate file
        f.set_len(0)?;

        Ok(())
    }

    fn read_files(data: &[u8]) -> io::Result<HashSet<&str>> {
        let lines = data.split(|c| *c == b'\n')
            .map(|file| unsafe { str::from_utf8_unchecked(file) });
        return Ok(HashSet::from_iter(lines));
    }

}

impl Drop for CleanList {
    fn drop(&mut self) {
        self.tx = None;
        match self.write_thread.take().unwrap().join() {
            Ok(Ok(())) => {},
            Ok(Err(err)) => {
                error!("{}", err);
                return;
            },
            Err(err) => {
                error!("{:?}", err);
                return;
            }
        }

        let file_len = match fs::metadata(&self.storage_file) {
            Ok(meta) => meta.len(),
            Err(err) => {
                if fs::exists(&self.storage_file).unwrap_or(false) {
                    warn!("Couldn't query CleanList file's size: {}", err);
                }
                return;
            }
        };

        if file_len > mb!(128) {
            trace!("CleanList file has exceeded 128mb, filtering duplicate values");

            let mut f = match fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&self.storage_file)
            {
                Ok(f) => f,
                Err(err) => {
                    error!("Couldn't open CleanList file for shrinking: {}", err);
                    return;
                }
            };

            let mut content = Vec::new();
            f.read_to_end(&mut content);
            let files = match Self::read_files(content.as_slice()) {
                Ok(files) => files,
                Err(err) => {
                    error!("Couldn't read CleanList file: {}", err);
                    return;
                }
            };

            f.set_len(0);

            let mut writer = BufWriter::new(f);
            for file in files {
                writer.write(file.as_bytes());
                writer.write(b"\n");
            }
        }
    }
}
