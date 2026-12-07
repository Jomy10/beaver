use std::borrow::Cow;
use std::collections::HashMap;
use std::fs;
use std::process::Command;
use std::sync::{Arc, Weak};

use boar::BoasStr;
use camino::Utf8PathBuf;
use itertools::Itertools;
use log::{info, warn};
use utils::sync::OnceTake;

use crate::backend::{ninja, rules};
use crate::platform::{dynlib_extension_for_os, executable_extension_for_os, staticlib_extension_for_os};
use crate::target::flag_writer::{FlagWriter, StringFlagWriter};
use crate::target::params::{ArtifactType, ExecutableArtifactType, Language, LibraryArtifactType};
use crate::tools::target_triple;
use crate::{Beaver, BeaverError, tools};
use crate::lazy::Lazy;
use crate::project::traits::ProjectDetail;
use crate::target::{Executable, Library, Target, TargetArtifactData, TargetDetail};

pub struct SwiftPackageManagerProject {
    parent: Weak<super::Project>,
    targets: Lazy<Vec<Arc<Target>>>,
}

impl super::Project {
    pub fn new_spm(
        id: usize, name: Cow<'static, str>,
        base_dir: Utf8PathBuf, build_dir: Utf8PathBuf,
        init_targets: impl FnOnce(&super::Project) -> crate::Result<Vec<Arc<Target>>> + 'static
    ) -> Arc<Self> {
        Self::new(id, name, base_dir, build_dir, |proj| SwiftPackageManagerProject::new(proj, init_targets))
    }
}

impl SwiftPackageManagerProject {
    fn new(parent: Weak<super::Project>, init_targets: impl FnOnce(&super::Project) -> crate::Result<Vec<Arc<Target>>> + 'static) -> Box<dyn ProjectDetail + Send + Sync> {
        let parent2 = parent.clone();
        Box::new(Self {
            parent,
            targets: Lazy::new(move || init_targets(&parent2.upgrade().unwrap()))
        })
    }
}

impl ProjectDetail for SwiftPackageManagerProject {
    fn parent(&self) -> &crate::project::Project {
        unsafe { &*self.parent.as_ptr() }
    }

    fn targets<'a>(&'a self) -> crate::Result<Box<dyn std::ops::Deref<Target = Vec<Arc<Target>>> + 'a>> {
        self.targets.get().map(|v| Box::new(v) as _)
    }

    fn as_mutable(&self) -> Option<Box<&dyn super::traits::MutableProjectDetail>> {
        None
    }
}

pub(crate) fn import_spm_project(
    bvr: Arc<Beaver>,
    source_path: Utf8PathBuf,
    // optionally overwrit the name
    name: Option<Cow<'static, str>>,
    build_flags: Vec<String>,
) -> impl FnOnce(usize) -> crate::Result<Arc<super::Project>> {
    let build_dir = source_path
        .join(".build")
        .join("out")
        .join("Products")
        .join(bvr.optimization_mode().pascal_case_name());

    move |id| {
        let manifest_path = source_path.join("Package.swift");
        if !manifest_path.exists() {
            return Err(BeaverError::NotASwiftPackagePath(manifest_path));
        }

        let cache_dir = build_dir.join("cache");
        if !cache_dir.exists() { fs::create_dir_all(&cache_dir).map_err(|err| BeaverError::io(err, "while creating swift cache dir"))? }
        let json_path = cache_dir.join("manifest.json");

        let remake_json = bvr.cache().external_build_files_changed(&build_dir)? || !json_path.exists();

        let json = if remake_json {
            let mut cmd = Command::new(tools::SWIFT.get().as_path());
            cmd
                .args(&["package", "dump-package"])
                .current_dir(&source_path);

            info!("{:?}", cmd);

            let output = cmd
                .output()
                .map_err(|err| BeaverError::io(err, "while dumping swift package"))?;

            if !output.status.success() {
                return Err(BeaverError::ProcessNonZeroExitStatus { process: "swift".into(), status: output.status, error: Some(String::from_utf8(output.stderr).unwrap()) })
            }

            let str = String::from_utf8(output.stdout).unwrap();
            fs::write(json_path, &str)
                .map_err(|err| BeaverError::io(err, "while writing json package dump to cache"))?;

            bvr.cache().insert_or_set_external_build_files(build_dir.clone(), std::iter::once(manifest_path))?;

            str
        } else {
            fs::read_to_string(&json_path)
                .map_err(|err| BeaverError::io(err, format!("while reading cached swift package dump file at {}", json_path)))?
        };

        let manifest = spm_manifest::Manifest::parse(&json)?;
        let proj_name = manifest.name;

        let build_dir2 = build_dir.clone();

        Ok(super::Project::new_spm(
            id, name.unwrap_or(proj_name.into()),
            source_path, build_dir,
            move |proj| -> crate::Result<Vec<Arc<Target>>> {
                manifest.products.into_iter()
                    .map(|product| {
                        let a = match product.r#type {
                            spm_manifest::ProductType::Library(library_type) => {
                                let a = match library_type {
                                    spm_manifest::LibraryType::Static => Some((
                                        ArtifactType::Library(LibraryArtifactType::Staticlib),
                                        build_dir2.join(format!("lib{}.{}", product.name,
                                            staticlib_extension_for_os(&target_triple().operating_system)?
                                        )),
                                    )),
                                    spm_manifest::LibraryType::Dynamic => Some((
                                        ArtifactType::Library(LibraryArtifactType::Dynlib),
                                        build_dir2.join(format!("lib{}.{}", product.name,
                                            dynlib_extension_for_os(&target_triple().operating_system)?
                                        ))
                                    )),
                                    spm_manifest::LibraryType::Automatic => {
                                        if remake_json {
                                            warn!("SPM Product with automatic library type not imported");
                                        }
                                        None
                                    }
                                };
                                a.map(|(a, p)| {
                                    let header_search_path  = proj.base_dir()
                                        .join(".build")
                                        .join("out")
                                        .join("Intermediates.noindex")
                                        .join("GeneratedModuleMaps");
                                    (a, p, TargetDetail::Library(Library {
                                        // Obj-C header search path
                                        cflags: Box::new(vec![
                                            format!("-I{}", header_search_path)
                                        ]),
                                        linker_flags: Box::new(std::iter::empty()),
                                        min_cstd: None,
                                        min_cxxstd: None,
                                        generates_header: true,
                                    }), Some(header_search_path.join(format!("{}-Swift.h", product.name))))
                                })
                            },
                            spm_manifest::ProductType::Executable => {
                                Some((
                                    ArtifactType::Executable(ExecutableArtifactType::Executable),
                                    build_dir2.join(format!("{}{}",
                                        product.name,
                                        executable_extension_for_os(&target_triple().operating_system)?
                                            .map(|s| format!(".{}", s))
                                            .unwrap_or(String::new())
                                    )),
                                    TargetDetail::Executable(Executable { }),
                                    None
                                ))
                            },
                            spm_manifest::ProductType::Plugin |
                            spm_manifest::ProductType::Snippet |
                            spm_manifest::ProductType::Test |
                            spm_manifest::ProductType::Macro =>  {
                                if remake_json {
                                    info!("SPM ProductType {:?} is ignored", product.r#type);
                                }

                                None
                            }
                        };

                        Ok(a.map(|(artifact_type, artifact_path, detail, header_file)| {
                            get_swift_target(product, proj, detail, artifact_type, artifact_path, build_dir2.clone(), build_flags.clone(), header_file)
                        }))
                    })
                    .collect::<crate::Result<Vec<Option<Target>>>>()
                    .map(|targets|
                        targets
                            .into_iter()
                            .filter_map(|target| target)
                            .enumerate()
                            .map(|(id, mut target)| {
                                target.id = Some(id);
                                Arc::new(target)
                            }).collect_vec()
                    )
            }
        ))
    }
}

fn get_swift_target<'a>(
    product: spm_manifest::ProductDescription,
    proj: &super::Project,
    detail: TargetDetail,
    artifact_type: ArtifactType,
    artifact_file: Utf8PathBuf,
    build_dir: Utf8PathBuf,
    build_flags: Vec<String>,
    header_file: Option<Utf8PathBuf>
) -> Target {
    let ninja_name = format!("{}:{}", proj.name(), product.name);
    let artifact_ninja_name = Arc::new(format!("{}:{}", ninja_name, artifact_type));
    let artifact_path_str = Arc::new(artifact_file.to_string());

    Target {
        id: None,
        projid: proj.id(),
        name: product.name.into(),
        version: None,
        description: None,
        homepage: None,
        license: None,
        language: Some(Language::Swift),
        detail,
        artifacts: HashMap::from_iter([(artifact_type, TargetArtifactData {
            ninja_name: artifact_ninja_name.clone(),
            path: artifact_file,
        })].into_iter()),
        dependencies: Vec::new(),
        ninja_fragment: OnceTake::new(Box::new(move |bvr, target, base_dir| {
            let swift_rule = rules::SWIFT.get();

            let mut flags = StringFlagWriter::new();

            flags.write_flag("-c");
            flags.write_flag(bvr.optimization_mode().swift_name());

            flags.extend(build_flags.iter());

            Ok(ninja::Fragment {
                rules: vec![swift_rule.into()],
                builds: vec![
                    ninja::BuildStmt {
                        outputs: [BoasStr::Arc(artifact_path_str.clone())].into(),
                        implicit_outputs: header_file.map(|v| vec![v.into_string().into()].into()).unwrap_or_default(),
                        rule: swift_rule.name.clone(),
                        inputs: [].into(),
                        implicit: [].into(),
                        order_only: &[],
                        vars: [
                            ("baseDir".into(), base_dir.to_string().into()),
                            ("flags".into(), flags.into_string().into()),
                            ("product".into(), target.name().clone()),
                        ].into()
                    },
                    ninja::BuildStmt::phony(BoasStr::Arc(target.ninja_name.clone()), [artifact_path_str.clone().into()].into())
                ]
            })
        })),
        ninja_name: ninja_name.into(),
        build_dir: Some(build_dir),
        socket_callback: None,
    }
}
