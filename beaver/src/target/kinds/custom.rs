use std::collections::{HashMap, HashSet};
use std::fs;
use std::sync::Arc;
use std::sync::nonpoison::Mutex;

use boar::{Boa, BoaVec, BoasStr};
use camino::Utf8Path;
use itertools::Itertools;
use url::Url;
use utils::sync::OnceTake;

use crate::BeaverError;
use crate::backend::ninja::BuildStmt;
use crate::backend::{ninja, rules};
use crate::project::Project;
use crate::target::flag_writer::{FlagWriter, VecFlagWriter};
use crate::target::{self, Dependency, Target, TargetArtifactData, TargetDetail, TargetType};
use crate::target::params::{ArtifactType, CStd, CxxStd, Language, Version};

// CUSTOM TARGET //
impl Target {
    pub fn new_custom(
        project: &Project,

        target_type: TargetType,

        name: BoasStr<'static>,
        version: Option<Version>,
        description: Option<String>,
        homepage: Option<Url>,
        license: Option<Vec<String>>,

        language: Option<Language>,
        cflags: Vec<String>,
        linker_flags: Vec<String>,
        inputs: BoaVec<'static, BoasStr<'static>>,
        artifacts: Vec<(ArtifactType, String)>,
        extra_outputs: Vec<String>,
        dependencies: Vec<Dependency>,
        min_c_std: Option<CStd>,
        min_cxx_std: Option<CxxStd>,

        build_fn: impl Fn(&[String], &[String], &Utf8Path, &Utf8Path) -> Result<(), Box<dyn std::error::Error + Send + Sync + 'static>> + Send + Sync + 'static
    ) -> crate::Result<Target> {
        let project_name = &project.name;
        let projid = project.id();
        let ninja_name = Arc::new(format!("{}:{}", project_name, name));
        let ninja_name_cloned = ninja_name.clone();

        // This will contain all the cflags/linker flags that are declared by this target,
        // and by its dependencies, after the ninja file has been built.
        let dep_cflags = Arc::new(Mutex::new(VecFlagWriter::new()));
        let dep_linker_flags = Arc::new(Mutex::new(VecFlagWriter::new()));

        {
            dep_cflags.lock().extend(cflags.iter());
            dep_linker_flags.lock().extend(linker_flags.iter());
        }

        let base_dir = project.base_dir.clone();
        let build_dir = project.build_dir().join(name.as_ref());
        if !build_dir.exists() {
            fs::create_dir_all(&build_dir)
                .map_err(|err| BeaverError::io(err, format!("while creating build directory for {}", name)))?;
        }
        let build_dir2 = build_dir.clone();
        let callback_cflags = dep_cflags.clone();
        let callback_lflags = dep_linker_flags.clone();
        let socket_callback = Box::new(move || {
            let cflags = callback_cflags.lock();
            let linker_flags = callback_lflags.lock();
            build_fn(cflags.as_slice(), linker_flags.as_slice(), &base_dir, &build_dir2)
        });

        let artifacts = artifacts.into_iter().map(|(a, file)| (a, build_dir.join(file))).collect_vec();
        let artifacts_map = HashMap::from_iter(artifacts.iter().map(|(artifact, path)| (*artifact, TargetArtifactData {
            ninja_name: ninja_name.clone(),
            path: path.clone(),
        })));

        Ok(Target {
            id: None,
            projid,
            name,
            description,
            version,
            dependencies,
            homepage,
            license,
            language,
            detail: match target_type {
                TargetType::Library => TargetDetail::Library(target::Library {
                    cflags: Box::new(cflags.clone()),
                    linker_flags: Box::new(linker_flags.clone()),
                    min_cstd: min_c_std,
                    min_cxxstd: min_cxx_std,
                    generates_header: true
                }),
                TargetType::Executable => TargetDetail::Executable(target::Executable {})
            },
            artifacts: artifacts_map,
            ninja_fragment: OnceTake::new(Box::new(move |_bvr, this, _project_base_dir| {
                let mut deps = HashSet::new();
                this.collect_dependencies(&mut deps)?;

                // let mut cflags = VecFlagWriter::new();
                // let mut linker_flags = VecFlagWriter::new();
                let mut artifact_implicit_dependencies = Vec::new();
                let mut object_implicit_dependencies = Vec::new();
                let mut artifact_input_files = Vec::new();

                for dep in deps {
                    let mut min_cstd = None;
                    let mut min_cxxstd = None;
                    let mut language = None;
                    dep.link_against_flags(
                        &mut *dep_cflags.clone().lock(),
                        &mut *dep_linker_flags.clone().lock(),
                        &mut artifact_implicit_dependencies,
                        &mut object_implicit_dependencies,
                        &mut artifact_input_files,
                        &mut min_cstd,
                        &mut min_cxxstd,
                        &mut language
                    )?;
                }
                let mut implicit_dep = artifact_implicit_dependencies;
                implicit_dep.append(&mut object_implicit_dependencies);

                let outputs: BoaVec<BoasStr> = Boa::Arc(Arc::new(artifacts.iter()
                    .map(|(_, p)| p.to_string().into())
                    .chain(extra_outputs.into_iter().map(|s| s.into()))
                    .collect::<Vec<_>>()));

                Ok(ninja::Fragment {
                    rules: vec![Boa::Borrowed(rules::CALLBACK.get())].into(),
                    builds: vec![
                        BuildStmt {
                            outputs: outputs.clone(),
                            implicit_outputs: Boa::Borrowed(&[]),
                            rule: "callback".into(),
                            inputs: inputs.clone(),
                            implicit: implicit_dep.into(),
                            order_only: &[],
                            vars: vec![("name".into(), this.name.clone())].into()
                        },
                        BuildStmt::phony(ninja_name_cloned.into(), outputs)
                    ].into(),
                })
            })),
            ninja_name,
            build_dir: Some(build_dir),
            socket_callback: Some(socket_callback),
        })
    }
}
