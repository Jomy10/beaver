use std::borrow::Cow;
use std::io;
use std::process::ExitStatus;
use std::sync::Arc;

use boar::BoasStr;
use camino::Utf8PathBuf;
use target_lexicon::OperatingSystem;
use url::Url;
use utils::path::BoxIntoUtf8PathError;

use crate::phase_hook::Phase;
use crate::target::params::{ArtifactType, Language, LibraryArtifactType};

#[derive(Debug, thiserror::Error)]
pub enum BeaverError {
    #[error("IO Error{}: {}", .1.as_ref().map(|msg| format!(" {msg}")).unwrap_or("".to_string()), .0)]
    Io(io::Error, Option<Cow<'static, str>>),

    #[error("Process {} exited with non-zero exit code {}{}", .process, .status, match .error { None => "".to_string(), Some(err) => format!(": {err}") })]
    ProcessNonZeroExitStatus {
        process: Cow<'static, str>,
        status: ExitStatus,
        error: Option<String>,
    },

    // Access
    #[error("No project with id {0}")]
    NoProjectWithId(usize),
    #[error("No target with id {0} in project {1}")]
    NoTargetWithId(usize, Cow<'static, str>),
    #[error("No project named {0}")]
    NoProjectNamed(String),
    #[error("No target named {target} in project {project}")]
    NoTargetNamed {
        target: String,
        project: Cow<'static, str>
    },
    #[error("Cannot convert empty string to target")]
    EmptyTargetString,
    #[error("Project {0} is not owned by beaver and cannot be mutated")]
    ProjectNotMutable(Cow<'static, str>),

    // Target checks
    #[error("Target {target} ({qualified_name}) is not a library and cannot be linked against")]
    NotALibrary {
        target: BoasStr<'static>,
        qualified_name: String
    },
    #[error("Invalid language {got:?} for {target_type} target {target} in project {project}")]
    InvalidLanguageForTarget {
        got: Language,
        target: String,
        project: Cow<'static, str>,
        target_type: &'static str
    },
    #[error("Target {target} does not have an artifact {got}")]
    TargetDoesNotHaveArtifact {
        got: ArtifactType,
        target: String,
    },
    #[error("Cannot create artifact {0} for target of language {1:?}")]
    InvalidArtifactForLanguage(ArtifactType, Language),

    // Artifact
    #[error("Invalid library artifact type {0}")]
    InvalidLibraryArtifactType(String),
    #[error("Invalid executable artifact type {0}")]
    InvalidExecutableArtifactType(String),
    #[error("Invalid artifact type {0}")]
    InvalidArtifactType(String),

    #[error("Target {0} is not executable")]
    TargetNotExecutable(String),

    // Language
    #[error("Invalid language {0}")]
    InvalidLanguage(String),

    // CMake
    #[error("Failed to read CMake reply: {0}")]
    CMakeReplyError(#[from] cmake_file_api::reply::ReaderError),
    #[error("Missing CMake configuration {0}")]
    CMakeMissingConfig(&'static str),
    #[error("CMake returned malformed command flags: {0}")]
    CMakeMalformedFlags(String),
    #[error("Failed to configure CMake at {0}:\n{1}")]
    CMakeConfigureFailed(Utf8PathBuf, String),
    #[error("Project {expected_proj} not found in {source_path}. Available projects are {}", available_projs.join(", "))]
    CMakeProjectNotFound {
        source_path: Utf8PathBuf,
        expected_proj: String,
        available_projs: Vec<String>
    },
    #[error("Failed to parse CMake linker flags {0}")]
    CMakeCommandFragmentsShlexFailed(String),

    // Mutable project
    #[error("Homepage for project {0} is already set")]
    HomepageAlreadySet(Cow<'static, str>),

    // Meson
    #[error("Failed to configure meson project at {0}: {1}")]
    MesonConfigureFailed(Utf8PathBuf, String),
    #[error("Failed to parse Meson files: {0}")]
    MesonParse(serde_json::Error),
    #[error("Failed to parse pkg-config for target {0}: {1}")]
    MesonPkgConfigFailed(String, pkgconfig_parser::Error),
    #[error("Failed to split {0} pkg-config of Meson target {1} ({2})")]
    MesonPkgConfigShlexFailed(&'static str, String, String),

    // SPM
    #[error("Package.swift not found at {0}")]
    NotASwiftPackagePath(Utf8PathBuf),
    #[error("Failed to parse swift manifest: {0}")]
    SPMManifestParseError(#[from] spm_manifest::Error),

    // Cargo
    #[error("When importing a cargo workspace, the member needs to be specified")]
    CargoWorkspaceMemberNotSpecified,
    #[error("No member named {} found in cargo workspace. Valid member names are: {}", .0, .1.join(", "))]
    CargoWorkspaceNoMember(Cow<'static, str>, Vec<String>),
    #[error("Failed to parse cargo manifest: {0}")]
    CargoManifestParseError(#[from] cargo_manifest::Error),

    // Version
    #[error(transparent)]
    InvalidSemver(#[from] semver::Error),

    // Dependency
    #[error("Exepcted a library; cannot link against {0}")]
    ExpectedLibrary(&'static str),
    #[error("{0} is not a valid dependency format")]
    MangledDependencyString(String),
    #[error("Dependency already resolved")]
    DependencyAlreadyResolved,
    #[error("Cannot convert empty string to dependency")]
    EmptyDependencyString,
    #[error("Cannot set artifact for dependency {0}, because it already has an artifact set ({1})")]
    DependencyAlreadyHasArtifact(String, LibraryArtifactType),
    #[error("Cannot set artifact for dependency of type {0}")]
    DependencyArtifactCannotBeSet(&'static str),
    #[error("Pkg-config dependencies do not support artifact {0}")]
    PkgConfigArtifactNotSupported(LibraryArtifactType),
    #[error("Could not find {0} with pkg-config")]
    PkgConfigNotFound(String),
    #[error("Pkg-config failed for {0}")]
    PkgConfigFailed(String),
    #[error("Invalid pkg-config option {0}")]
    InvalidPkgConfigOption(String),
    #[error("Pkg-config returned malformed arguments: {0}")]
    PkgConfigMalformed(String),
    #[error("Target {0} has no artifacts that can be linked against")]
    NoArtifactsInTarget(String),

    // Path
    #[error("{0}")]
    NonUTF8Path(BoxIntoUtf8PathError),
    #[error("{}{} is not a symlink", .0, if let Some(v) = .1 { format!("{v}: ") } else { "".to_string() })]
    NotASymlink(Utf8PathBuf, Option<String>),

    // Triple
    #[error("Unknon target os {0}")]
    UnknownTargetOS(OperatingSystem),
    #[error("Target OS ({0}) doesn't support dynamic libraries")]
    TargetOSDoesntSupportDynamicLibraries(OperatingSystem),

    // OptimizationMode
    #[error("Invalid optimization mode {0}")]
    InvalidOptimizationMode(String),

    // Phase
    #[error("Invalid phase step {0}")]
    InvalidPhaseStep(String),

    // Glob
    #[error("Error parsing globs: {0}")]
    GlobTreeParseError(#[from] globtree::ParseError),

    // Cache
    #[error("Couldn't serialize/deserialize cache: {0}")]
    CacheSerdeError(#[from] postcard::Error),

    // Cache -> probe
    #[error("Couldn't detect C++ stdlib: {0}")]
    CouldntDetectCxxStdLib(Cow<'static, str>),
    #[error("Couldn't detect cc version: {0}")]
    CouldntDetectCCVersion(Cow<'static, str>),
    #[error("Couldn't set variable {0}: {1}")]
    VarCacheResult(String, Box<dyn std::error::Error + Send + Sync + 'static>),

    // Commands
    #[error("No command called {0}")]
    NoCommand(String),
    #[error("Cannot call command twice (calling {0})")]
    CommandAlreadyCalled(String),
    #[error("Error executing command {0}: {1}")]
    CommandError(String, Box<dyn std::error::Error + Send + Sync>),

    // Remote files
    #[error("Checksum verification failed for {0}")]
    ChecksumFailed(String),
    #[error("Couldn't fetch {0}: {1}")]
    RemoteFileRequestFailed(Url, ureq::Error),
    #[error("{0} failed with status {1}: {2}")]
    RemoteFileFailedStatus(Url, ureq::http::StatusCode, String),
    #[error("Failed to decode hex: {0}")]
    HexDecodeFailed(#[from] hex::FromHexError),
    #[error("Failed to uncompress downloaded file: {0}")]
    UncompressFailed(#[from] compress_tools::Error),
    #[error("Git clone failed: {0}")]
    GitCloneFailed(#[from] git2::Error),

    // PhaseHooks
    #[error("Error while running {0} hook: {1}")]
    HookError(Phase, Box<dyn std::error::Error + Send + Sync>),

    // Custom target
    #[error("Error building custom target {0}: {1}")]
    SocketCallbackError(String, Box<dyn std::error::Error + Send + Sync>),

    #[error(transparent)]
    Arc(#[from] Arc<BeaverError>),

    #[error("Cannot clone beaver error")]
    TryCloneError,
    #[error(transparent)]
    FmtErro(#[from] std::fmt::Error)
}

impl BeaverError {
    pub fn io(err: io::Error, ctx: impl Into<Cow<'static, str>>) -> Self {
        BeaverError::Io(err, Some(ctx.into()))
    }

    pub fn try_clone(&self) -> crate::Result<Self> {
        match self {
            Self::Arc(v) => Ok(Self::Arc(v.clone())),
            _ => Err(BeaverError::TryCloneError)
        }
    }
}

impl From<BoxIntoUtf8PathError> for BeaverError {
    fn from(value: BoxIntoUtf8PathError) -> Self {
        BeaverError::NonUTF8Path(value)
    }
}

pub type Result<Success> = std::result::Result<Success, BeaverError>;
