use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::sync::Arc;

use boar::BoasStr;
use camino::{Utf8Path, Utf8PathBuf};
use itertools::Itertools;
use url::Url;
use utils::sync::OnceTake;

use crate::backend::ninja;
use crate::target::flag_writer::FlagWriter;
use crate::target::{Dependency, DependencyResolved, Executable, Library};
use crate::{Beaver, BeaverError};
use crate::target::params::{ArtifactType, Language, LibraryArtifactType, Version};

pub type FragmentFn = Box<dyn for<'a> FnOnce(&Beaver, &'a Target, &Utf8Path) -> crate::Result<ninja::Fragment<'a>> + Send>;

#[derive(Debug)]
pub struct TargetArtifactData {
    pub(crate) ninja_name: Arc<String>,
    pub(crate) path: Utf8PathBuf
}

pub type SocketCallback = Box<dyn Fn() -> Result<(), Box<dyn std::error::Error + Send + Sync>> + Send + Sync + 'static>;

pub struct Target {
    pub(crate) id: Option<usize>,
    pub(crate) projid: usize,
    pub(crate) name: BoasStr<'static>,
    pub(crate) version: Option<Version>,
    pub(crate) description: Option<String>,
    pub(crate) homepage: Option<Url>,
    pub(crate) license: Option<Vec<String>>,
    pub(crate) language: Option<Language>,
    pub(crate) detail: TargetDetail,
    pub(crate) artifacts: HashMap<ArtifactType, TargetArtifactData>,
    pub(crate) dependencies: Vec<Dependency>,
    pub(crate) ninja_fragment: OnceTake<FragmentFn>,
    pub(crate) ninja_name: Arc<String>,
    // pub(crate) artifact_dir: Utf8PathBuf,
    pub(crate) build_dir: Option<Utf8PathBuf>,
    pub(crate) socket_callback: Option<SocketCallback>,
}

impl Target {
    pub fn id(&self) -> usize {
        self.id.unwrap()
    }

    pub fn projid(&self) -> usize {
        self.projid
    }

    pub fn name(&self) -> &BoasStr<'static> {
        &self.name
    }

    pub fn direct_dependencies(&self) -> &[Dependency] {
        &self.dependencies
    }

    pub fn detail(&self) -> &TargetDetail {
        &self.detail
    }

    pub fn language(&self) -> Option<Language> {
        self.language
    }

    pub fn version(&self) -> Option<&Version> {
        self.version.as_ref()
    }

    pub fn description(&self) -> Option<&str> {
        self.description.as_ref().map(|s| s.as_str())
    }

    pub fn homepage(&self) -> Option<&Url> {
        self.homepage.as_ref()
    }

    pub fn license(&self) -> Option<&[String]> {
        self.license.as_ref().map(|l| l.as_slice())
    }

    pub fn requires_unix_socket(&self) -> bool {
        self.socket_callback.is_some()
    }

    pub fn call_callback(&self) -> crate::Result<()> {
        let Some(cb) = &self.socket_callback else {
            panic!("No callback defined for {} (bug)", self.name);
        };

        cb().map_err(|err| BeaverError::SocketCallbackError(self.name.to_string(), err))
    }
}

impl Target {
    pub fn as_lib(&self) -> Result<&Library, BeaverError> {
        match &self.detail {
            TargetDetail::Library(lib) => Ok(lib),
            TargetDetail::Executable(_) => Err(BeaverError::ExpectedLibrary("executable")),
        }
    }

    pub fn collect_dependencies<'a>(&'a self, out_deps: &mut HashSet<&'a DependencyResolved>) -> crate::Result<()> {
        for dependency in &self.dependencies {
            let dep = dependency.resolved()?;
            out_deps.insert(dep);
        }
        Ok(())
    }

    pub fn artifacts(&self) -> impl Iterator<Item = ArtifactType> {
        self.artifacts.keys().cloned()
        // match &self.detail {
        //     TargetDetail::Library(lib) => Box::new(lib.artifacts.iter().map(|v| ArtifactType::Library(*v))),
        //     TargetDetail::Executable(exe) => Box::new(exe.artifacts.iter().map(|v| ArtifactType::Executable(*v))),
        // }
    }

    pub fn artifacts_and_paths<'a>(&'a self) -> impl Iterator<Item = (ArtifactType, &'a Utf8Path)> {
        self.artifacts.iter()
            .map(|(a, d)| (a.clone(), d.path.as_path()))
    }
}

// Library methods
impl Target {
    /// Flags to links against this library.
    /// Does not contain the general linker flags or dependencies.
    pub(crate) fn link_against_flags(&self,
        artifact: LibraryArtifactType,
        linker_flags: &mut impl FlagWriter,
        // the artifact of the dependant should have these as implicit dependencies
        add_artifact_implicit_dependencies: &mut Vec<BoasStr<'_>>,
        add_input_files: &mut Vec<BoasStr<'_>>,
        add_object_implicit_dependencies: &mut Vec<BoasStr<'_>>,
    ) -> crate::Result<()> {
        let lib = match &self.detail {
            TargetDetail::Library(lib) => lib,
            TargetDetail::Executable(_) => return Err(BeaverError::NotALibrary { target: self.name.clone(), qualified_name: self.ninja_name.to_string() })
        };

        let Some(data) = self.artifacts.iter()
            .find(|(a, _)| **a == ArtifactType::Library(artifact))
            .map(|(_, d)| d)
        else {
            return Err(BeaverError::TargetDoesNotHaveArtifact{
                got: ArtifactType::Library(artifact),
                target: self.name.to_string()
            });
        };

        if lib.generates_header {
            add_object_implicit_dependencies.push(BoasStr::Arc(self.ninja_name.clone()))
        }

        // let outdir = self.artifact_dir();
        // let outfile = outdir.join(artifact.file_name(&self.name)?);
        let outfile = &data.path;
        let outdir = outfile.parent().unwrap();

        use crate::target::params::LibraryArtifactType::*;
        match artifact {
            Dynlib => {
                linker_flags.write_flag(outfile.as_str());
                // linker_flags.write_flag(format!("-L{}", outdir));
                // linker_flags.write_flag(format!("-l{}", self.lib_name()));
                add_artifact_implicit_dependencies.push(outfile.to_string().into());
            },
            Staticlib => {
                // TODO: thin libraries -> allow to link to staticlibrary, but don't incorporate
                // its objects into the library (linked separately)
                add_input_files.push(outfile.to_string().into());
            },
            Framework => {
                linker_flags.write_flag(format!("-F{}", outdir));
                linker_flags.write_flag("-framework");
                linker_flags.write_flag(&self.name);
                add_artifact_implicit_dependencies.push(outfile.to_string().into());
            }
            _ => todo!()
        }

        Ok(())
    }

    // /// The directory in which the artifacts are stored
    // pub fn artifact_dir(&self) -> &Utf8Path {
    //     // Stored bc reused multiple times
    //     &self.artifact_dir
    // }

    // Only used once
    pub(crate) fn default_object_dir(&self) -> Utf8PathBuf {
        self.build_dir.as_ref().unwrap().join("objects")
    }

    pub(crate) fn artifact_ninja_name(&self, artifact: ArtifactType) -> Option<Arc<String>> {
        self.artifacts.iter()
            .find(|(a, _)| **a == artifact)
            .map(|(_, d)| d.ninja_name.clone())
    }

    pub fn artifact_path(&self, artifact: ArtifactType) -> Option<&Utf8Path> {
        self.artifacts.iter()
            .find(|(a, _)| **a == artifact)
            .map(|(_, d)| d.path.as_path())
    }

    pub(crate) fn default_artifact(&self) -> Option<ArtifactType> {
        self.artifacts
            .keys()
            .sorted_by_key(|a| a.rank())
            .find(|a| a.is_linkable() || a.is_executable())
            .cloned()
    }
}

impl PartialEq for Target {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.projid == other.projid
            && self.id != None
    }
}

impl Eq for Target {}

impl Hash for Target {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.id.unwrap().hash(state);
        self.projid.hash(state);
    }
}

#[derive(Debug)]
pub enum TargetDetail {
    Library(Library),
    Executable(Executable),
}

impl TargetDetail {
    pub fn is_lib(&self) -> bool {
        match self {
            TargetDetail::Library(_) => true,
            TargetDetail::Executable(_) => false,
        }
    }

    pub fn is_exe(&self) -> bool {
        match self {
            TargetDetail::Library(_) => false,
            TargetDetail::Executable(_) => true,
        }
    }
}

impl std::fmt::Debug for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Target")
            .field("id", &self.id)
            .field("projid", &self.projid)
            .field("name", &self.name)
            .field("version", &self.version)
            .field("description", &self.description)
            .field("homepage", &self.homepage)
            .field("license", &self.license)
            .field("language", &self.language)
            .field("detail", &self.detail)
            .field("artifacts", &self.artifacts)
            .field("dependencies", &self.dependencies)
            .field("ninja_name", &self.ninja_name)
            .field("build_dir", &self.build_dir)
            .finish()
    }
}

#[derive(Debug)]
pub enum TargetType {
    Library,
    Executable
}

pub(crate) fn check_language(
    expected: &[Language],
    got: &Language,
    target: impl ToString,
    project: &Cow<'static, str>,
    target_type: &'static str
) -> crate::Result<()> {
    if !expected.contains(got) {
        Err(BeaverError::InvalidLanguageForTarget {
            got: *got,
            target: target.to_string(),
            project: project.clone(),
            target_type
        })
    } else {
        Ok(())
    }
}
