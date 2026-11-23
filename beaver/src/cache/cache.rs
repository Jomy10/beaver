use std::collections::HashMap;
use std::{fs, io};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::sync::nonpoison::{Mutex, RwLock};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::UNIX_EPOCH;

use camino::{Utf8Path, Utf8PathBuf};
use log::*;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::BeaverError;

const MAGIC: &[u8; 4] = b"BVRC";
const VERSION: u32 = 1;

/// The cache stores variables that are computed once and then stored or are
/// re-used across beaver invocations.
///
/// The cache file is considered to be alloed to be deleted without consequences
/// when an error occurrs during read, the file is simply discarded and calculations
/// will run again.
#[derive(Debug)]
pub struct Cache {
    path: PathBuf,
    data: RwLock<CacheData>,
    /// maps compiler path -> compiler hash + compiler fingerprint
    fingerprints: RwLock<HashMap<Utf8PathBuf, (blake3::Hash, Fingerprint)>>,
    /// Exists to prevent concurrent callers from doing the same calculation twice
    /// key: compiler, probe_key
    new_compiler_probes: Mutex<HashMap<(blake3::Hash, blake3::Hash), Arc<OnceLock<()>>>>,
    dirty: AtomicBool
}

#[derive(Serialize, Deserialize, Default, Debug)]
struct CacheData {
    compilers: HashMap<blake3::Hash, CompilerEntry>
}

#[derive(Serialize, Deserialize, Debug)]
struct CompilerEntry {
    probes: HashMap<blake3::Hash, Vec<u8>>,
    fingerprint: Fingerprint
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
struct Fingerprint {
    size: u64,
    mtime_ns: u128
}

impl Cache {
    pub fn load(path: PathBuf) -> Self {
        let data = fs::read(&path)
            .ok()
            .and_then(|b| {
                let rest = b
                    .strip_prefix(&MAGIC[..])?
                    .strip_prefix(&VERSION.to_le_bytes()[..])?;
                postcard::from_bytes::<CacheData>(rest).ok()
            }).unwrap_or_default();

        Self {
            path,
            data: RwLock::new(data),
            fingerprints: RwLock::new(HashMap::new()),
            new_compiler_probes: Mutex::new(HashMap::new()),
            dirty: false.into()
        }
    }

    pub fn get_or_probe<T, F>(
        &self,
        compiler: &Utf8Path,
        name: &str,
        probe: F,
        msg: Option<&str>
    ) -> crate::Result<T>
        where
            T: Serialize + DeserializeOwned,
            F: FnOnce() -> crate::Result<T>,
    {
        let (compiler_key, fingerprint) = self.fingerprint(compiler)
            .map_err(|err| BeaverError::io(err, "fingerprinting compiler path"))?;
        let probe_key = blake3::hash(name.as_bytes());

        // 1. Check cache hit
        {
            let data = self.data.read();
            match data.compilers.get(&compiler_key) {
                Some(e) if e.fingerprint == fingerprint => {
                    if let Some(bytes) = e.probes.get(&probe_key) {
                        if let Ok(t) = postcard::from_bytes(bytes) {
                            return Ok(t);
                        }
                    }
                },
                _ => {}
            }
        }

        // 2. Cache miss

        // This code will ensure that the probe is only ran once, even when
        // this `get_or_probe` is called concurrently by multiple sources.
        // The gat is an Arc, which means the `new_compiler_probes` is
        // released immediately
        let gate = self.new_compiler_probes.lock()
            .entry((compiler_key, probe_key))
            .or_default()
            .clone();

        let mut result: Option<T> = None;
        // When multiple callers call this function with the same arguments,
        // they are stopped here until the first one finishes initializing
        gate.get_or_try_init(|| {
            match msg {
                Some(msg) => info!("{}", msg),
                None => info!("Probing {} for {}", compiler.file_name().unwrap_or(compiler.as_str()), name),
            }
            // get and store
            let t = probe()?;
            let bytes = postcard::to_allocvec(&t)?;
            let mut data = self.data.write();
            let entry = data
                .compilers
                .entry(compiler_key)
                .or_insert_with(|| CompilerEntry { probes: HashMap::new(), fingerprint });

            // Check if compiler exe changed. If so, reset
            if entry.fingerprint != fingerprint {
                *entry = CompilerEntry { probes: HashMap::new(), fingerprint }
            }

            entry.probes.insert(probe_key, bytes);
            self.dirty.store(true, Ordering::Release);
            result = Some(t);
            Ok::<(), BeaverError>(())
        })?;

        match result {
            Some(t) => Ok(t),
            None => {
                let data = self.data.read();
                let compiler_entry = data.compilers.get(&compiler_key).unwrap();
                let probe_data = compiler_entry.probes.get(&probe_key).unwrap();
                let probe = postcard::from_bytes(probe_data);
                probe.map_err(BeaverError::from)
            }
        }
    }

    /// Cache should be invalidated when the compiler changes (upgraded, replaced, etc).
    /// The fingerprint is used for this purpose.
    fn fingerprint(&self, compiler: &Utf8Path) -> io::Result<(blake3::Hash, Fingerprint)> {
        if let Some(v) = self.fingerprints.read().get(compiler) {
            return Ok(*v);
        }

        let meta = fs::metadata(compiler)?;
        let mtime_ns = meta.modified()?
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);

        let v = (
            blake3::hash(compiler.as_str().as_bytes()),
            Fingerprint { size: meta.len(), mtime_ns }
        );
        self.fingerprints.write().insert(compiler.to_path_buf(), v);
        Ok(v)
    }

    /// Save the cache to disk
    pub fn save(&self) -> crate::Result<()> {
        if !self.dirty.swap(false, Ordering::AcqRel) {
            return Ok(());
        }

        let mut head = MAGIC.to_vec();
        head.extend_from_slice(&VERSION.to_le_bytes());
        let bytes = postcard::to_extend(&*self.data.read(), head)?;

        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)
                .map_err(|err| BeaverError::io(err, "creating cache parent directory"))?;
        }

        let tmp = self.path.with_extension(format!("tmp{}", std::process::id()));
        fs::write(&tmp, bytes)
            .map_err(|err| BeaverError::io(err, "writing cache file"))?;
        fs::rename(tmp, &self.path)
            .map_err(|err| BeaverError::io(err, "writing cache file"))?;

        Ok(())
    }
}
