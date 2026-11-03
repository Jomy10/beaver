use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use target_lexicon::Triple;
use url::Url;

use crate::backend::{rules, BackendBuilder, BackendBuilderScope, BuildStep};
use crate::target::c::CLangStd;
use crate::target::{ArtifactType, Dependency, Language, LibraryArtifactType, Version};
use crate::traits::{self, TargetType};
use crate::{Beaver, BeaverError};

#[derive(Debug)]
pub struct Library {
    project_id: Option<usize>,
    id: Option<usize>,

    cmake_id: String,
    name: String,
    language: Language,
    pub(crate) artifact: LibraryArtifactType,
    artifact_path: PathBuf,
    linker_flags: Vec<String>,
    cflags: Vec<String>,
    dependencies: Vec<Dependency>,
    min_std: Option<CLangStd>
}

impl Library {
    pub fn new(
        cmake_id: String,
        name: String,
        language: Language,
        artifact: LibraryArtifactType,
        artifact_path: PathBuf,
        cflags: Vec<String>,
        linker_flags: Vec<String>,
        dependencies: Vec<Dependency>,
        min_std: Option<CLangStd>
    ) -> Self {
        Self {
            project_id: None,
            id: None,
            cmake_id,
            name,
            language,
            artifact,
            artifact_path,
            cflags,
            linker_flags,
            dependencies,
            min_std
        }
    }
}

impl Library {
    pub fn cmake_id(&self) -> &str {
        &self.cmake_id
    }
}

impl traits::Target for Library {
    fn target_kind(&self) -> traits::TargetKind {
        traits::TargetKind::CMake
    }

    fn name(&self) ->  &str {
        &self.name
    }

    fn description(&self) -> Option<&str> {
        None
    }

    fn homepage(&self) -> Option<&Url> {
        None
    }

    fn version(&self) -> Option<&Version> {
        None
    }

    fn license(&self) -> Option<&str> {
        None
    }

    fn language(&self) -> Language {
        self.language
    }

    fn id(&self) -> Option<usize> {
        self.id
    }

    fn set_id(&mut self, new_id: usize) {
        self.id = Some(new_id);
    }

    fn project_id(&self) -> Option<usize> {
        self.project_id
    }

    fn set_project_id(&mut self, new_id: usize) {
        self.project_id = Some(new_id);
    }

    fn artifacts(&self) -> Vec<ArtifactType> {
        vec![ArtifactType::Library(self.artifact)]
    }

    fn dependencies(&self) -> crate::Result<Cow<'_, [Dependency]>> {
        Ok(Cow::Borrowed(&self.dependencies))
    }

    fn r#type(&self) -> TargetType {
        TargetType::Library
    }

    fn artifact_file(&self, _project_build_dir: &Path, _artifact: ArtifactType, _triple: &Triple) -> crate::Result<PathBuf> {
        Ok(self.artifact_path.clone())
    }

    fn register<Builder: BackendBuilder<'static>>(
        &self,
        project_name: &str,
        project_base_dir: &Path,
        project_build_dir: &Path,
        triple: &Triple,
        builder: Arc<RwLock<Builder>>,
        scope: &mut Builder::Scope,
        context: &Arc<Beaver>
    ) -> crate::Result<String> {
        _ = context;
        _ = project_base_dir;

        let mut guard = builder.write()
            .map_err(|err| BeaverError::BackendLockError(err.to_string()))?;
        guard.add_rule_if_not_exists(&rules::NINJA);

        // let mut scope = guard.new_scope();
        drop(guard);

        #[cfg(debug_assertions)] {
            scope.add_comment(&format!("{}:{}", &self.name, self.artifact))?;
        }

        let Some(project_build_dir_str) = project_build_dir.as_os_str().to_str() else {
            return Err(BeaverError::NonUTF8OsStr(project_build_dir.as_os_str().to_os_string()));
        };

        let target_cmd_name = format!("{}$:{}", project_name, &self.name);

        scope.add_step(&BuildStep::Cmd {
            rule: &rules::NINJA,
            name: &target_cmd_name,
            dependencies: &[],
            options: &[
                ("ninjaBaseDir", project_build_dir_str),
                ("ninjaFile", "build.ninja"),
                ("targets", &self.name)
            ]
        })?;

        let target_cmd = format!("{}$:{}", &target_cmd_name, self.artifact);
        scope.add_step(&BuildStep::Phony {
            name: &target_cmd,
            args: &[&target_cmd_name],
            dependencies: &[]
        })?;

        let artifact_file = self.artifact_file(project_build_dir, ArtifactType::Library(self.artifact), triple)?;
        let artifact_file = crate::path::path_to_str(&artifact_file)?;
        scope.add_step(&BuildStep::Phony {
            name: artifact_file,
            args: &[&target_cmd_name],
            dependencies: &[],
        })?;

        Ok(target_cmd_name)
    }

    /// Debug attributes to print when using `--debug`
    fn debug_attributes(&self) -> Vec<(&'static str,String)> {
        vec![]
    }

    fn add_cflags(&mut self, _cflags: &[String]) -> crate::Result<()> {
        unimplemented!()
    }

    fn add_linker_flags(&mut self, _linker_flags: &[String]) -> crate::Result<()> {
        unimplemented!()
    }
}

impl traits::Library for Library {
    fn library_artifacts(&self) -> Vec<LibraryArtifactType> {
        vec![self.artifact]
    }

    fn public_cflags(&self, _project_base_dir: &Path, _project_build_dir: &Path, collect_into: &mut Vec<String>, _: &mut Vec<PathBuf>) -> crate::Result<()> {
        collect_into.extend(self.cflags.iter().cloned());
        Ok(())
    }

    fn additional_linker_flags(&self, _: &Path, _: &Triple, out: &mut Vec<String>) -> crate::Result<()> {
        out.extend(self.linker_flags.iter().cloned());
        Ok(())
    }

    fn artifact_output_dir(&self, _project_build_dir: &Path, _triple: &Triple) -> PathBuf {
        self.artifact_path.parent().unwrap().to_path_buf()
    }

    fn min_cstd(&self) -> Option<crate::target::c::CStd> {
        match self.min_std {
            Some(CLangStd::CStd(std)) => Some(std),
            _ => None
        }
    }

    fn min_cxxstd(&self) -> Option<crate::target::c::CxxStd> {
        match self.min_std {
            Some(CLangStd::CxxStd(std)) => Some(std),
            _ => None
        }
    }
}
