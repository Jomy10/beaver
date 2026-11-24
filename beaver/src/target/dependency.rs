use std::collections::HashSet;
use std::ffi::OsStr;
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::{Arc, OnceLock, Weak};

use boar::BoasStr;

use crate::target::Target;
use crate::target::flag_writer::FlagWriter;
use crate::{Beaver, BeaverError, tools};
use crate::project::Project;
use crate::sync::OnceTake;
use crate::target::params::{ArtifactType, CStd, CxxStd, Language, LibraryArtifactType, TArtifactType, VersionReq};

#[derive(Debug)]
pub struct Dependency {
    data: OnceTake<DependencyData>,
    resolved: OnceLock<Result<DependencyResolved, Arc<BeaverError>>>,
}

impl Dependency {
    pub fn new(data: DependencyData) -> Self {
        Self {
            data: OnceTake::new(data),
            resolved: OnceLock::new(),
        }
    }

    pub fn resolved(&self) -> crate::Result<&DependencyResolved> {
        self.resolved.get_or_init(|| self.data.take().unwrap().resolve().map_err(Arc::new))
            .as_ref()
            .map_err(|err| BeaverError::Arc(err.clone()))
    }

    pub fn with_artifact(&mut self, a: LibraryArtifactType) -> crate::Result<Self> {
        let mut data = self.data.clone();

        match unsafe { data.borrow_mut() } {
            Some(d) => {
                d.set_artifact(a)?;
                Ok(Self {
                    data,
                    resolved: OnceLock::new()
                })
            },
            None => Err(BeaverError::DependencyAlreadyResolved),
        }
    }
}

#[derive(Debug, Clone)]
pub enum DependencyTargetProject {
    Current(Arc<Project>),
    Lazy(String),
}

#[derive(Debug, Clone)]
pub enum DependencyData {
    Target {
        project: DependencyTargetProject,
        target: String,
        artifact: Option<LibraryArtifactType>,
        ctx: Weak<Beaver>,
    },
    ResolvedTarget {
        target: Arc<Target>,
        artifact: LibraryArtifactType,
    },
    Flags {
        cflags: Vec<String>,
        linker_flags: Vec<String>,
    },
    PkgConfig {
        name: String,
        version_req: Option<VersionReq>,
        options: Vec<PkgconfigFlagOption>,
    },
    System(String),
    SystemFramework(String),
}

impl DependencyData {
    pub fn parse_target(target: &str, weak_ctx: Weak<Beaver>) -> crate::Result<Self> {
        let mut components = target.split(":");
        let ret = match (components.next(), components.next(), components.next()) {
            (Some(proj), Some(target), Some(artifact)) => Ok(Self::Target {
                project: DependencyTargetProject::Lazy(proj.to_string()),
                target: target.to_string(),
                artifact: Some(LibraryArtifactType::parse(artifact)?),
                ctx: weak_ctx,
            }),
            (Some(proj), Some(target), None) => Ok(Self::Target {
                project: DependencyTargetProject::Lazy(proj.to_string()),
                target: target.to_string(),
                artifact: None,
                ctx: weak_ctx,
            }),
            (Some(target), None, None) => Ok(Self::Target {
                project: DependencyTargetProject::Current(weak_ctx.upgrade().unwrap().get_current_project()?),
                target: target.to_string(),
                artifact: None,
                ctx: weak_ctx,
            }),
            _ => {
                return Err(BeaverError::EmptyDependencyString);
            }
        };

        if components.next().is_some() {
            Err(BeaverError::MangledDependencyString(target.to_string()))
        } else {
            ret
        }
    }

    pub fn new_target(target: Arc<Target>, artifact: LibraryArtifactType) -> Self {
        Self::ResolvedTarget { target, artifact }
    }

    pub fn new_flags(cflags: Vec<String>, linker_flags: Vec<String>) -> Self {
        Self::Flags {
            cflags,
            linker_flags,
        }
    }

    pub fn new_pkg_config(
        name: String,
        version_req: Option<VersionReq>,
        options: Vec<PkgconfigFlagOption>,
    ) -> Self {
        Self::PkgConfig {
            name,
            version_req,
            options,
        }
    }

    pub fn new_system(name: String) -> Self {
        Self::System(name)
    }

    pub fn new_system_framework(name: String) -> Self {
        Self::SystemFramework(name)
    }

    pub fn set_artifact(&mut self, a: LibraryArtifactType) -> crate::Result<()> {
        match self {
            DependencyData::Target {
                project,
                target,
                artifact,
                ctx: _,
            } => {
                if let Some(artifact) = artifact {
                    let name = match project {
                        DependencyTargetProject::Current(_) => target.to_string(),
                        DependencyTargetProject::Lazy(s) => format!("{s}:{target}"),
                    };
                    return Err(BeaverError::DependencyAlreadyHasArtifact(name, *artifact));
                }
                *artifact = Some(a);
                Ok(())
            }
            DependencyData::ResolvedTarget { target, artifact } => Err(BeaverError::DependencyAlreadyHasArtifact(target.name.to_string(), *artifact)),
            DependencyData::Flags {
                cflags: _,
                linker_flags: _,
            } => Err(BeaverError::DependencyArtifactCannotBeSet("flags")),
            DependencyData::PkgConfig {
                name,
                version_req: _,
                options,
            } => {
                if let Some(artifact) = options.iter().find(|opt| {
                    **opt == PkgconfigFlagOption::Shared
                        || **opt == PkgconfigFlagOption::PreferStatic
                }) {
                    return Err(BeaverError::DependencyAlreadyHasArtifact(
                        name.to_string(),
                        match artifact {
                            PkgconfigFlagOption::PreferStatic => LibraryArtifactType::Staticlib,
                            PkgconfigFlagOption::Shared => LibraryArtifactType::Dynlib,
                            _ => unreachable!(),
                        },
                    ));
                }

                match a {
                    LibraryArtifactType::Dynlib => options.push(PkgconfigFlagOption::Pure),
                    LibraryArtifactType::Staticlib => {
                        options.push(PkgconfigFlagOption::PreferStatic)
                    }
                    a => return Err(BeaverError::PkgConfigArtifactNotSupported(a)),
                }

                Ok(())
            }
            DependencyData::System(_) => Err(BeaverError::DependencyArtifactCannotBeSet("system")),
            DependencyData::SystemFramework(_) => Err(BeaverError::DependencyArtifactCannotBeSet(
                "system framework",
            )),
        }
    }
}

#[derive(Debug, Hash, PartialEq, Eq, Clone)]
pub enum DependencyResolved {
    Target(Arc<Target>, LibraryArtifactType),
    Flags {
        cflags: Vec<String>,
        linker_flags: Vec<String>,
    },
}

impl DependencyData {
    fn resolve(self) -> crate::Result<DependencyResolved> {
        match self {
            DependencyData::Target {
                project,
                target,
                artifact,
                ctx,
            } => {
                let ctx: Arc<Beaver> = ctx.upgrade().unwrap();
                let project = match project {
                    DependencyTargetProject::Current(project) => project,
                    DependencyTargetProject::Lazy(name) => ctx.get_project_by_name(&name)?,
                };

                let target = project.get_target_by_name(&target)?;
                let artifact = artifact.or_else(|| target.default_artifact().map(|a| a.ty.as_library().unwrap()));
                let Some(artifact) = artifact else {
                    return Err(BeaverError::NoArtifactsInTarget(target.name.to_string()));
                };

                Ok(DependencyResolved::Target(target, artifact))
            }
            DependencyData::ResolvedTarget { target, artifact } => {
                Ok(DependencyResolved::Target(target, artifact))
            },
            DependencyData::Flags {
                cflags,
                linker_flags,
            } => Ok(DependencyResolved::Flags {
                cflags,
                linker_flags,
            }),
            DependencyData::PkgConfig {
                name,
                version_req,
                options,
            } => {
                let mut flags = vec![OsStr::new("--print-errors")];
                for option in options {
                    option.flag_into(&mut flags);
                }

                let req: String = if let Some(version_req) = version_req {
                    format!("{} {}", name, version_req)
                } else {
                    name.clone()
                };
                flags.push(OsStr::new(&req));

                let pkgconf = tools::PKG_CONFIG.get();

                let mut exists_process = Command::new(pkgconf)
                    .args(&flags)
                    .arg("--exists")
                    .spawn()
                    .map_err(|err| {
                        BeaverError::io(err, "while checking that package exists with pkg-config")
                    })?;

                let mut cflags_process = Command::new(pkgconf)
                    .args(&flags)
                    .arg("--cflags")
                    .stderr(Stdio::inherit())
                    .stdout(Stdio::piped())
                    .spawn()
                    .map_err(|err| {
                        BeaverError::io(err, "while getting cflags for package using pkg-config")
                    })?;

                let mut linker_flags_process = Command::new(pkgconf)
                    .args(&flags)
                    .arg("--libs")
                    .stderr(Stdio::inherit())
                    .stdout(Stdio::piped())
                    .spawn()
                    .map_err(|err| {
                        BeaverError::io(
                            err,
                            "while getting linker flags for package using pkg-config",
                        )
                    })?;

                if !exists_process
                    .wait()
                    .map_err(|err| {
                        BeaverError::io(err, "while checking that package exists in pkg-config")
                    })?
                    .success()
                {
                    _ = cflags_process.kill();
                    _ = linker_flags_process.kill();
                    return Err(BeaverError::PkgConfigNotFound(name.clone()));
                }

                let cflags_status = cflags_process.wait().map_err(|err| {
                    BeaverError::io(err, "while getting cflags for package using pkg-config")
                })?;
                if !cflags_status.success() {
                    _ = linker_flags_process.kill();
                    return Err(BeaverError::PkgConfigFailed(name.clone()));
                }
                let mut cflags_stdout = cflags_process.stdout.take().expect("piped");
                let mut buffer = String::new();
                cflags_stdout
                    .read_to_string(&mut buffer)
                    .map_err(|err| BeaverError::io(err, "while reading output from pkg-config"))?;
                let Some(cflags) = shlex::split(&buffer) else {
                    _ = linker_flags_process.kill();
                    return Err(BeaverError::PkgConfigMalformed(buffer));
                };

                buffer.clear();

                let linker_flags_status = linker_flags_process.wait().map_err(|err| {
                    BeaverError::io(
                        err,
                        "while getting linker flags for package using pkg-config",
                    )
                })?;
                if !linker_flags_status.success() {
                    return Err(BeaverError::PkgConfigFailed(name.to_string()));
                }
                let mut linker_flags_stdout = linker_flags_process.stdout.take().expect("piped");
                linker_flags_stdout
                    .read_to_string(&mut buffer)
                    .map_err(|err| BeaverError::io(err, "while reading output from pkg-config"))?;
                let Some(linker_flags) = shlex::split(&buffer) else {
                    return Err(BeaverError::PkgConfigMalformed(buffer));
                };

                Ok(DependencyResolved::Flags {
                    cflags,
                    linker_flags,
                })
            }
            DependencyData::System(name) => Ok(DependencyResolved::Flags {
                cflags: Vec::new(),
                linker_flags: vec![format!("-l{}", name)],
            }),
            DependencyData::SystemFramework(name) => Ok(DependencyResolved::Flags {
                cflags: Vec::new(),
                linker_flags: vec!["-framework".to_string(), name],
            }),
        }
    }
}

impl DependencyResolved {
    /// collect all the necessary data for linking against this dependency.
    /// Does not include the dependency's dependencies
    pub fn link_against_flags(
        &self,
        cflags: &mut FlagWriter,
        linker_flags: &mut FlagWriter,
        artifact_implicit_dependencies: &mut Vec<BoasStr<'_>>,
        // e.g. when generating headers
        _object_implicit_dependencies: &mut Vec<BoasStr<'_>>,
        // e.g. static libraries are put in this
        artifact_input_files: &mut Vec<BoasStr<'_>>,
        min_cstd: &mut Option<CStd>,
        min_cxxstd: &mut Option<CxxStd>,
        // The language of this dependency
        language: &mut Option<Language>,
    ) -> crate::Result<()> {
        match self {
            DependencyResolved::Target(target, artifact) => {
                let lib = target.as_lib().unwrap();
                cflags.extend(lib.cflags.iter());
                linker_flags.extend(lib.linker_flags.iter());

                target.link_against_flags(*artifact, linker_flags, artifact_implicit_dependencies, artifact_input_files)?;

                if let Some(std) = lib.min_cstd {
                    *min_cstd = Some(min_cstd.map(|min_std| min_std.max(&std)).unwrap_or(std));
                } else if let Some(std) = lib.min_cxxstd {
                    *min_cxxstd = Some(min_cxxstd.map(|min_std| min_std.max(&std)).unwrap_or(std));
                }

                *language = target.language;

                Ok(())
            }
            DependencyResolved::Flags {
                cflags: dep_cflags,
                linker_flags: dep_linker_flags,
            } => {
                cflags.extend(dep_cflags.iter());
                linker_flags.extend(dep_linker_flags.iter());
                Ok(())
            }
        }
    }

    pub fn collect_dependencies<'a>(
        &'a self,
        out_deps: &mut HashSet<&'a DependencyResolved>,
    ) -> crate::Result<()> {
        match self {
            DependencyResolved::Target(target, _) => target.collect_dependencies(out_deps),
            DependencyResolved::Flags {
                cflags: _,
                linker_flags: _,
            } => Ok(()),
        }
    }

    pub fn ninja_name(&self) -> Option<Arc<String>> {
        match self {
            // TODO: ninja_name -> add artifact
            DependencyResolved::Target(target, artifact) => Some(target.artifact_ninja_name(ArtifactType::Library(*artifact)).unwrap()),
            DependencyResolved::Flags {
                cflags: _,
                linker_flags: _,
            } => None,
        }
    }
}

// impl Dependency {
//     pub fn new_target_from_ref(fut: impl Future<Output = Result<(TargetRef, Option<LibraryArtifactType>), BeaverError>> + Send + 'static, ctx: Weak<Beaver>) -> Self {
//         let fut = async move {
//             let (tref, artifact) = fut.await?;
//             Ok((
//                 ctx.upgrade().unwrap().get_target_from_ref(tref).await?,
//                 artifact
//             ))
//         };
//         Self::Target(Lazy::new(fut))
//     }
//
//     pub fn new_target_from_fut(fut: impl Future<Output = Result<(Arc<Target>, Option<LibraryArtifactType>), BeaverError>> + Send + 'static) -> Self {
//         Self::Target(Lazy::new(fut))
//     }
//
//     pub fn new_target_from_string(target: String, ctx: Weak<Beaver>) -> Self {
//         Self::Target(Lazy::new(async move {
//             let ctx: Arc<Beaver> = ctx.upgrade().unwrap();
//             let mut components = target.split(":");
//
//             let ret = match (components.next(), components.next(), components.next()) {
//                 (Some(proj), Some(target), Some(artifact)) => {
//                     let target = ctx.get_project_by_name(proj).await?
//                         .get_target_by_name(target).await?;
//                     Ok((target, Some(LibraryArtifactType::parse(artifact)?)))
//                 },
//                 (Some(proj_or_target), Some(target_or_artifact), None) => {
//                     if let Ok(proj) = ctx.get_project_by_name(proj_or_target).await {
//                         let target = proj.get_target_by_name(target_or_artifact).await?;
//                         Ok((target, None))
//                     } else {
//                         let proj = ctx.get_current_project().await?;
//                         let target = proj.get_target_by_name(proj_or_target).await?;
//                         Ok((target, Some(LibraryArtifactType::parse(target_or_artifact)?)))
//                     }
//                 },
//                 (Some(target), None, None) => {
//                     let target = ctx.get_current_project().await?
//                         .get_target_by_name(target).await?;
//                     Ok((target, None))
//                 },
//                 _ => {
//                     return Err(BeaverError::EmptyDependencyString);
//                 }
//             };
//
//             if components.next().is_some() {
//                 Err(BeaverError::MangledDependencyString(target))
//             } else {
//                 ret
//             }
//         }))
//     }
//
//     pub fn new_flags(fut: impl Future<Output = Result<DependencyFlags, BeaverError>> + Send + 'static) -> Dependency {
//         Dependency::Flags(Lazy::new(fut))
//     }
//
//     // TODO: check --link-abi?
//     pub fn new_pkgconfig(name: impl Into<Cow<'static, str>>, version_req: Option<VersionReq>, options: Vec<PkgconfigFlagOption>) -> Dependency {
//         let name: Cow<'static, str> = name.into();
//         Self::new_flags(async move {
//             let mut flags = vec![OsString::from("--print-errors")];
//             for option in options {
//                 option.flag_into(&mut flags);
//             }
//
//             if let Some(version_req) = version_req {
//                 flags.push(OsString::from(format!("{} {}", name, version_req)));
//             } else {
//                 flags.push(OsString::from(name.to_string()));
//             }
//
//             let pkgconf = tools::PKG_CONFIG.get().await;
//
//             let mut exists_process = Command::new(pkgconf)
//                 .args(&flags)
//                 .arg("--exists")
//                 .spawn()
//                 .map_err(|err| BeaverError::io(err, "while checking that package exists with pkg-config"))?;
//
//             let mut cflags_process = Command::new(pkgconf)
//                 .args(&flags)
//                 .arg("--cflags")
//                 .stderr(Stdio::inherit())
//                 .stdout(Stdio::piped())
//                 .spawn()
//                 .map_err(|err| BeaverError::io(err, "while getting cflags for package using pkg-config"))?;
//
//             let mut linker_flags_process = Command::new(pkgconf)
//                 .args(&flags)
//                 .arg("--libs")
//                 .stderr(Stdio::inherit())
//                 .stdout(Stdio::piped())
//                 .spawn()
//                 .map_err(|err| BeaverError::io(err, "while getting linker flags for package using pkg-config"))?;
//
//             if !exists_process.wait().await
//                 .map_err(|err| BeaverError::io(err, "while checking that package exists in pkg-config"))?
//                 .success()
//             {
//                 _ = cflags_process.kill();
//                 _ = linker_flags_process.kill();
//                 return Err(BeaverError::PkgConfigNotFound(name.clone().into_owned()));
//             }
//
//             let cflags_status = cflags_process.wait().await.map_err(|err| BeaverError::io(err, "while getting cflags for package using pkg-config"))?;
//             if !cflags_status.success() {
//                 _ = linker_flags_process.kill();
//                 return Err(BeaverError::PkgConfigFailed(name.to_string()));
//             }
//             let mut cflags_stdout = cflags_process.stdout.take().expect("piped");
//             let mut buffer = String::new();
//             cflags_stdout.read_to_string(&mut buffer).await
//                 .map_err(|err| BeaverError::io(err, "while reading output from pkg-config"))?;
//             let Some(cflags) = shlex::split(&buffer) else {
//                 _ = linker_flags_process.kill();
//                 return Err(BeaverError::PkgconfigMalformed(buffer));
//             };
//
//             buffer.clear();
//
//             let linker_flags_status = linker_flags_process.wait().await.map_err(|err| BeaverError::io(err, "while getting linker flags for package using pkg-config"))?;
//             if !linker_flags_status.success() {
//                 return Err(BeaverError::PkgConfigFailed(name.to_string()));
//             }
//             let mut linker_flags_stdout = linker_flags_process.stdout.take().expect("piped");
//             linker_flags_stdout.read_to_string(&mut buffer).await
//                 .map_err(|err| BeaverError::io(err, "while reading output from pkg-config"))?;
//             let Some(linker_flags) = shlex::split(&buffer) else {
//                 return Err(BeaverError::PkgconfigMalformed(buffer));
//             };
//
//             Ok(DependencyFlags { cflags, linker_flags })
//         })
//     }
//
//     pub fn new_system(name: String) -> Dependency {
//         Dependency::System(name)
//     }
//
//     async fn get_lib<'a>(&'a self, tref: &'a Lazy<(Arc<Target>, Option<LibraryArtifactType>)>) -> Result<&'a Library, Boa<'a, BeaverError>> {
//         let (target, _) = tref.get().await.map_err(|err| Boa::Borrowed(err))?;
//         target.as_lib().map_err(Boa::Owned)
//     }
//
//     async fn get_target<'a>(&'a self, tref: &'a Lazy<(Arc<Target>, Option<LibraryArtifactType>)>) -> Result<&'a Target, Boa<'a, BeaverError>> {
//         let (target, _) = tref.get().await.map_err(|err| Boa::Borrowed(err))?;
//         Ok(&*target)
//     }
//
//     pub async fn link_against_flags(&self,
//         cflags: &mut FlagWriter,
//         linker_flags: &mut FlagWriter,
//         implicit_dependencies: &mut Vec<BoasStr<'_>>,
//         // e.g. static libraries are put in this
//         input_files: &mut Vec<BoasStr<'_>>,
//         min_cstd: &mut Option<CStd>,
//         min_cxxstd: &mut Option<CxxStd>,
//         // The language of this dependency
//         language: &mut Option<Language>,
//     ) -> Result<(), Boa<'_, BeaverError>> {
//         match self {
//             Dependency::Target(tref) => {
//                 let (target, artifact) = tref.get().await.map_err(|err| Boa::Borrowed(err))?;
//                 let lib = target.as_lib().unwrap();
//                 cflags.extend(lib.cflags.iter())?;
//                 linker_flags.extend(lib.linker_flags.iter())?;
//
//                 let Some(artifact) = artifact.or_else(|| lib.default_artifact()) else {
//                     return Err(Boa::Owned(BeaverError::NoArtifactsInTarget(target.name.to_string())));
//                 };
//                 target.link_against_flags(
//                     artifact,
//                     linker_flags,
//                     implicit_dependencies,
//                     input_files
//                 ).await?;
//
//                 if let Some(std) = lib.min_cstd {
//                     *min_cstd = Some(min_cstd
//                         .map(|min_std| min_std.max(&std))
//                         .unwrap_or(std));
//                 } else if let Some(std) = lib.min_cxxstd {
//                     *min_cxxstd = Some(min_cxxstd
//                         .map(|min_std| min_std.max(&std))
//                         .unwrap_or(std));
//                 }
//
//                 *language = target.language;
//             },
//             Dependency::Flags(flags) => {
//                 let flags = flags.get().await?;
//                 linker_flags.extend(flags.linker_flags.iter())?;
//                 cflags.extend(flags.cflags.iter())?;
//             },
//             Dependency::System(name) => {
//                 linker_flags.write_flag(&format!("-l{}", name))?;
//             }
//         }
//
//         Ok(())
//     }
//
//     pub async fn min_cstd(&self) -> Result<Option<CStd>, Boa<'_, BeaverError>> {
//         match self {
//             Dependency::Target(tref) => {
//                 Ok(self.get_lib(tref).await?.min_cstd)
//             },
//             Dependency::Flags(_) => Ok(None),
//             Dependency::System(_) => Ok(None),
//         }
//     }
//
//     pub async fn min_cxxstd(&self) -> Result<Option<CxxStd>, Boa<'_, BeaverError>> {
//         match self {
//             Dependency::Target(tref) => {
//                 Ok(self.get_lib(tref).await?.min_cxxstd)
//             },
//             Dependency::Flags(_) => Ok(None),
//             Dependency::System(_) => Ok(None),
//         }
//     }
//
//     pub async fn language(&self) -> Result<Option<Language>, Boa<'_, BeaverError>> {
//         match self {
//             Dependency::Target(tref) => {
//                 Ok(self.get_target(tref).await?.language)
//             },
//             Dependency::Flags(_) => Ok(None),
//             Dependency::System(_) => Ok(None),
//         }
//     }
//
//     /// Collect the dependency's dependencies recursively
//     pub async fn collect_dependencies<'a>(&'a self, out_deps: &mut HashMap<blake3::Hash, &'a Dependency>) -> Result<(), Boa<'a, BeaverError>> {
//         match self {
//             Dependency::Target(tref) => {
//                 self.get_target(tref).await?
//                     .collect_dependencies(out_deps).await?;
//             },
//             Dependency::Flags(_) => {},
//             Dependency::System(_) => {},
//         }
//         Ok(())
//     }
//
//     pub async fn hash(&self) -> Result<blake3::Hash, Boa<'_, BeaverError>> {
//         let mut hasher = blake3::Hasher::new();
//         match self {
//             Dependency::Target(tref) => {
//                 let target = self.get_target(tref).await?;
//                 hasher.update(0_u8.to_le_bytes().as_slice());
//                 hasher.update(target.id.unwrap().to_le_bytes().as_slice());
//                 hasher.update(target.projid.to_le_bytes().as_slice());
//             },
//             Dependency::Flags(flags) => {
//                 let flags = flags.get().await?;
//                 hasher.update(1_u8.to_le_bytes().as_slice());
//                 for cflag in &flags.cflags {
//                     hasher.update(cflag.as_bytes());
//                     hasher.update(0_u64.to_le_bytes().as_slice());
//                 }
//                 hasher.update(0_u64.to_le_bytes().as_slice());
//                 for flag in &flags.linker_flags {
//                     hasher.update(flag.as_bytes());
//                     hasher.update(0_u64.to_le_bytes().as_slice());
//                 }
//             },
//             Dependency::System(name) => {
//                 hasher.update(2_u8.to_le_bytes().as_slice());
//                 hasher.update(name.as_bytes());
//             }
//         }
//
//         Ok(hasher.finalize())
//     }
//
//     pub async fn ninja_name(&self) -> Result<Option<&str>, Boa<'_, BeaverError>> {
//         match self {
//             Dependency::Target(tref) => {
//                 let target = self.get_target(tref).await?;
//                 return Ok(Some(&target.ninja_name));
//             },
//             Dependency::Flags(_) => Ok(None),
//             Dependency::System(_) => Ok(None),
//         }
//     }
// }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PkgconfigFlagOption {
    PreferStatic,
    ExistsCflags,
    KeepSystemLibs,
    KeepSystemCflags,
    Pure,
    Shared,
    // MaximumTraverseDepth(i32),
    NoProvides,
    NoUninstalled,
    // WithPath(String),
    NoCache,
}

impl PkgconfigFlagOption {
    fn flag_into(&self, args: &mut Vec<&OsStr>) {
        match self {
            Self::PreferStatic => args.push(OsStr::new("--static")),
            Self::ExistsCflags => args.push(OsStr::new("--exists-cflags")),
            Self::KeepSystemLibs => args.push(OsStr::new("--keep-system-libs")),
            Self::KeepSystemCflags => args.push(OsStr::new("--keep-system-cflags")),
            Self::Pure => args.push(OsStr::new("--pure")),
            Self::Shared => args.push(OsStr::new("--shared")),
            Self::NoProvides => args.push(OsStr::new("--no-provides")),
            Self::NoUninstalled => args.push(OsStr::new("--no-uninstalled")),
            // Self::WithPath(p) => args.push(OsString::from(format!("--with-path={}", p))),
            Self::NoCache => args.push(OsStr::new("--no-cache")),
        }
    }

    pub fn parse(s: &str) -> crate::Result<Self> {
        match s {
            "prefer_static" | "prefer-static" | "static" => Ok(Self::PreferStatic),
            "exists-cflags" | "exists_cflags" => Ok(Self::ExistsCflags),
            "keep-system-libs" | "keep_system_libs" => Ok(Self::KeepSystemLibs),
            "keep-system-cflags" | "keep_system_cflags" => Ok(Self::KeepSystemCflags),
            "pure" => Ok(Self::Pure),
            "shared" => Ok(Self::Shared),
            "no-provides" | "no_provides" => Ok(Self::NoProvides),
            "no-uninstalled" | "no_uninstalled" => Ok(Self::NoUninstalled),
            "no-cache" | "no_cache" => Ok(Self::NoCache),
            _ => Err(BeaverError::InvalidPkgConfigOption(s.to_string()))
        }
    }
}
