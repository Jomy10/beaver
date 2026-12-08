use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, Weak};

use boar::{BoaVec, BoasStr};
use camino::Utf8PathBuf;
use cargo_manifest::{Manifest, Package, Product, Workspace};
use log::warn;
use url::Url;
use utils::sync::OnceTake;

use crate::backend::{ninja, rules};
use crate::platform::{dynlib_extension_for_os, executable_extension_for_os, staticlib_extension_for_os};
use crate::target::flag_writer::{FlagWriter, StringFlagWriter};
use crate::target::params::{ArtifactType, ExecutableArtifactType, Language, LibraryArtifactType, Version};
use crate::tools::target_triple;
use crate::{Beaver, BeaverError};
use crate::lazy::Lazy;
use crate::project::traits::ProjectDetail;
use crate::target::{Executable, Library, Target, TargetArtifactData, TargetDetail, TargetType};

pub struct CargoProject {
    parent: Weak<super::Project>,
    targets: Lazy<Vec<Arc<Target>>>,
}

impl super::Project {
    pub fn new_cargo(
        id: usize, name: Cow<'static, str>,
        base_dir: Utf8PathBuf, build_dir: Utf8PathBuf,
        init_targets: impl FnOnce(&super::Project) -> crate::Result<Vec<Arc<Target>>> + 'static
    ) -> Arc<Self> {
        Self::new(id, name, base_dir, build_dir, |proj| CargoProject::new(proj, init_targets))
    }
}

impl CargoProject {
    fn new(parent: Weak<super::Project>, init_targets: impl FnOnce(&super::Project) -> crate::Result<Vec<Arc<Target>>> + 'static) -> Box<dyn ProjectDetail + Send + Sync> {
        let parent2 = parent.clone();
        Box::new(Self {
            parent,
            targets: Lazy::new(move || init_targets(&parent2.upgrade().unwrap()))
        })
    }
}

impl ProjectDetail for CargoProject {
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

pub(crate) fn import_cargo_project(
    bvr: Arc<Beaver>,
    source_path: Utf8PathBuf,
    build_dir: Utf8PathBuf,
    name: Option<Cow<'static, str>>,
    build_flags: Vec<String>
) -> impl FnOnce(usize) -> crate::Result<Arc<super::Project>> {
    move |id| {
        let manifest_path = source_path.join("Cargo.toml");
        let manifest: cargo_manifest::Manifest = Manifest::from_path_with_metadata(&manifest_path)?;

        let mut args = StringFlagWriter::new();
        args.extend(build_flags.iter());
        args.extend_from_slice(bvr.optimization_mode().cargo_flags());
        let args = BoasStr::Arc(Arc::new(args.into_string()));

        if let Some(workspace) = &manifest.workspace {
            let Some(name) = name else {
                return Err(BeaverError::CargoWorkspaceMemberNotSpecified)
            };

            // top-level package
            if let Some(package) = &manifest.package && package.name == name {
                create_project(id, Some(name), source_path, build_dir, manifest.clone(), Some(&workspace), args)
            } else {
                let Some(member) = workspace.members.iter().find(|member| member.as_str() == &name) else {
                    return Err(BeaverError::CargoWorkspaceNoMember(name, workspace.members.clone()));
                };

                let member_manifest: cargo_manifest::Manifest = Manifest::from_path_with_metadata(source_path.join(member).join("Cargo.toml"))?;

                create_project(id, Some(name), source_path, build_dir, member_manifest, Some(&workspace), args)
            }
        } else {
            create_project(id, name, source_path, build_dir, manifest, None, args)
        }
    }
}

fn create_project(
    projid: usize,
    name: Option<Cow<'static, str>>,
    source_path: Utf8PathBuf,
    build_dir: Utf8PathBuf,
    manifest: Manifest,
    workspace: Option<&Workspace>,
    args: BoasStr<'static>
) -> crate::Result<Arc<super::Project>> {
    let package = manifest.package.unwrap();
    let project_name = name.unwrap_or(Cow::Owned(package.name.clone()));

    super::Project::try_new(projid, project_name, source_path, build_dir.clone(), move |proj| {
        let package_data = parse_package_data(package, workspace)?;
        let is_workspace = workspace.is_some();

        Ok(CargoProject::new(proj, move |proj| {
            manifest.bin.into_iter().map(|bin| Some((TargetType::Executable, bin)))
                .chain(std::iter::once(manifest.lib.map(|lib| (TargetType::Library, lib))))
                .filter_map(|v| v)
                .zip(std::iter::repeat((package_data, build_dir, args)))
                .map(|((tt, product), (package_result, build_dir, args))|
                    parse_product(proj.id(), &proj.name(), tt, product, package_result, build_dir, args, is_workspace)
                )
                .filter_map(|v| v.transpose())
                .enumerate()
                .map(|(i, target_result)| target_result.map(|mut target| {
                    target.id = Some(i);
                    Arc::new(target)
                })).collect::<crate::Result<Vec<Arc<Target>>>>()
        }))
    })
}

#[derive(Clone)]
struct PackageResult {
    name: BoasStr<'static>,
    version: Option<Version>,
    description: Option<String>,
    homepage: Option<Url>,
    license: Option<Vec<String>>,
}

fn parse_package_data<M>(package: Package<M>, workspace: Option<&Workspace>) -> crate::Result<PackageResult> {
    let workspace_package = workspace.and_then(|workspace| workspace.package.as_ref());

    let homepage = package.homepage.as_ref().and_then(|homepage| homepage.as_ref().as_local().or(workspace_package.as_ref().and_then(|package| package.homepage.as_ref())));let homepage = if let Some(homepage) = homepage {
        match Url::parse(&homepage) {
            Ok(homepage) => Some(homepage),
            Err(err) => {
                warn!("Couldn't parse Cargo homepage url {:?}", err);
                None
            },
        }
    } else {
        None
    };

    let version = package.version().as_local().or(workspace_package.as_ref().and_then(|package| package.version.as_deref()));
    let version = version.map(|version| Version::parse(Cow::Borrowed(version)));

    let name = package.name;

    let description = package.description.and_then(|description| {
        description.as_local().or(workspace_package.and_then(|package| package.description.clone()))
    });

    let license = package.license.and_then(|license| license.as_local().or(workspace_package.and_then(|package| package.license.clone()))).map(|v| vec![v]);

    Ok(PackageResult {
        name: BoasStr::Arc(Arc::new(name)),
        version,
        description,
        homepage,
        license
    })
}

fn parse_product(projid: usize, proj_name: &str, tt: TargetType, product: Product, package: PackageResult, build_dir: Utf8PathBuf, args: BoasStr<'static>, is_workspace: bool) -> crate::Result<Option<Target>> {
    let name = product.name.map(|s| BoasStr::Owned(s)).unwrap_or(package.name);
    let ninja_name = Arc::new(format!("{}:{}", proj_name, name));

    let (artifacts, detail) = match tt {
        TargetType::Executable => (
            HashMap::from_iter(std::iter::once((
                ArtifactType::Executable(ExecutableArtifactType::Executable),
                TargetArtifactData {
                    ninja_name: Arc::new(format!("{}:{}", ninja_name, ExecutableArtifactType::Executable)),
                    path: build_dir.join(format!("{}{}", name.as_ref(), executable_extension_for_os(&target_triple().operating_system)?.unwrap_or(""))),
                }
            ))),
            TargetDetail::Executable(Executable {})
        ),
        TargetType::Library => {
            let Some(crate_types) = product.crate_type else {
                warn!("Could not determine crate type for {} (skipping)", name);
                return Ok(None);
            };
            (
                HashMap::from_iter(crate_types.iter()
                    .map(|crate_type| match crate_type.as_str() {
                        "rlib" | "lib" => Ok(LibraryArtifactType::RustLib),
                        "dylib" => Ok(LibraryArtifactType::RustDynlib),
                        "staticlib" => Ok(LibraryArtifactType::Staticlib),
                        "cdylib" => Ok(LibraryArtifactType::Dynlib),
                        _ => Err(BeaverError::InvalidLibraryArtifactType(crate_type.clone()))
                    })
                    .collect::<crate::Result<Vec<LibraryArtifactType>>>()?
                    .into_iter()
                    .map(|ty| Ok((
                        ArtifactType::Library(ty),
                        TargetArtifactData {
                            ninja_name: Arc::new(format!("{}:{}", ninja_name, ty)),
                            path: build_dir.join(format!("lib{}.{}", name.as_ref(), match ty {
                                LibraryArtifactType::Dynlib |
                                    LibraryArtifactType::RustDynlib => dynlib_extension_for_os(&target_triple().operating_system)?,
                                LibraryArtifactType::Staticlib => staticlib_extension_for_os(&target_triple().operating_system)?,
                                LibraryArtifactType::RustLib => "rlib",
                                _ => unreachable!()
                            })),
                        }
                    )))
                    .collect::<crate::Result<Vec<_>>>()?
                    .into_iter()
                ),
                TargetDetail::Library(Library {
                    cflags: Box::new(std::iter::empty()),
                    linker_flags: Box::new(std::iter::empty()),
                    min_cstd: None,
                    min_cxxstd: None,
                    generates_header: true
                })
            )
        }
    };

    Ok(Some(Target {
        id: None,
        projid,
        name,
        version: package.version,
        description: package.description,
        homepage: package.homepage,
        license: package.license,
        language: Some(Language::Rust),
        detail,
        artifacts,
        dependencies: Vec::new(),
        ninja_fragment: OnceTake::new(Box::new(move |_bvr, target, base_dir| {
            if is_workspace {
                let cargo_rule = rules::CARGO_WORKSPACE.get();
                let artifact_stmts: BoaVec<BoasStr> = target.artifacts_and_paths()
                    .map(|a| a.1.to_string().into())
                    .collect();
                Ok(ninja::Fragment {
                    rules: vec![cargo_rule.into()],
                    builds: [
                        ninja::BuildStmt {
                            outputs: artifact_stmts.clone(),
                            implicit_outputs: [].into(),
                            rule: cargo_rule.name.clone(),
                            inputs: [].into(),
                            implicit: [].into(),
                            order_only: &[],
                            vars: [
                                ("workspaceDir".into(), base_dir.to_string().into()),
                                ("target".into(), target.name().clone()),
                                ("cargoArgs".into(), args.clone())
                            ].into()
                        },
                        ninja::BuildStmt::phony(target.ninja_name.clone().into(), artifact_stmts)
                    ].into_iter()
                        .chain(target.artifacts_and_paths().map(|(a, p)| ninja::BuildStmt::phony(format!("{}:{}", target.ninja_name, a).into(), [p.to_string().into()].into())))
                        .collect(),
                })
            } else {
                let cargo_rule = rules::CARGO.get();
                let artifact_stmts: BoaVec<BoasStr> = target.artifacts_and_paths()
                    .map(|a| a.1.to_string().into())
                    .collect();
                Ok(ninja::Fragment {
                    rules: vec![cargo_rule.into()],
                    builds: [
                        ninja::BuildStmt {
                            outputs: artifact_stmts.clone(),
                            implicit_outputs: [].into(),
                            rule: cargo_rule.name.clone(),
                            inputs: [].into(),
                            implicit: [].into(),
                            order_only: &[],
                            vars: [
                                ("cargoDir".into(), base_dir.to_string().into()),
                                ("cargoArgs".into(), args.clone())
                            ].into()
                        },
                        ninja::BuildStmt::phony(target.ninja_name.clone().into(), artifact_stmts)
                    ].into_iter()
                        .chain(target.artifacts_and_paths().map(|(a, p)| ninja::BuildStmt::phony(format!("{}:{}", target.ninja_name, a).into(), [p.to_string().into()].into())))
                        .collect(),
                })
            }
        })),
        ninja_name,
        build_dir: Some(build_dir),
        socket_callback: None,
    }))
}
