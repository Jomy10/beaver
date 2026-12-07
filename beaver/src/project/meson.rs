use std::borrow::Cow;
use std::collections::HashMap;
use std::{cmp, fs, io};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Weak};

use camino::{Utf8Path, Utf8PathBuf};
use itertools::Itertools;
use log::{info, trace, warn};
use pkgconfig_parser::PkgConfig;
use utils::sync::OnceTake;

use crate::backend::{ninja, rules};
use crate::project::utils::log_cmd_out;
use crate::target::params::{ArtifactType, ExecutableArtifactType, IntoPublicFlags, Language, LibraryArtifactType, Version};
use crate::{Beaver, BeaverError, tools};
use crate::lazy::Lazy;
use crate::project::traits::ProjectDetail;
use crate::target::{Executable, Library, Target, TargetArtifactData, TargetDetail};

pub struct MesonProject {
    parent: Weak<super::Project>,
    targets: Lazy<Vec<Arc<Target>>>,
}

impl super::Project {
    pub fn new_meson(
        id: usize, name: Cow<'static, str>,
        base_dir: Utf8PathBuf, build_dir: Utf8PathBuf,
        init_targets: impl FnOnce(&super::Project) -> crate::Result<Vec<Arc<Target>>> + 'static
    ) -> Arc<Self> {
        Self::new(id, name, base_dir, build_dir, |proj| MesonProject::new(proj, init_targets))
    }
}

impl MesonProject {
    fn new(parent: Weak<super::Project>, init_targets: impl FnOnce(&super::Project) -> crate::Result<Vec<Arc<Target>>> + 'static) -> Box<dyn ProjectDetail + Send + Sync> {
        let parent2 = parent.clone();
        Box::new(Self {
            parent,
            targets: Lazy::new(move || init_targets(&parent2.upgrade().unwrap()))
        })
    }
}

impl ProjectDetail for MesonProject {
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

// #[self_referencing]
// struct OwnedPkgConfig {
//     file: Utf8PathBuf,
//     data: String,
//     #[borrows(data)]
//     pkg_config: pkgconfig_parser::Result<pkgconfig_parser::PkgConfig<'static> >
// }
//
// impl std::fmt::Debug for OwnedPkgConfig {
//     fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
//         self.with_pkg_config(|pkg_config| {
//             std::fmt::Debug::fmt(pkg_config, f)
//         })
//     }
// }

/// similar to CMake
pub(crate) fn import_meson_project(
    bvr: Arc<Beaver>,
    source_path: Utf8PathBuf,
    proj_name: Option<Cow<'static, str>>,
    build_files_dir: Utf8PathBuf,
    meson_flags: Vec<String>,
    additional_file_dependencies: Vec<Utf8PathBuf>
) -> impl FnOnce(usize) -> crate::Result<Arc<super::Project>> {
    move |id| {
        let entry = bvr.cache().get_or_set_external_build_dir(source_path, meson_flags, || build_files_dir.join(format!("meson_{}", uuid::Uuid::new_v4())));
        let source_path = &entry.key().0;
        let meson_flags = entry.key().1.clone();
        let meson_build_dir = entry.value();

        if let Some(proj_name) = proj_name {
            let bvr = bvr.clone();
            let source_path = source_path.clone();
            let meson_build_dir = meson_build_dir.clone();
            Ok(super::Project::new_meson(id, proj_name, source_path.clone(), meson_build_dir.clone(), move |proj| {
                let (proj_name, targets) = configure_meson_if_needed(id, &bvr, &source_path, &meson_build_dir, meson_flags, additional_file_dependencies)?;
                if &proj_name != proj.name() {
                    info!("Imported meson project {} does not match the defined project {}", proj.name(), proj_name);
                }
                Ok(targets)
            }))
        } else {
            let (proj_name, targets) = configure_meson_if_needed(id, &bvr, source_path, meson_build_dir, meson_flags, additional_file_dependencies)?;
            Ok(super::Project::new_meson(id, proj_name, source_path.clone(), meson_build_dir.clone(), move |_| Ok(targets)))
        }
    }
}

/// Returns (project name, targets)
fn configure_meson_if_needed(
    projid: usize,
    bvr: &Beaver,
    source_path: &Utf8Path,
    build_dir: &Utf8Path,
    config_args: Arc<Vec<String>>,
    add_file_deps: Vec<Utf8PathBuf>
) -> crate::Result<(Cow<'static, str>, Vec<Arc<Target>>)> {
    let reconfigured = meson_configure(
        bvr,
        &source_path,
        build_dir,
        config_args.iter().map(|v| v.as_str()),
        add_file_deps.iter().map(|v| v.as_ref())
    )?;

    let meson_info = build_dir.join("meson-info");

    trace!("Meson importer: storing cache");
    let buildsystem_files_path = meson_info.join("intro-buildsystem_files.json");
    let buildsystem_files_file = fs::File::open(&buildsystem_files_path)
        .map_err(|err| BeaverError::io(err, format!("reading {} (meson build system)", buildsystem_files_path)))?;
    let buildsystem_files: Vec<String> = serde_json::from_reader(io::BufReader::new(buildsystem_files_file))
        .map_err(|err| BeaverError::MesonParse(err))?;

    bvr.cache().insert_or_set_external_build_files(
        build_dir.to_path_buf(),
        buildsystem_files.iter().map(|p| Utf8PathBuf::from(p))
            .chain(add_file_deps.into_iter())
    )?;

    trace!("Meson importer: retrieving project");

    let project_info_file = fs::File::open(meson_info.join("intro-projectinfo.json"))
        .map_err(|err| BeaverError::io(err, "while opening intro-projectinfo.json (meson build system)"))?;
    let project_info: ProjectInfo = serde_json::from_reader(io::BufReader::new(project_info_file))
        .map_err(|err| BeaverError::MesonParse(err))?;

    let version = Version::parse(Cow::Owned(project_info.version));

    trace!("Meson importer: retrieving targets");

    let targets_file = fs::File::open(meson_info.join("intro-targets.json"))
        .map_err(|err| BeaverError::io(err, "while opening intro-targets.json (meson build system)"))?;
    let targets_info: Vec<TargetInfo> = serde_json::from_reader(io::BufReader::new(targets_file))
        .map_err(|err| BeaverError::MesonParse(err))?;
    let mut targets = targets_info.into_iter()
        .filter_map(|target_info| {
            let language = target_info.target_sources.iter()
                .find_map(|source| match source {
                    TargetSource::Source(source) => Some(&source.language),
                    _ => None
                }).map(|language| if language == "unknown" { Language::C } else { Language::parse(&language.as_str()).expect(&format!("Invalid language '{}'", language)) })
                .unwrap_or(Language::C);

            match target_info.ty.as_str() {
                "executable" => parse_exe(projid, target_info, version.clone(), language, &project_info.descriptive_name, build_dir.to_path_buf()).map(Ok),
                "static library" => parse_lib(LibraryArtifactType::Staticlib, projid, target_info, version.clone(), language, &project_info.descriptive_name, build_dir.to_path_buf()).transpose(),
                "shared library" => parse_lib(LibraryArtifactType::Dynlib, projid, target_info, version.clone(), language, &project_info.descriptive_name, build_dir.to_path_buf()).transpose(),
                _ => {
                    if reconfigured {
                        warn!("Unsupported meson target type {}", target_info.ty);
                    }
                    None
                }
            }
        })
        .collect::<crate::Result<Vec<Target>>>()?;

    let mut to_remove = Vec::new();
    for (i1, t1) in targets.iter().enumerate() {
        for (i2, t2) in targets.iter().enumerate() {
            if i1 == i2 { continue }

            if t1.name() == t2.name() {
                to_remove.push(cmp::max(i1, i2))
            }
        }
    }

    for i in to_remove.into_iter().rev() {
        let target = targets.remove(i);
        warn!("Didn't import target {} ({:?}) because it is already defined.", target.name(), target.artifacts().next().unwrap());
    }

    let targets = targets.into_iter()
        .enumerate()
        .map(|(i, mut target)| {
            target.id = Some(i);
            Arc::new(target)
        })
        .collect_vec();

    Ok((project_info.descriptive_name.into(), targets))
}

fn parse_lib(artifact_ty: LibraryArtifactType, projid: usize, target: TargetInfo, version: Version, language: Language, proj_name: &str, build_dir: Utf8PathBuf) -> crate::Result<Option<Target>> {
    let mut description = None;
    let pc_path = build_dir.join("meson-uninstalled").join(format!("{}-uninstalled.pc", target.name));
    let (cflags, linker_flags): (Box<dyn IntoPublicFlags + 'static>, Box<dyn IntoPublicFlags + 'static>) = if !pc_path.exists() {
        warn!("Meson library {} does not have a pkg-config. Linking may not work.", target.name);
        (Box::new(std::iter::empty()), Box::new(std::iter::empty()))
    } else {
        let pc = fs::read_to_string(&pc_path).map_err(|err| BeaverError::io(err, format!("while reading pkg-config file {}", pc_path)))?;
        let pkg_config = PkgConfig::parse(&pc).map_err(|err| BeaverError::MesonPkgConfigFailed(target.name.clone(), err))?;
        description = pkg_config.description().clone().map(|v| v.to_string());
        (
            Box::new(pkg_config.cflags()
                .as_ref()
                .map(|v| shlex::split(&v).ok_or_else(|| BeaverError::MesonPkgConfigShlexFailed("cflags", target.name.clone(), v.to_string())))
                .transpose()?
                .unwrap_or_else(Vec::new)),
            Box::new(pkg_config.libs()
                .as_ref()
                .map(|v| shlex::split(&v).ok_or_else(|| BeaverError::MesonPkgConfigShlexFailed("libs", target.name.clone(), v.to_string())))
                .transpose()?
                .unwrap_or_else(Vec::new))
        )
    };

    Ok(parse_target(
        ArtifactType::Library(artifact_ty),
        description,
        projid, target, version, language, proj_name, build_dir.to_path_buf(),
        TargetDetail::Library(Library {
            cflags,
            linker_flags,
            min_cstd: None,
            min_cxxstd: None,
        })
    ))
}

fn parse_exe(projid: usize, target: TargetInfo, version: Version, language: Language, proj_name: &str, build_dir: Utf8PathBuf) -> Option<Target> {
    parse_target(
        ArtifactType::Executable(ExecutableArtifactType::Executable),
        None,
        projid, target, version, language, proj_name, build_dir.to_path_buf(),
        TargetDetail::Executable(Executable {})
    )
}

fn parse_target<'a>(artifact_type: ArtifactType, description: Option<String>, projid: usize, target: TargetInfo, version: Version, language: Language, proj_name: &str, build_dir: Utf8PathBuf, target_detail: TargetDetail) -> Option<Target> {
    trace!("Meson importer: importing executable {}", target.name);

    let Some(target_filename) = target.filename.first() else {
        return None;
    };
    let artifact = Utf8PathBuf::from(target_filename);
    let artifact_str = artifact.to_string();

    let ninja_name = format!("{}:{}", proj_name, target.name);

    let target = Target {
        id: None,
        projid,
        name: target.name.into(),
        version: Some(version),
        description,
        homepage: None,
        license: None,
        language: Some(language),
        artifacts: HashMap::from_iter([(
            artifact_type,
            TargetArtifactData {
                ninja_name: Arc::new(format!("{}:{}", ninja_name, artifact_type)),
                path: artifact,
            }
        )]),
        dependencies: Vec::new(),
        ninja_name: Arc::new(ninja_name),
        build_dir: Some(build_dir),
        socket_callback: None,
        detail: target_detail,
        ninja_fragment: OnceTake::new(Box::new(move |_bvr, target, _source_dir| {
            let meson_rule = rules::MESON.get();
            let build_dir = target.build_dir.as_ref().unwrap();
            Ok(ninja::Fragment {
                rules: vec![meson_rule.into()],
                builds: vec![
                    ninja::BuildStmt {
                        outputs: [artifact_str.clone().into()].into(),
                        implicit_outputs: &[],
                        rule: meson_rule.name.clone(),
                        inputs: [].into(),
                        implicit: [].into(),
                        order_only: &[],
                        vars: [
                            ("mesonBuildDir".into(), build_dir.to_string().into()),
                            ("target".into(), target.name().clone()),
                        ].into()
                    },
                    ninja::BuildStmt::phony(target.ninja_name.clone().into(), [artifact_str.into()].into())
                ],
            })
        }))
    };

    return Some(target);
}

fn meson_configure<'a>(
    bvr: &Beaver,
    base_dir: &Utf8Path,
    build_dir: &Utf8Path,
    config_args: impl Iterator<Item = &'a str>,
    add_file_deps: impl Iterator<Item = &'a Utf8Path>,
) -> crate::Result<bool> {
    let build_dir_exist = create_if_not_exist(build_dir)?;
    let build_files_changed = bvr.cache().external_build_files_changed(build_dir)?;
    let add_files_were_present = bvr.cache().external_build_files_present(build_dir, add_file_deps)?;

    let reconfigure = !build_dir_exist || build_files_changed || !add_files_were_present;

    if reconfigure {
        trace!("Reconfiguring Meson project at {}", base_dir);

        let mut cmd = Command::new(tools::MESON.get());
        cmd.current_dir(base_dir);
        cmd.args([
            "setup",
            "--reconfigure",
            "--wipe",
            build_dir.as_str(),
            base_dir.as_str()
        ]);
        cmd.arg(format!("-Db_colorout={}", if bvr.color_enabled() { "always" } else { "never" }));
        cmd.args(config_args);

        cmd.stderr(Stdio::piped());
        cmd.stdout(Stdio::piped());

        info!("{:?}", cmd);

        let mut proc = cmd.spawn().map_err(|err| BeaverError::io(err, "while running meson"))?;
        let stderr_rx = log_cmd_out(&mut proc, "meson");

        let status = proc.wait().map_err(|err| BeaverError::io(err, "while running meson"))?;
        if !status.success() {
            return Err(BeaverError::MesonConfigureFailed(base_dir.to_path_buf(), stderr_rx.iter().join("\n")));
        }
    }

    Ok(reconfigure)
}

fn create_if_not_exist<P: AsRef<Path>>(p: P) -> crate::Result<bool> {
    let p = p.as_ref();
    let exist = p.exists();
    if !exist {
        fs::create_dir_all(p)
            .map_err(|err| BeaverError::io(err, format!("while creating Meson directory {}", p.display())))?;
    }
    Ok(exist)
}

#[derive(serde::Deserialize)]
struct ProjectInfo {
    version: String,
    descriptive_name: String,
    // currently unused:
    // license: Vec<String>,
    // license_files: Vec<String>,
    // subproject_dir: String,
    // subprojects: Vec<String>,
}

// TODO: dependencies?
#[derive(serde::Deserialize, Debug)]
struct TargetInfo {
    name: String,
    #[serde(rename = "type")]
    ty: String,
    #[allow(unused)]
    defined_in: String,
    filename: Vec<String>,
    #[allow(unused)]
    build_by_default: bool,
    target_sources: Vec<TargetSource>
}

#[derive(serde::Deserialize, Debug)]
#[serde(untagged)]
enum TargetSource {
    Source(TargetSourceSource),
    #[allow(unused)]
    Linker(TargetSourceLinker),
    #[allow(unused)]
    Any(serde_json::Value)
}

// I didn't know what to name this
#[derive(serde::Deserialize, Debug)]
struct TargetSourceSource {
    language: String,
    // ...
}

#[derive(serde::Deserialize, Debug)]
#[allow(unused)]
struct TargetSourceLinker {
    linker: String,
    parameters: Vec<String>,
}
