use std::collections::HashMap;
use std::ops::Deref;
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
#[cfg(windows)]
use std::os::windows::fs::MetadataExt;
#[cfg(target_os = "wasi")]
use std::os::wasi::fs::MetadataExt;
use std::sync::nonpoison::{Mutex, MutexGuard};
use std::{fs, io, sync};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::UNIX_EPOCH;

use camino::{Utf8Path, Utf8PathBuf};
use dashmap::DashMap;
use log::*;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use url::Url;

use crate::BeaverError;
use super::remote_file::unzip_url;

const MAGIC: &[u8; 4] = b"BVRC";
const VERSION: u32 = 1;

type PathHash = blake3::Hash;
type UserVariableNameHash = blake3::Hash;

/// The cache stores variables that are computed once and then stored or are
/// re-used across beaver invocations.
///
/// The cache file is considered to be alloed to be deleted without consequences
/// when an error occurrs during read, the file is simply discarded and calculations
/// will run again.
#[derive(Debug)]
pub struct Cache {
    path: PathBuf,
    data: CacheData,
    /// maps path -> path hash (for re-use) + compiler fingerprint
    fingerprints: DashMap<Utf8PathBuf, (PathHash, Fingerprint)>,
    /// Exists to prevent concurrent callers from doing the same calculation twice
    /// key: compiler, probe_key
    new_compiler_probes: DashMap<(PathHash, blake3::Hash), Arc<OnceLock<()>>>,
    dirty: AtomicBool
}

#[derive(Serialize, Deserialize, Default, Debug)]
struct CacheData {
    /// Checks on a specific compiler
    compilers: DashMap<PathHash, CompilerEntry>,
    /// UserVariables is not a DashMap, because we did not implement any snychronization, so it
    /// cannot be accessed concurrently because of initialization
    ///
    /// HashMap maps beaver_script_file -> fingerprint + variables
    user_variables: DeMutex<HashMap<PathHash, (Fingerprint, HashMap<UserVariableNameHash, Vec<u8>>)>>,
    /// Holds fingerprint for a file in a specific context. Used to check if a file has changed.
    /// The context is used to differentiate between different checks that rely on the same file.
    file_contexts: DashMap<String, Vec<(Utf8PathBuf, Fingerprint)>>,
    /// Holds the local path to a remote file/dir
    remote_paths: DeMutex<HashMap<(RemoteType, Url), Utf8PathBuf>>,
    /// Map the source path (either local path or from remote_paths) and the flags used to configure the
    /// exernal build system to a directory containing the build files
    external_build_dir: DashMap<(Utf8PathBuf, Arc<Vec<String>>), Utf8PathBuf>,
    /// Map the directory containing the build files (see external_build_dir) to the files to look for
    /// changes for
    external_build_files: DashMap<Utf8PathBuf, Vec<(Utf8PathBuf, Fingerprint)>>,
}

#[derive(Serialize, Deserialize, Debug)]
struct CompilerEntry {
    probes: DashMap<blake3::Hash, Vec<u8>>,
    fingerprint: Fingerprint
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
struct Fingerprint {
    size: u64,
    mtime_ns: u128,

    #[cfg(any(unix, target_os = "wasi"))]
    ino: u64,
    #[cfg(unix)]
    mode: u32,
    #[cfg(unix)]
    uid: u32,
    #[cfg(unix)]
    gid: u32,

    #[cfg(windows)]
    file_attrs: u32,
}

#[derive(Debug, Default)]
struct DeMutex<T>(Mutex<T>);

impl<'de, T: serde::Deserialize<'de>> Deserialize<'de> for DeMutex<T> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
        where D: serde::Deserializer<'de>
    {
        T::deserialize(deserializer).map(|v| DeMutex(Mutex::new(v)))
    }
}

impl<T: serde::Serialize> Serialize for DeMutex<T> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
        where S: serde::Serializer
    {
        self.0.lock().serialize(serializer)
    }
}

impl<T> Deref for DeMutex<T> {
    type Target = Mutex<T>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RemoteType {
    Http,
    Git,
}

impl Cache {
    /// Load the cache from a file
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
            data,
            fingerprints: DashMap::new(),
            new_compiler_probes: DashMap::new(),
            dirty: false.into()
        }
    }

    pub fn insert_or_set_external_build_files(
        &self,
        build_files_dir: Utf8PathBuf,
        files: impl Iterator<Item = Utf8PathBuf>
    ) -> crate::Result<()> {
        let files = files.map(|file| self.fingerprint(&file)
            .map(|(_, fingerprint)| (file, fingerprint))
            .map_err(|err| BeaverError::io(err, "while fingerprinting cmake build files"))
        ).collect::<crate::Result<Vec<_>>>()?;

        match self.data.external_build_files.entry(build_files_dir) {
            dashmap::Entry::Occupied(mut entry) => *entry.get_mut() = files,
            dashmap::Entry::Vacant(entry) => _ = entry.insert(files),
        }

        Ok(())
    }

    /// Checks if all the specified files are present (does not check that these
    /// are the only files present)
    pub fn external_build_files_present<'a>(
        &self,
        build_files_dir: &Utf8Path,
        files: impl Iterator<Item = &'a Utf8Path>
    ) -> crate::Result<bool> {
        let Some(cached_files) = self.data.external_build_files.get(build_files_dir) else { return Ok(false); };
        for file in files {
            if !cached_files.iter().any(|(f, _)| f == file) {
                return Ok(false);
            }
        }
        return Ok(true);
    }

    pub fn external_build_files_changed(
        &self,
        build_files_dir: &Utf8Path,
    ) -> crate::Result<bool> {
        let Some(mut val) = self.data.external_build_files.get_mut(build_files_dir) else {
            return Ok(true);
        };

        let mut changed = false;
        for (file, fingerprint) in val.iter_mut() {
            let (_, current_fingerprint) = self.fingerprint(file)
                .map_err(|err| BeaverError::io(err, format!("while fingerprinting {}", file)))?;
            if *fingerprint != current_fingerprint {
                *fingerprint = current_fingerprint;
                changed = true;
            }
        }

        Ok(changed)
    }

    pub fn get_or_set_external_build_dir<'a>(
        &'a self,
        source_dir: Utf8PathBuf,
        config_args: impl Into<Arc<Vec<String>>>,
        set: impl FnOnce() -> Utf8PathBuf
    ) -> dashmap::mapref::one::RefMut<'a, (Utf8PathBuf, Arc<Vec<String>>), Utf8PathBuf> {
        self.data.external_build_dir.entry((source_dir, config_args.into()))
            .or_insert_with(set)
    }

    pub fn get_or_copy_remote_path<'a>(&self,
        temp_dir: &Utf8Path, remote_paths_path: &Utf8Path,
        ty: RemoteType, url: Url
    ) -> crate::Result<sync::nonpoison::MappedMutexGuard<'_, Utf8PathBuf>> {
        let mut guard = self.data.remote_paths.lock();

        let key = (ty, url);
        let url = &key.1;

        if !guard.contains_key(&key) {
            let mut file_name = String::new();
            if let Some(domain) = url.domain() {
                file_name.push_str(domain);
                file_name.push('_');
            }
            match ty {
                RemoteType::Http => if let Some(v) = url.path_segments().and_then(|v| v.last()) {
                    file_name.push_str(v);
                    file_name.push('_');
                },
                RemoteType::Git => _ = if let Some(v) = url.path_segments() {
                    v.take(2).for_each(|v| {
                        file_name.push_str(v);
                        file_name.push('_');
                    })
                },
            };
            let hash = Sha256::digest(url.as_str());
            hash[..8].iter().map(|v| format!("{:02x}", v)).collect_into(&mut file_name);

            let dest_path = remote_paths_path.join(file_name);

            let path = match ty {
                RemoteType::Http => unzip_url::<sha2::Sha256>(url, None, temp_dir, remote_paths_path)?,
                RemoteType::Git => {
                    info!("Cloning git repository {}", url.as_str());
                    git2::Repository::clone_recurse(url.as_str(), &dest_path)?;
                    dest_path
                },
            };

            guard.insert(key.clone(), path);
        }

        Ok(MutexGuard::map(guard, |map| map.get_mut(&key).unwrap()))
    }

    pub fn files_changed_in_context(
        &self,
        context: String,
        files: impl Iterator<Item = Utf8PathBuf>
    ) -> crate::Result<bool> {
        let mut ctx = self.data.file_contexts.entry(context)
            .or_default();

        let files = files.map(|file| {
            let fingerprint = self.fingerprint(&file)
                .map_err(|err| BeaverError::io(err, format!("while fingerprinting file path ({}) for file changes", &file)))?
                .1;
            Ok::<_, BeaverError>((file, fingerprint))
        }).collect::<crate::Result<Vec<_>>>()?;

        if ctx.len() != files.len() {
            *ctx = files;
            self.dirty.store(true, Ordering::Release);
            return Ok(true);
        }

        let changed = ctx.iter().map(|v| v.1)
            .zip(files.iter().map(|v| v.1))
            .any(|(cache_fingerprint, fingerprint)| cache_fingerprint != fingerprint);

        if changed {
            *ctx = files;
            self.dirty.store(true, Ordering::Release);
        }

        return Ok(changed);
    }

    pub fn get_or_set_user_variable<T, F, E>(
        &self,
        beaver_script_file: &Utf8Path,
        var_name: &str,
        var_get: F,
    ) -> crate::Result<T>
        where T: Serialize + DeserializeOwned,
              F: FnOnce() -> Result<T, E>,
              E: std::error::Error + Send + Sync + 'static
    {
        let (file_key, fingerprint) = self.fingerprint(beaver_script_file)
            .map_err(|err| BeaverError::io(err, "while fingerprinting file path for variable"))?;
        let var_key = blake3::hash(var_name.as_bytes());

        // lock for the entire function. User variables can only be accessed concurrently.
        // Beaver script is executed on one thread, so this isn't a bottlenck
        let mut user_variables = self.data.user_variables.lock();

        // 1. Check cache hit
        if let Some(value) = self.get_user_var_impl(&mut user_variables, file_key, fingerprint, var_key) {
            return Ok(value);
        }

        // 2. Cache miss
        let val = var_get().map_err(|err| BeaverError::VarCacheResult(var_name.to_string(), Box::new(err)))?;
        self.set_user_var_impl(&mut user_variables, file_key, fingerprint, var_key, &val)?;

        Ok(val)
    }

    pub fn get_user_var<T: DeserializeOwned>(
        &self,
        beaver_script_file: &Utf8Path,
        var_name: &str,
    ) -> crate::Result<Option<T>> {
        let (file_key, fingerprint) = self.fingerprint(beaver_script_file)
            .map_err(|err| BeaverError::io(err, "while fingerprinting file path for variable"))?;
        let var_key = blake3::hash(var_name.as_bytes());

        let mut user_variables = self.data.user_variables.lock();
        Ok(self.get_user_var_impl(&mut user_variables, file_key, fingerprint, var_key))
    }

    pub fn set_user_var<T: Serialize>(
        &self,
        beaver_script_file: &Utf8Path,
        var_name: &str,
        var: T,
    ) -> crate::Result<()> {
        let (file_key, fingerprint) = self.fingerprint(beaver_script_file)
            .map_err(|err| BeaverError::io(err, "while fingerprinting file path for variable"))?;
        let var_key = blake3::hash(var_name.as_bytes());

        let mut user_variables = self.data.user_variables.lock();

        self.set_user_var_impl(&mut user_variables, file_key, fingerprint, var_key, &var)
    }

    fn get_user_var_impl<T: DeserializeOwned>(
        &self,
        user_variables: &mut MutexGuard<'_, HashMap<blake3::Hash, (Fingerprint, HashMap<blake3::Hash, Vec<u8>>)>>,
        file_key: blake3::Hash,
        fingerprint: Fingerprint,
        var_key: blake3::Hash
    ) -> Option<T> {
        match user_variables.get(&file_key) {
            Some(e) if e.0 == fingerprint => {
                if let Some(var) = e.1.get(&var_key) {
                    if let Ok(t) = postcard::from_bytes(&*var) {
                        return Some(t);
                    }
                }
            },
            _ => {}
        }

        None
    }

    fn set_user_var_impl<T: Serialize>(
        &self,
        user_variables: &mut MutexGuard<'_, HashMap<blake3::Hash, (Fingerprint, HashMap<blake3::Hash, Vec<u8>>)>>,
        file_key: blake3::Hash,
        fingerprint: Fingerprint,
        var_key: blake3::Hash,
        value: &T
    ) -> crate::Result<()> {
        let bytes = postcard::to_allocvec(value)?;

        let file_entry = user_variables
            .entry(file_key)
            .or_insert_with(|| (fingerprint, HashMap::new()));

        file_entry.1.insert(var_key, bytes);
        self.dirty.store(true, Ordering::Release);
        Ok(())
    }

    pub fn get_or_probe_compiler_entry<T, F>(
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
            .map_err(|err| BeaverError::io(err, "while fingerprinting compiler path"))?;
        let probe_key = blake3::hash(name.as_bytes());

        // 1. Check cache hit
        match self.data.compilers.get(&compiler_key) {
            Some(e) if e.fingerprint == fingerprint => {
                if let Some(bytes) = e.probes.get(&probe_key) {
                    if let Ok(t) = postcard::from_bytes(&*bytes) {
                        return Ok(t);
                    }
                }
            },
            _ => {}
        }

        // 2. Cache miss

        // This code will ensure that the probe is only ran once, even when
        // this `get_or_probe` is called concurrently by multiple sources.
        // The gat is an Arc, which means the `new_compiler_probes` is
        // released immediately
        let gate = self.new_compiler_probes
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
            let mut entry = self.data
                .compilers
                .entry(compiler_key)
                .or_insert_with(|| CompilerEntry { probes: DashMap::new(), fingerprint });

            // Check if compiler exe changed. If so, reset
            if entry.fingerprint != fingerprint {
                *entry = CompilerEntry { probes: DashMap::new(), fingerprint }
            }

            entry.probes.insert(probe_key, bytes);
            self.dirty.store(true, Ordering::Release);
            result = Some(t);
            Ok::<(), BeaverError>(())
        })?;

        match result {
            Some(t) => Ok(t),
            None => {
                let compiler_entry = self.data.compilers.get(&compiler_key).unwrap();
                let probe_data = compiler_entry.probes.get(&probe_key).unwrap();
                let probe = postcard::from_bytes(&*probe_data);
                probe.map_err(BeaverError::from)
            }
        }
    }

    /// Cache should be invalidated when the compiler changes (upgraded, replaced, etc).
    /// The fingerprint is used for this purpose.
    ///
    /// This is a general method for any fingerprint to a file. Also used for variables for example.
    fn fingerprint(&self, path: &Utf8Path) -> io::Result<(blake3::Hash, Fingerprint)> {
        if let Some(v) = self.fingerprints.get(path) {
            return Ok(*v);
        }

        let meta = fs::metadata(path)?;
        let mtime_ns = meta.modified()?
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);

        #[cfg(unix)]
        let v = (
            blake3::hash(path.as_str().as_bytes()),
            Fingerprint {
                size: meta.len(),
                mtime_ns,
                ino: meta.ino(),
                mode: meta.mode(),
                uid: meta.uid(),
                gid: meta.gid(),
            }
        );

        #[cfg(windows)]
        let v = (
            blake3::hash(path.as_str().as_bytes()),
            Fingerprint {
                size: meta.len(),
                mtime_ns,
                file_attrs: meta.file_attributes(),
            }
        );

        #[cfg(target_os = "wasi")]
        let v = (
            blake3::hash(path.as_str().as_bytes()),
            Fingerprint {
                size: meta.len(),
                mtime_ns,
                ino: meta.ino()
            }
        );

        self.fingerprints.insert(path.to_path_buf(), v);
        Ok(v)
    }

    /// Save the cache to disk
    pub fn save(&self) -> crate::Result<()> {
        if !self.dirty.swap(false, Ordering::AcqRel) {
            return Ok(());
        }

        trace!("Saving cache to {}", self.path.display());

        let mut head = MAGIC.to_vec();
        head.extend_from_slice(&VERSION.to_le_bytes());
        let bytes = postcard::to_extend(&self.data, head)?;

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
