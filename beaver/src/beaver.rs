use std::borrow::Cow;
use std::ffi::OsStr;
use std::{fs, sync};
use std::io::IsTerminal;
use std::sync::{Arc, OnceLock};
use std::sync::nonpoison::{RwLock, RwLockReadGuard};
use std::sync::atomic::{AtomicUsize, Ordering};

use camino::{Utf8Path, Utf8PathBuf};
use itertools::Itertools;
use target_lexicon::Triple;
use log::*;
use url::Url;
use utils::path::IntoUtf8PathBuf;

use crate::BeaverError;
use crate::cache::{Cache, Check, RemoteType};
use crate::command::{Command, Commands};
use crate::optimization_mode::OptimizationMode;
use crate::phase_hook::{Phase, PhaseHooks, PhaseStep};
use crate::project::{CMakeCache, Project, import_cargo_project, import_cmake_project, import_meson_project, import_spm_project};
use crate::target::Target;
use crate::target::params::{ArtifactType, ExecutableArtifactType};
use crate::tools::set_target_triple;

#[derive(Debug)]
pub struct Beaver {
    projects: RwLock<Vec<Arc<Project>>>,
    current_project_id: AtomicUsize,
    cache: Arc<Cache>,
    check: Check,
    color_enabled: bool,
    base_dir: Utf8PathBuf,
    base_build_dir: Utf8PathBuf,
    /// base_dir/build/platform/opt
    build_dir: Utf8PathBuf,
    external_build_files_dir: Utf8PathBuf,
    remote_file_path: Utf8PathBuf,
    optimization_mode: OptimizationMode,
    pub(crate) debug: bool,
    pub(crate) verbose: bool,
    pub(crate) unix_socket_file: OnceLock<Utf8PathBuf>,
    // pub(crate) enable_unix_socket: AtomicBool,
    temp_dir: OnceLock<Utf8PathBuf>,
    /// The amount of threads to use for external build systems (default: 1)
    pub(crate) external_depth: u32,

    pub(crate) cmake_cache: CMakeCache,

    commands: Commands,
    hooks: PhaseHooks,
}

impl Beaver {
    // Init //
    pub fn new(
        base_dir: impl IntoUtf8PathBuf,
        build_dir: impl IntoUtf8PathBuf,
        color_enabled: Option<bool>,
        target_triple: Triple,
        opt: OptimizationMode,
        debug: bool,
        verbose: bool
    ) -> crate::Result<Arc<Self>> {
        trace!("Initializing beaver...");
        let build_dir = build_dir.into_utf8_path_buf()?;
        let objects_build_dir = build_dir
            .join(target_triple.to_string())
            .join(opt.lowercase_name());
        let external_build_files_dir = objects_build_dir.join("__beaver_external");
        trace!("build dir = {build_dir:?}");
        trace!("objects build dir = {objects_build_dir:?}");

        let base_dir = base_dir.into_utf8_path_buf()?;
        trace!("base dir = {base_dir:?}");

        if !objects_build_dir.exists() {
            fs::create_dir_all(&objects_build_dir)
                .map_err(|err| BeaverError::io(err, "while creating build directory"))?;
        }

        set_target_triple(target_triple);

        let cache_file = build_dir.join("beaver.cache");
        trace!("cache file = {cache_file:?}");
        let cache = Arc::new(Cache::load(cache_file.into_std_path_buf()));

        let remote_file_path = build_dir.join("__remote_files");
        if !remote_file_path.exists() {
            fs::create_dir(&remote_file_path)
                .map_err(|err| BeaverError::io(err, "while creating remote file directory"))?;
        }

        Ok(Arc::new(Self {
            projects: RwLock::new(Vec::new()),
            current_project_id: 0.into(),
            cache: cache.clone(),
            check: Check::new(cache),
            color_enabled: color_enabled.unwrap_or_else(|| std::io::stdout().is_terminal()),
            base_dir: base_dir,
            base_build_dir: build_dir,
            build_dir: objects_build_dir,
            external_build_files_dir,
            remote_file_path,
            optimization_mode: opt,
            debug,
            verbose,
            unix_socket_file: OnceLock::new(),
            temp_dir: OnceLock::new(),
            external_depth: 1,
            cmake_cache: CMakeCache::default(),
            commands: Commands::new(),
            hooks: PhaseHooks::new()
        }))
    }

    // Getters //

    pub fn optimization_mode(&self) -> OptimizationMode {
        self.optimization_mode
    }

    pub fn cache(&self) -> &Cache {
        &self.cache
    }

    pub fn check(&self) -> &Check {
        &self.check
    }

    pub fn color_enabled(&self) -> bool {
        self.color_enabled
    }

    pub(crate) fn base_dir(&self) -> &Utf8Path {
        &self.base_dir
    }

    pub fn base_build_dir(&self) -> &Utf8Path {
        &self.base_build_dir
    }

    pub fn build_dir(&self) -> &Utf8Path {
        &self.build_dir
    }

    pub(crate) fn temp_dir(&self) -> crate::Result<&Utf8Path> {
        self.temp_dir.get_or_try_init(|| {
            let tempdir = std::env::temp_dir();
            let tempdir = tempdir.join(format!("bvr-tmp-{}", uuid::Uuid::new_v4()));
            let tempdir = Utf8PathBuf::try_from(tempdir).map_err(|err| BeaverError::NonUTF8Path(Box::new(err)))?;

            assert!(!tempdir.exists());

            let mut dirb = fs::DirBuilder::new();
            #[cfg(unix)]
            std::os::unix::fs::DirBuilderExt::mode(&mut dirb, 0o700);
            dirb.create(&tempdir).map_err(|err| BeaverError::io(err, "while creating temp directory"))?;

            Ok(tempdir)
        }).map(|v| v.as_path())
    }

    pub fn hooks(&self) -> &PhaseHooks {
        &self.hooks
    }

    // Targets & projects //

    pub fn get_project(&self, id: usize) -> Result<Arc<Project>, BeaverError> {
        self.projects.read()
            .get(id)
            .ok_or(BeaverError::NoProjectWithId(id))
            .map(|v| v.clone())
    }

    pub fn get_current_project(&self) -> Result<Arc<Project>, BeaverError> {
        self.get_project(self.current_project_id.load(Ordering::Relaxed))
    }

    pub fn get_project_by_name(&self, name: &str) -> Result<Arc<Project>, BeaverError> {
        self.projects.read()
            .iter().find(|proj| proj.name == name)
            .cloned()
            .ok_or_else(|| BeaverError::NoProjectNamed(name.to_string()))
    }

    pub fn projects(&self) -> RwLockReadGuard<'_, Vec<Arc<Project>>> {
        self.projects.read()
    }

    pub fn new_project(&self, name: impl Into<Cow<'static, str>>, base_dir: Utf8PathBuf) -> Arc<Project> {
        let name = name.into();
        let build_dir = self.build_dir.join(name.as_ref());
        return self.add_project(|id| Project::new_beaver(id, name, base_dir, build_dir));
    }

    fn add_project(&self, create: impl FnOnce(usize) -> Arc<Project>) -> Arc<Project> {
        let mut guard = self.projects.write();
        let id = guard.len();
        let proj = create(id);
        guard.push(proj.clone());
        if proj.is_mutable() {
            self.set_current_project(id);
        }
        return proj;
    }

    fn try_add_project(&self, create: impl FnOnce(usize) -> crate::Result<Arc<Project>>) -> crate::Result<Arc<Project>> {
        let mut guard = self.projects.write();
        let id = guard.len();
        let proj = create(id)?;
        guard.push(proj.clone());
        if proj.is_mutable() {
            self.set_current_project(id);
        }
        return Ok(proj);
    }

    /// Copy a remote path to the local build directory. Can be used to import cmake projects, etc.
    pub fn get_or_copy_remote_path<'a>(&self, ty: RemoteType, url: Url) -> crate::Result<sync::nonpoison::MappedMutexGuard<'_, Utf8PathBuf>> {
        self.cache().get_or_copy_remote_path(self.temp_dir()?, &self.remote_file_path, ty, url)
    }

    pub fn import_cmake(self: &Arc<Beaver>, name: String, path: Utf8PathBuf, cmake_configure_flags: Vec<String>) -> Arc<Project> {
        self.add_project(import_cmake_project(self.clone(), path, name, self.external_build_files_dir.clone(), cmake_configure_flags))
    }

    pub fn import_meson(self: &Arc<Beaver>, name: Option<Cow<'static, str>>, path: Utf8PathBuf, config_flags: Vec<String>, add_file_deps: Vec<Utf8PathBuf>) -> crate::Result<Arc<Project>> {
        self.try_add_project(import_meson_project(self.clone(), path, name, self.external_build_files_dir.clone(), config_flags, add_file_deps))
    }

    pub fn import_spm(self: &Arc<Beaver>, name: Option<Cow<'static, str>>, path: Utf8PathBuf, build_flags: Vec<String>) -> crate::Result<Arc<Project>> {
        self.try_add_project(import_spm_project(self.clone(), path, name, build_flags))
    }

    pub fn import_cargo(self: &Arc<Beaver>, name: Option<Cow<'static, str>>, path: Utf8PathBuf, flags: Vec<String>) -> crate::Result<Arc<Project>> {
        let target = path.join("target").join(self.optimization_mode().lowercase_name());
        self.try_add_project(import_cargo_project(self.clone(), path, target, name, flags))
    }

    pub fn set_current_project(&self, id: usize) {
        self.current_project_id.store(id, Ordering::SeqCst);
    }

    pub fn get_target(&self, target: &str) -> Result<Arc<Target>, BeaverError> {
        let mut components = target.split(":");
        match (components.next(), components.next(), components.next()) {
            (Some(proj), Some(target), None) => {
                Ok(self.get_project_by_name(proj)?
                    .get_target_by_name(target)?)
            },
            (Some(target), None, None) => {
                let target = self.get_current_project()?
                    .get_target_by_name(target)?;
                Ok(target)
            },
            _ => {
                return Err(BeaverError::EmptyTargetString);
            }
        }
    }

    pub fn add_target(&self, target: Target) -> crate::Result<()> {
        self.get_current_project()?
            .try_as_mutable()?
            .add_target(target);
        Ok(())
    }

    // Commands //

    pub fn add_cmd(&self, name: &str, cmd: Command) {
        self.commands.add(name, cmd);
    }

    pub fn call_cmd(&self, name: &str) -> crate::Result<()> {
        self.commands.call(name)
    }

    pub fn available_cmds(&self) -> impl Iterator<Item = String> {
        self.commands.available()
    }

    pub fn default_cmd(&self) -> Option<String> {
        self.available_cmds().next()
    }

    // Build / run //

    pub fn ninja_file(&self) -> Utf8PathBuf {
        self.build_dir.join("build.ninja")
    }

    /// Run a target (if it is executable)
    pub fn run<AS: AsRef<OsStr>>(&self, target: Arc<Target>, args: impl Iterator<Item = AS>) -> crate::Result<()> {
        self.run_at(target, &self.base_dir, args)
    }

    pub fn run_at<AS: AsRef<OsStr>>(&self, target: Arc<Target>, base_dir: &Utf8Path, args: impl Iterator<Item = AS>) -> crate::Result<()> {
        self.hooks().run(Phase::Pre, PhaseStep::Run)?;

        self.build(&[target.clone()])?;

        if !target.artifacts().contains(&ArtifactType::Executable(ExecutableArtifactType::Executable)) {
            return Err(BeaverError::TargetNotExecutable(target.name().to_string()))
        }

        let Some(exe) = target.artifact_path(ArtifactType::Executable(ExecutableArtifactType::Executable)) else {
            return Err(BeaverError::TargetNotExecutable(target.name.to_string()));
        };

        trace!("Running {}", exe);

        let mut cmd = std::process::Command::new(&exe);
        let cmd = cmd
            .current_dir(base_dir)
            .args(args);
        info!("{:?}", cmd);
        let mut proc = cmd
            .spawn()
            .map_err(|err| BeaverError::io(err, "while starting target executable"))?;

        let stat = proc.wait().map_err(|err| BeaverError::io(err, "while running target"))?;
        if !stat.success() {
            return Err(BeaverError::ProcessNonZeroExitStatus {
                status: stat,
                process: Cow::Owned(exe.to_string()),
                error: None
            })
        }

        self.hooks().run(Phase::Post, PhaseStep::Run)?;

        Ok(())
    }

    // Finalization & closure //

    /// Finalize beaver configuration. After this call, no other config
    /// changes should occur.
    pub fn finalize(&self) -> crate::Result<()> {
        self.write_ninja_file()
    }

    /// Should be called to stop beaver after everything has ran.
    /// Can be skipped on error.
    pub fn close(self) -> crate::Result<()> {
        self.cache.save()?;
        if let Some(tmpdir) = self.temp_dir.get() {
            std::fs::remove_dir_all(tmpdir).map_err(|err| BeaverError::io(err, "while removing tempdir"))?;
        }
        Ok(())
    }
}
