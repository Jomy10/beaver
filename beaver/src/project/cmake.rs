use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::io::BufRead;
use std::{fs, io, thread};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Weak, mpsc};

use boar::{Boa, Boas, BoasStr};
use camino::{Utf8Path, Utf8PathBuf};
use cmake_file_api::objects::{CMakeFilesV1, CodeModelV2};
use dashmap::DashMap;
use itertools::Itertools;
use log::*;
use url::Url;
use utils::sync::OnceTake;

use crate::backend::{ninja, rules};
use crate::target::params::{ArtifactType, CStd, CxxStd, ExecutableArtifactType, Language, LibraryArtifactType};
use crate::{Beaver, BeaverError, tools};
use crate::lazy::Lazy;
use crate::project::traits::ProjectDetail;
use crate::target::{Executable, Library, Target, TargetArtifactData, TargetDetail} ;

// import_cmake "name", "path"

pub struct CMakeProject {
    parent: Weak<super::Project>,
    targets: Lazy<Vec<Arc<Target>>>,
}

impl super::Project {
    pub(crate) fn new_cmake(
        id: usize, name: Cow<'static, str>,
        base_dir: Utf8PathBuf, build_dir: Utf8PathBuf,
        init_targets: impl FnOnce(&super::Project) -> crate::Result<Vec<Arc<Target>>> + 'static
    ) -> Arc<Self> {
        Self::new(id, name, base_dir, build_dir, |proj| CMakeProject::new(proj, init_targets))
    }
}

impl CMakeProject {
    fn new(parent: Weak<super::Project>, init_targets: impl FnOnce(&super::Project) -> crate::Result<Vec<Arc<Target>>> + 'static) -> Box<dyn ProjectDetail + Send + Sync> {
        let parent2 = parent.clone();
        Box::new(Self {
            parent,
            targets: Lazy::new(move || init_targets(&parent2.upgrade().unwrap()))
        })
    }
}

impl ProjectDetail for CMakeProject {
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

#[derive(Debug, Default)]
pub(crate) struct CMakeCache {
    // Maps build directories to CMake file api configuration file
    config: DashMap<Utf8PathBuf, cmake_file_api::objects::codemodel_v2::Configuration>,
}

/// Prefix of probe targets -> they are used to get the linker flags from a CMake library and are
/// injected when configuring
const PROBE_PREFIX: &'static str = "_beaver_probe__";

/// ```mermaid
/// flowchart TD
///     URL --> LocalPath[source path]
///     LocalPath --> CMakeBuildFiles[CMake build files]
///     LocalPath --"one or many if cmake_flags differ"--> CMakeBuildFiles[CMake build files]
///     LocalPath --> CMakeBuildFiles[CMake build files output]
///     CMakeBuildFiles --> Project
///     CMakeBuildFiles --"can import many projects from same cmake repo (URL/source path)"--> Project
///     CMakeBuildFiles --> Project
/// ```
pub(crate) fn import_cmake_project(
    bvr: Arc<Beaver>,
    // cmake_cache: CMakeCache,
    // Uniquely identifies a CMake repo. This can be either a local path or a remote
    // path that is now resolved to a local path
    source_path: Utf8PathBuf,
    // The name of the project to import
    proj_name: String,
    // Output dir for external build systems
    build_files_dir: Utf8PathBuf,
    // Flags for configuring CMake
    cmake_flags: Vec<String>,
) -> impl FnOnce(usize) -> Arc<super::Project> {
    move |id| {
        // Stores the location of the build files in cache.
        // Combination of source path and flags => if configuration flags change, then the path
        // will also change and the cmake repo will be reconfigured.
        // This also means that old paths don't get cleaned up, this is usually fine. The user
        // can call clean to clean everything up.
        let entry = bvr.cache().get_or_set_external_build_dir(source_path, cmake_flags, || build_files_dir.join(format!("cmake_{}", uuid::Uuid::new_v4())));
        let source_path = &entry.key().0;
        let cmake_flags = entry.key().1.clone();
        let cmake_build_dir = entry.value();

        let bvr = bvr.clone();
        super::Project::new_cmake(id, proj_name.into(), source_path.clone(), cmake_build_dir.clone(), move |proj| {
            // Configure CMake if needed

            // Lock the entry. If we import the cmake repo more than once with the same config flags, but importing
            // different projects, then the other thread will wait here until this thread is done configuring cmake.
            let config_cache_entry = bvr.cmake_cache.config.entry(proj.build_dir().to_path_buf());

            match config_cache_entry {
                dashmap::Entry::Occupied(value) => get_targets_from_cmake_project(proj.id(), &proj.name(), None, proj.base_dir() /* source path */, proj.build_dir(), value.get(), false), // already configured
                dashmap::Entry::Vacant(value) => {
                    let config = configure_cmake_if_needed(&bvr, proj.base_dir(), proj.build_dir(), &cmake_flags)?;
                    let config = value.insert(config);
                    get_targets_from_cmake_project(proj.id(), &proj.name(), None /* TODO: if url */, proj.base_dir(), proj.build_dir(), config.value(), true)
                },
            }
        })
    }
}

fn run_cmake(
    bvr: &Beaver,
    source_path: &Utf8Path,
    destination_path: &Utf8Path,
    cmake_flags: &[String],
    extra_flags: &[&str]
) -> crate::Result<()> {
        let mut cmd = Command::new(tools::CMAKE.get().as_path());
        cmd.current_dir(destination_path);
        cmd.arg(format!("-DCMAKE_BUILD_TYPE={}", bvr.optimization_mode().cmake_name()));
        cmd.arg(format!("-DCMAKE_C_COMPILER={}", tools::CC.get().path));
        cmd.arg(format!("-DCMAKE_CXX_COMPILER={}", tools::CXX.get().path));
        // TODO: swift compiler?
        cmd.arg(format!("-DCMAKE_AR={}", tools::AR.get().path));
        cmd.args(cmake_flags);

        cmd.args(["-S", source_path.as_str()]);
        cmd.args(["-B", destination_path.as_str()]);
        cmd.args(["-G", "Ninja"]);

        cmd.args(extra_flags);

        cmd.stderr(Stdio::piped());
        cmd.stdout(Stdio::piped());

        info!("{:?}", cmd);

        let mut process = cmd.spawn().map_err(|err| BeaverError::io(err, format!("while configuring CMake repo {}", source_path)))?;

        let stdout = process.stdout.take().unwrap();
        let stderr = process.stderr.take().unwrap();

        thread::spawn(move || {
            let reader = io::BufReader::new(stdout);
            let mut lines = reader.lines();

            while let Some(line) = lines.next() {
                let line = line.unwrap();

                log::info!(target: "cmake", "{line}");
            }
        });

        let (stderr_tx, stderr_rx) = mpsc::channel();
        thread::spawn(move || {
            let reader = io::BufReader::new(stderr);
            let mut lines = reader.lines();

            while let Some(line) = lines.next() {
                let line = line.unwrap();

                log::warn!(target: "cmake", "{line}");
                _ = stderr_tx.send(line);
            }
        });

        let status = process.wait().map_err(|err| BeaverError::io(err, format!("while configuring CMake repo {}", source_path)))?;
        if !status.success() {
            return Err(BeaverError::CMakeConfigureFailed(source_path.to_path_buf(), stderr_rx.iter().join("\n")))
        }

        Ok(())
}

fn configure_cmake_if_needed(
    bvr: &Beaver,
    source_path: &Utf8Path,
    destination_path: &Utf8Path,
    cmake_flags: &[String]
) -> crate::Result<cmake_file_api::objects::codemodel_v2::Configuration> {
    let cache = bvr.cache();

    let dest_exist = create_if_not_exist(destination_path)?;

    // Make requests
    let api_dir = destination_path.join(".cmake/api/v1");
    let reply_dir = api_dir.join("reply");
    let query_dir = api_dir.join("query");
    let codemodel_req = query_dir.join("codemodel-v2");
    let cmake_files_req = query_dir.join("cmakeFiles-v1");

    create_if_not_exist(query_dir)?;
    let codemodel_req_exist = touch_if_not_exist(&codemodel_req)?;
    let cmake_files_req_exist = touch_if_not_exist(&cmake_files_req)?;

    let cmake_files_changed = cache.external_build_files_changed(destination_path)?;

    // NOTE: don't need to check flags -> has already been checked by the get_or_set_external_build_dir
    let reconfigure = !dest_exist || !codemodel_req_exist || !cmake_files_req_exist || !reply_dir.exists()
        || cmake_files_changed;

    if reconfigure {
        trace!("Reconfiguring CMake repo {}", source_path);

        let probe_base_dir = destination_path.join(".beaver");
        create_if_not_exist(&probe_base_dir)?;

        let probe_mod_path = write_probe_mod(&probe_base_dir)?;

        run_cmake(
            bvr, source_path, destination_path, cmake_flags,
            &[&format!("-DCMAKE_PROJECT_INCLUDE={}", &probe_mod_path)]
        )?;
    }

    trace!("CMake importer: reading queries");

    // Read query replies
    let reader = cmake_file_api::reply::Reader::from_build_dir(&destination_path)?;

    if reconfigure {
        trace!("CMake importer: storing files in cache");
        let cmake_files: CMakeFilesV1 = reader.read_object()?;
        let inputs = cmake_files.inputs.into_iter()
            .map(|input| source_path.join(input.path.to_str().unwrap()))
            .unique();
        cache.insert_or_set_external_build_files(destination_path.to_path_buf(), inputs)?;
    }

    trace!("CMake importer: reading codemodel");

    let codemodel: CodeModelV2 = reader.read_object()?;
    let Some(cmake_config) = codemodel.configurations.into_iter().find(|config| {
        config.name == bvr.optimization_mode().cmake_name()
    }) else {
        return Err(BeaverError::CMakeMissingConfig(bvr.optimization_mode().cmake_name()));
    };

    Ok(cmake_config)
}

fn create_if_not_exist<P: AsRef<Path>>(p: P) -> crate::Result<bool> {
    let p = p.as_ref();
    let exist = p.exists();
    if !exist {
        fs::create_dir_all(p)
            .map_err(|err| BeaverError::io(err, format!("while creating CMake directory {}", p.display())))?;
    }
    Ok(exist)
}

fn touch_if_not_exist<P: AsRef<Path>>(p: P) -> crate::Result<bool> {
    let p = p.as_ref();
    let exist = p.exists();
    if !exist {
        fs::File::create(p)
            .map_err(|err| BeaverError::io(err, format!("while creating CMake query file {}", p.display())))?;
    }
    Ok(exist)
}

const PROBE_MODULE: &'static str = const_format::concatcp!(
r#"# Injected by beaver
# CMAKE_PROJECT_INCLUDE added -> runs after every project() call

get_property(_beaver_done GLOBAL PROPERTY BEAVER_PROBE_INSTALLED)
if (_beaver_done)
    return()
endif()
set_property(GLOBAL PROPERTY BEAVER_PROBE_INSTALLED TRUE)
set(BEAVER_PROBE_DIR "${CMAKE_CURRENT_LIST_DIR}" CACHE INTERNAL "")
set(BEAVER_PROBE_PREFIX ""#, PROBE_PREFIX, r#"" CACHE INTERNAL "")

function(beaver_probe_dir dir main)
    get_property(_targets DIRECTORY "${dir}" PROPERTY BUILDSYSTEM_TARGETS)
    foreach(_t IN LISTS _targets)
        get_target_property(_type ${_t} TYPE)
        if(_type STREQUAL "STATIC_LIBRARY" OR _type STREQUAL "SHARED_LIBRARY")
            add_executable(${BEAVER_PROBE_PREFIX}${_t} EXCLUDE_FROM_ALL "${main}")
            target_link_libraries(${BEAVER_PROBE_PREFIX}${_t} PRIVATE ${_t})
        endif()
    endforeach()
    get_property(_subs DIRECTORY "${dir}" PROPERTY SUBDIRECTORIES)
    foreach(_s IN LISTS _subs)
        beaver_probe_dir("${_s}" "${main}")
    endforeach()
endfunction()

function(beaver_probe_all)
    get_property(_langs GLOBAL PROPERTY ENABLED_LANGUAGES)
    list(FIND _langs C _c)
    list(FIND _langs CXX _cxx)
    if (NOT _c EQUAL -1)
        set(_main "${BEAVER_PROBE_DIR}/main.c")
    elseif (NOT _cxx EQUAL -1)
        set(_main "${BEAVER_PROBE_DIR}/main.cpp")
    else()
        message(WARNING "beaver: neither C nor CXX enabled, cannot probe linker flags")
        return()
    endif()
    beaver_probe_dir("${CMAKE_SOURCE_DIR}" "${_main}")
endfunction()

cmake_language(DEFER CALL beaver_probe_all)
"#
);

/// Write the probe mod, this is necessary to be able to link to a library in CMake and get all its
/// linker flags. The CMake File API does not expose the linker flags needed to link against a library.
///
/// Returns the path to the probe.cmake file for use in -DCMAKE_PROJECT_INCLUDE={path}
fn write_probe_mod(base_dir: &Utf8Path) -> crate::Result<Utf8PathBuf> {
    let main_c = base_dir.join("main.c");
    let main_cpp = base_dir.join("main.cpp");
    let probe_cmake = base_dir.join("probe.cmake");

    fs::write(main_c, "int main(void) { return 0; }\n").map_err(|err| BeaverError::io(err, "while writing CMake probe module"))?;
    fs::write(main_cpp, "int main(void) { return 0; }\n").map_err(|err| BeaverError::io(err, "while writing CMake probe module"))?;
    fs::write(&probe_cmake, PROBE_MODULE).map_err(|err| BeaverError::io(err, "while writing CMake probe module"))?;
    Ok(probe_cmake)
}

fn get_targets_from_cmake_project(
    projid: usize,
    proj_name: &str,
    homepage: Option<Url>,
    source_path: &Utf8Path,
    destination_path: &Utf8Path,
    cmake_config: &cmake_file_api::objects::codemodel_v2::Configuration,
    reconfigured: bool
) -> crate::Result<Vec<Arc<Target>>> {
    let projects = &cmake_config.projects;
    let Some(proj) = projects.iter().find(|proj| proj.name == proj_name) else {
        return Err(BeaverError::CMakeProjectNotFound {
            source_path: source_path.to_path_buf(),
            expected_proj: proj_name.to_string(),
            available_projs: projects.iter().map(|proj| proj.name.clone()).collect_vec()
        });
    };

    let mut targets = Vec::new();
    for target_index in proj.target_indexes.iter() {
        let target = &cmake_config.targets[*target_index];

        if target.name.starts_with(PROBE_PREFIX) {
            // These are probe targets created by beaver to get linker flags for libraries
            // We don't import these, but simply use them to import the targets they are probing
            continue;
        }

        let target = match target.type_name.as_str() {
            "STATIC_LIBRARY" => {
                get_library(projid, proj_name, homepage.clone(), cmake_config, target, LibraryArtifactType::Staticlib, destination_path)?
            },
            "SHARED_LIBRARY" => {
                get_library(projid, proj_name, homepage.clone(), cmake_config, target, LibraryArtifactType::Dynlib, destination_path)?
            },
            "EXECUTABLE" => {
                get_executable(projid, proj_name, homepage.clone(), target, destination_path)?
            },
            name => {
                if reconfigured {
                    warn!("CMake target type '{}' will not be mapped to a target (currently unsupported) ({} not imported)", name, target.name);
                }
                continue
            }
        };

        let Some(mut target) = target else { continue };
        target.id = Some(targets.len());
        targets.push(Arc::new(target));
    }

    Ok(targets)
}

fn get_executable(
    projid: usize,
    proj_name: &str,
    homepage: Option<Url>,
    target: &cmake_file_api::objects::codemodel_v2::Target,
    build_dir: &Utf8Path
) -> crate::Result<Option<Target>> {
    if target.artifacts.len() != 1 {
        if target.artifacts.len() == 0 {
            warn!("{} is not supported because it has not artifacts", target.name);
        } else {
            warn!("{} is not imported because it has multiple artifacts. Please open an issue on GitHub (artifacts are: {:?})", target.name, target.artifacts);
        }
        return Ok(None);
    }

    let target_ninja_name = Arc::new(format!("{}:{}", proj_name, target.name));

    let artifact_path = build_dir.join(target.artifacts[0].path.to_str().unwrap());
    let artifact_ninja_name = Arc::new(format!("{}:{}", target_ninja_name, ExecutableArtifactType::Executable));
    let artifact_path_str: BoasStr<'static> = Boas::Arc(Arc::new(artifact_path.to_string()));

    Ok(Some(Target {
        id: None,
        projid,
        name: target.name.clone().into(),
        version: None,
        description: None,
        homepage,
        license: None,
        language: None,
        detail: TargetDetail::Executable(Executable {  }),
        artifacts: HashMap::from([(
            ArtifactType::Executable(ExecutableArtifactType::Executable),
            TargetArtifactData {
                ninja_name: artifact_ninja_name.clone(),
                path: artifact_path,
            }
        )]),
        dependencies: Vec::new(),
        ninja_name: target_ninja_name.clone(),
        ninja_fragment: OnceTake::new(Box::new(move |_, target, _| {
            let ninja_rule = rules::NINJA.get();
            let build_dir = target.build_dir.as_ref().unwrap();
            Ok(ninja::Fragment {
                rules: vec![ninja_rule.into()],
                builds: vec![
                    ninja::BuildStmt {
                        outputs: [artifact_path_str.clone()].into(),
                        implicit_outputs: &[],
                        rule: ninja_rule.name.clone(),
                        inputs: [].into(),
                        implicit: [].into(),
                        order_only: &[],
                        vars: [
                            ("ninjaBaseDir".into(), build_dir.to_string().into()),
                            ("ninjaFile".into(), build_dir.join("build.ninja").into_string().into()),
                            ("targets".into(), target.name().clone())
                        ].into()
                    },
                    ninja::BuildStmt::phony(target_ninja_name.into(), [artifact_path_str].into())
                ],
            })
        })),
        build_dir: Some(build_dir.to_path_buf()),
        socket_callback: None,
    }))
}

/// Returns if target can't be imported and is ignored
fn get_library(
    projid: usize,
    proj_name: &str,
    homepage: Option<Url>,
    // The ninja command to call to make this project
    cmake_config: &cmake_file_api::objects::codemodel_v2::Configuration,
    target: &cmake_file_api::objects::codemodel_v2::Target,
    artifact_type: LibraryArtifactType,
    build_dir: &Utf8Path
) -> crate::Result<Option<Target>> {
    if target.artifacts.len() != 1 {
        if target.artifacts.len() == 0 {
            warn!("{} is not supported because it has no artifacts", target.name);
        } else {
            warn!("{} is not imported because it has multiple artifacts. Please open an issue/pull request on GitHub (artifacts are: {:?})", target.name, target.artifacts);
        }
        return Ok(None);
    }

    let ninja_name = Arc::new(format!("{}:{}", proj_name, target.name));

    let artifact_path = build_dir.join(target.artifacts[0].path.to_str().unwrap());

    // The probe executable of the library created by `PROBE_MODULE`. Without it the linker flags and the
    // public cflags of the library are unknown, so the target is not imported.
    let probe_name = format!("{PROBE_PREFIX}{}", target.name);
    let Some(probe) = cmake_config.targets.iter().find(|t| t.name == probe_name) else {
        warn!("CMake target {} is not imported: it has no probe target. It was probably created after the probe module ran (e.g. in a deferred call) or the project was configured without the probe module.", target.name);
        return Ok(None);
    };

    // The probe is compiled like a consumer of the library: its compile groups only contain the include
    // directories, frameworks and defines that are public (e.g. `target_include_directories(foo PUBLIC ...)`),
    // not the private ones of the library itself.
    let cflags_groups = &probe.compile_groups;

    let mut min_c_std = None;
    let mut min_cxx_std = None;
    let mut cflags = Vec::new();
    let mut framework_flags = Vec::new();

    for compile_group in cflags_groups.iter() {
        cflags.extend(
            compile_group.defines().iter().map(|def| format!("-D{}", def))
                .chain(compile_group.includes.iter().map(|incl| format!("{}{}", if incl.is_system { "-isystem" } else { "-I" }, incl.path.display() /* absolute path */)))
        );

        // Frameworks are listed as their bundles (`…/Name.framework`), `-F` takes the directory containing them.
        // Framework search paths can also be compile options of the group, e.g. of linked framework targets.
        for framework in &compile_group.frameworks {
            let flag = format!("{}{}", if framework.is_system { "-iframework" } else { "-F" }, framework.path.parent().unwrap_or(&framework.path).display());
            if !framework_flags.contains(&flag) { framework_flags.push(flag); }
        }
        for flag in compile_group.flags() {
            if (flag.starts_with("-F") || flag.starts_with("-iframework")) && !framework_flags.contains(&flag) {
                framework_flags.push(flag);
            }
        }
    }
    cflags.extend(framework_flags);

    for compile_group in target.compile_groups.iter() {
        let Some(cg_lang) = Language::parse(&compile_group.language) else {
            warn!("Couldn't parse CMake compile group language {:?} (ignoring language standard if set for this compile group)", compile_group.language);
            continue;
        };

        if let Some(std) = compile_group.language_standard.as_ref() {
            match cg_lang {
                Language::C | Language::OBJC => if let Some(std) = CStd::parse(&std.standard) {
                    min_c_std = Some(min_c_std.map(|o: CStd| o.max(&std)).unwrap_or(std));
                } else {
                    warn!("Couldn't parse CMake target C-standard {:?}", std);
                },
                Language::CXX | Language::OBJCXX => if let Some(std) = CxxStd::parse(&std.standard) {
                    min_cxx_std = Some(min_cxx_std.map(|o: CxxStd| o.max(&std)).unwrap_or(std));
                } else {
                    warn!("Couldn't parse CMake target C++-standard {:?}", std);
                },
                _ => warn!("Did not expect a language standard for {} in CMake target", cg_lang)
            }
        }
    }

    let (language, linker_flags) = get_linker_flags_from_probe(probe, target, cmake_config, build_dir)?;
    let artifact_path_str: BoasStr<'static> = Boas::Arc(Arc::new(artifact_path.to_string()));

    Ok(Some(Target {
        id: None,
        projid,
        name: target.name.clone().into(),
        version: None,
        description: None,
        homepage,
        license: None,
        language,
        detail: TargetDetail::Library(Library {
            cflags: Box::new(cflags),
            linker_flags: Box::new(linker_flags),
            min_cstd: min_c_std,
            min_cxxstd: min_cxx_std,
        }),
        artifacts: HashMap::from([(ArtifactType::Library(artifact_type), TargetArtifactData {
            ninja_name: Arc::new(format!("{}:{}", ninja_name, artifact_type)),
            path: artifact_path,
        })]),
        dependencies: Vec::new(),
        ninja_fragment: OnceTake::new(Box::new(|_bvr, target, _project_base_path| {
            let ninja_rule = Boa::Borrowed(rules::NINJA.get());
            let ninja_rule_name = ninja_rule.name.clone();
            let build_dir = target.build_dir.as_ref().unwrap();
            Ok(ninja::Fragment {
                rules: vec![ninja_rule],
                builds: vec![
                    ninja::BuildStmt {
                        rule: ninja_rule_name.clone(),
                        outputs: [artifact_path_str.clone()].into(),
                        inputs: [].into(),
                        implicit: [].into(),
                        implicit_outputs: &[],
                        order_only: &[],
                        vars: Boa::Owned(vec![
                            ("ninjaBaseDir".into(), build_dir.to_string().into()),
                            ("ninjaFile".into(), build_dir.join("build.ninja").into_string().into()),
                            ("targets".into(), target.name().clone())
                        ]),
                    },
                    ninja::BuildStmt::phony(target.name().clone(), [artifact_path_str].into())
                ],
            })
        })),
        ninja_name: ninja_name.clone(),
        build_dir: Some(build_dir.to_path_buf()),
        socket_callback: None,
    }))
}

/// Linker flags needed to link against the CMake library `target`. The library itself is not included, it is
/// linked by its artifact.
/// Also returns the language of the toolchain CMake uses to link a consumer of the library, `None` if it can't be parsed.
///
/// The file api has no link information for static libraries, so the link command line of the probe executable
/// (see `PROBE_MODULE`) is used: it is the command line of a consumer of the library. All fragments are taken
/// regardless of their role: `-l` options are reported as "flags", rpaths as "libraries" and framework
/// directories as "frameworkPath". Object files and the output are not part of the fragments.
fn get_linker_flags_from_probe(
    // The probe executable of `target` created by `PROBE_MODULE`
    probe: &cmake_file_api::objects::codemodel_v2::Target,
    target: &cmake_file_api::objects::codemodel_v2::Target,
    cmake_config: &cmake_file_api::objects::codemodel_v2::Configuration,
    build_dir: &Utf8Path
) -> crate::Result<(Option<Language>, Vec<String>)> {
    let Some(link) = probe.link.as_ref() else { return Ok((None, Vec::new())); };

    // Targets of the CMake project are on the link command line as their artifact, relative to its build directory
    let project_artifacts: HashSet<&str> = cmake_config.targets.iter()
        .flat_map(|t| t.artifacts.iter().filter_map(|a| a.path.to_str()))
        .collect();
    // The library itself is one of them, e.g. `sub/libfoo.a`
    let lib = target.artifacts[0].path.to_str().unwrap();

    let mut flags = Vec::new();
    for frag in link.command_fragments.iter() {
        let Some(parts) = shlex::split(&frag.fragment) else {
            return Err(BeaverError::CMakeCommandFragmentsShlexFailed(frag.fragment.clone()));
        };

        flags.extend(parts.into_iter().filter(|part| part.as_str() != lib).map(|part| {
            // Targets of the CMake project are relative to its build directory
            if project_artifacts.contains(part.as_str()) {
                build_dir.join(part).to_string()
            } else {
                part
            }
        }));
    }

    let Some(language) = Language::parse(&link.language) else {
        warn!("Could not determine language for CMake target {}. Ignoring the language {}", target.name, link.language);
        return Ok((None, flags));
    };

    Ok((Some(language), flags))
}
