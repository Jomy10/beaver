use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use boar::{Boa, BoaVec, Boas, BoasStr};
use camino::Utf8Path;
use log::warn;
use target_lexicon::OperatingSystem;
use url::Url;
use utils::sync::OnceTake;

use crate::backend::{ninja, rules};
use crate::platform::dynlib_linker_flags_for_os;
use crate::target::flag_writer::{FlagWriter, StringFlagWriter};
use crate::tools::target_triple;
use crate::{BeaverError, target, tools};
use crate::project::Project;
use crate::target::params::{ArtifactType, CObjectType, CStd, CflagsAndHeaders, CxxStd, ExecutableArtifactType, Flags, Language, LibraryArtifactType, Version};
use crate::target::{Dependency, FragmentFn, Target, TargetArtifactData, TargetDetail, TargetType, check_language};

// C TARGET //
impl Target {
    pub fn new_c(
        project: &Project,

        target_type: TargetType,

        name: BoasStr<'static>,
        version: Option<Version>,
        description: Option<String>,
        homepage: Option<Url>,
        license: Option<Vec<String>>,

        language: Language,
        cflags: Flags,
        linker_flags: Flags,
        headers: Flags,
        artifacts: Vec<ArtifactType>,
        dependencies: Vec<Dependency>,
        sources: impl FnOnce(&Path) -> Result<Vec<PathBuf>, BeaverError> + Send + 'static,
        min_c_std: Option<CStd>,
        min_cxx_std: Option<CxxStd>,
        objc_arc: bool
    ) -> crate::Result<Target> {
        check_language(&[Language::C, Language::CXX, Language::OBJC, Language::OBJCXX], &language, &name, &project.name, "C")?;

        let project_name = &project.name;
        let projid = project.id();
        let ninja_name = format!("{}:{}", project_name, name);

        let cflags = Arc::new(cflags);
        let linker_flags = Arc::new(linker_flags);
        let public_headers: Vec<String> = headers.public.iter()
            .map(|h| project.base_dir.join(h))
            .map(|p| format!("-I{p}"))
            .collect();
        let headers: Vec<String> = headers.private.iter()
            .map(|h| project.base_dir.join(h))
            .map(|p| format!("-I{p}"))
            .chain(public_headers.iter().cloned())
            .collect();

        let build_dir = project.build_dir().join(name.as_ref());
        let artifact_dir = build_dir.join("artifacts");
        let artifacts = artifacts.into_iter().map(|a| Ok((a, TargetArtifactData {
            ninja_name: Arc::new(format!("{ninja_name}:{a}")),
            path: artifact_dir.join(a.file_name(&name)?)
        }))).collect::<crate::Result<Vec<(ArtifactType, TargetArtifactData)>>>()?;

        Ok(Target {
            id: None,
            projid,
            name,
            version,
            description,
            homepage,
            license,
            language: Some(language),
            detail: match target_type {
                TargetType::Library => TargetDetail::Library(target::Library {
                    cflags: Box::new(CflagsAndHeaders {
                        cflags: cflags.clone(),
                        headers: public_headers
                    }),
                    linker_flags: Box::new(linker_flags.clone()),
                    min_cstd: min_c_std,
                    min_cxxstd: min_cxx_std,
                    generates_header: false
                }),
                TargetType::Executable => TargetDetail::Executable(target::Executable {

                })
            },
            artifacts: HashMap::from_iter(artifacts.into_iter()),
            dependencies,
            ninja_fragment: OnceTake::new(Self::c_ninja_fragment_fn(
                language,
                sources,
                cflags, headers, linker_flags,
                min_c_std, min_cxx_std,
                objc_arc
            )),
            ninja_name: Arc::new(ninja_name),
            // artifact_dir: ,
            build_dir: Some(build_dir),
            socket_callback: None,
        })
    }

    fn c_ninja_fragment_fn<'a>(
        language: Language,
        sources:  impl FnOnce(&Path) -> Result<Vec<PathBuf>, BeaverError> + Send + 'static,
        target_cflags: Arc<Flags>,
        target_header_flags: Vec<String>,
        target_linker_flags: Arc<Flags>,
        mut min_c_std: Option<CStd>,
        mut min_cxx_std: Option<CxxStd>,
        objc_arc: bool
    ) -> FragmentFn {
        Box::new(move |ctx, this, project_base_path| {
            // Collect rules //
            let (cc, cc_rule, link_rule) = match language {
                Language::C => (&tools::CC, &rules::CC, &rules::LINK),
                Language::CXX => (&tools::CXX, &rules::CXX, &rules::LINKXX),
                Language::OBJC => (&tools::CC, &rules::OBJC, &rules::LINK),
                Language::OBJCXX => (&tools::CXX, &rules::OBJCXX, &rules::LINKXX),
                _ => unreachable!()
            };
            let (cc_rule, link_rule, ar_rule) = (cc_rule.get(), link_rule.get(), rules::AR.get());
            // let (cc_rule, link_rule, ar_rule) = futures::join!(cc_rule.get(), link_rule.get(), rules::AR.get());

            let mut rules = vec![Boa::Borrowed(cc_rule), Boa::Borrowed(link_rule), Boa::Borrowed(ar_rule)];
            let jslib_rule_name = if target_triple().operating_system == OperatingSystem::Emscripten && this.artifacts().find(|v| *v == ArtifactType::Library(LibraryArtifactType::JSLib)).is_some() {
                rules.push(match language {
                    Language::C => Boa::Borrowed(rules::JSLIB_C.get()),
                    Language::CXX => Boa::Borrowed(rules::JSLIB_CXX.get()),
                    _ => return Err(BeaverError::InvalidArtifactForLanguage(ArtifactType::Library(LibraryArtifactType::JSLib), language))
                });
                Some(rules.last().unwrap().name.clone())
            } else {
                None
            };

            // Build statements //
            let sources = sources(project_base_path.as_std_path())?;

            let mut cflags = StringFlagWriter::new();
            let mut linker_flags = StringFlagWriter::new();

            // 1. target's flags
            cflags.extend(target_cflags.iter());
            cflags.extend(target_header_flags.iter());
            linker_flags.extend(target_linker_flags.iter());

            // 2. language's flags
            if language.is_objc() {
                ctx.check().objc_cflags(&mut cflags)?;
                ctx.check().objc_linker_flags(&mut linker_flags)?;

                // > Settings
                if objc_arc {
                    cflags.write_flag("-fobjc-arc");
                    linker_flags.write_flag("-fobjc-arc");
                } else {
                    cflags.write_flag("-fno-objc-arc");
                    linker_flags.write_flag("-fno-objc-arc");
                }
            }

            if ctx.color_enabled() {
                cflags.write_flag("-fdiagnostics-color=always");
            }

            // 3. dependency flags
            let mut dependencies = HashSet::new();
            let mut links_to_languages = HashSet::new();

            this.collect_dependencies(&mut dependencies)?;

            let mut object_implicit_dependencies = Vec::new();
            let mut artifact_implicit_dependencies = Vec::new();
            let mut artifact_input_files = Vec::new();
            // let mut dependency_steps: Vec<BoasStr> = Vec::with_capacity(dependencies.len());
            for dep in dependencies {
                let mut language = None;
                dep.link_against_flags(
                    &mut cflags,
                    &mut linker_flags,
                    &mut artifact_implicit_dependencies,
                    &mut object_implicit_dependencies,
                    &mut artifact_input_files,
                    &mut min_c_std,
                    &mut min_cxx_std,
                    &mut language
                )?;
                if let Some(lang) = language {
                    links_to_languages.insert(lang);
                }
                // cflags.extend(dep.cflags().await?.iter().map(|s| s.as_ref()))?;
                // linker_flags.extend(dep.linker_flags().await?)?;
                // NOT necessary -> object files only depend on source files
                // if let Some(ninja_name) = dep.ninja_name() {
                //     dependency_steps.push(ninja_name);
                // }
            }
            let object_implicit_dependencies = Arc::new(object_implicit_dependencies);
            // let dependency_steps = BoaVec::Arc(Arc::new(dependency_steps));

            for dep_lang in links_to_languages {
                Language::linker_flags(ctx, dep_lang, language, &mut linker_flags)?;
            }

            if let Some(std) = min_c_std {
                cflags.write_flag(format!("-std={}", std.as_str()));
            } else if let Some(std) = min_cxx_std {
                cflags.write_flag(format!("-std={}", std.as_str()));
            }

            // 4. opt mode flags
            let cc = &cc.get().path;
            let cc_version = ctx.check().version(cc)?;
            ctx.optimization_mode().cflags(&cc_version, &mut cflags);
            ctx.optimization_mode().linker_flags(&cc_version, &mut linker_flags);

            // 5. Artifacts
            let has_dynamic = this.artifacts().find(|artifact| artifact.object_type() == Some(CObjectType::Dynamic)).is_some();
            let has_static = this.artifacts().find(|artifact| artifact.object_type() == Some(CObjectType::Static)).is_some();

            let mut builds = Vec::new();

            let cflags: BoasStr = Boas::Arc(Arc::new(cflags.into_string()));
            let (linker_flags, dynlib_linker_flags): (BoasStr, Option<BoasStr>) = if has_dynamic {
                (
                    Boas::Arc(Arc::new(linker_flags.to_string())),
                    Some(Boas::Arc(Arc::new({
                        linker_flags.extend(dynlib_linker_flags_for_os(&target_triple().operating_system)?.iter());
                        linker_flags.into_string()
                    })))
                )
            } else {
                (Boas::Arc(Arc::new(linker_flags.into_string())), None)
            };

            let object_file_dir = this.default_object_dir();
            // let artifact_file_dir = this.artifact_dir();

            let mut objects = Vec::with_capacity(2);
            if has_dynamic { objects.push(CObjectType::Dynamic); }
            if has_static { objects.push(CObjectType::Static); }
//             let objects = [
//
//                 // this.artifacts()
//                 //     .find(|artifact| artifact.object_type() == Some(CObjectType::Static))
//                 //     .map(|_| CObjectType::Static),
//                 // this.artifacts()
//                 //     .find(|artifact| artifact.object_type() == Some(CObjectType::Dynamic))
//                 //     .map(|_| CObjectType::Dynamic)
//             ].into_iter().filter_map(|o| o).map(|objty| {
            let objects = objects.into_iter().map(|objty| {
                let mut objs = this.c_register_objects(
                    &sources,
                    objty,
                    cc_rule.name.clone(),
                    object_implicit_dependencies.clone(),
                    cflags.clone(),
                    &object_file_dir,
                    project_base_path,
                    &mut builds
                );
                // Add the input files from the dependencies so that static libraries are linked into the output
                objs.extend_from_slice(artifact_input_files.as_slice());
                (objty, Boa::Arc(Arc::new(objs)))
            }).collect::<Vec<_>>();

            let artifact_implicit_dependencies = BoaVec::Arc(Arc::new(artifact_implicit_dependencies));
            let artifacts = this.artifacts.iter().map(|(artifact, data)| {
                let objty = artifact.object_type();
                let objects_dep = objty.and_then(|objty| objects.iter().find_map(|(o, objs)| if *o == objty { Some(objs) } else { None }));
                assert!((objty.is_none() && objects_dep.is_none()) || (objty.is_some() && objects_dep.is_some()));

                this.c_register_artifact(
                    *artifact,
                    objects_dep,
                    artifact_implicit_dependencies.clone(),
                    if objty == Some(CObjectType::Dynamic) { dynlib_linker_flags.as_ref().unwrap().clone() } else { linker_flags.clone() },
                    &data.path,
                    data.ninja_name.clone(),
                    link_rule.name.clone(),
                    ar_rule.name.clone(),
                    jslib_rule_name.clone(),
                    &mut builds
                )?;

                Ok(Boas::Arc(data.ninja_name.clone()))
            }).collect::<crate::Result<Vec<_>>>()?;

            builds.push(ninja::BuildStmt::phony(this.ninja_name.clone().into(), artifacts.into()));

            Ok(ninja::Fragment {
                rules,
                builds,
            })
        })
    }

    fn c_register_objects<'a>(
        &self,
        sources: &Vec<PathBuf>,
        ty: CObjectType,
        cc_rule: BoasStr<'static>,
        dependency_steps: Arc<Vec<BoasStr<'a>>>,
        cflags: BoasStr<'a>,
        object_file_dir: &Utf8Path,
        base_dir: &Utf8Path,
        builds: &mut Vec<ninja::BuildStmt<'a>>
    ) -> Vec<BoasStr<'a>> {
        let obj_ext = match ty {
            CObjectType::Dynamic => ".dyn.o",
            CObjectType::Static => ".o",
        };

        if sources.len() == 0 {
            warn!("No sources in C::Library {}", self.name);
        }

        sources.iter().map(|source| {
            let source = Utf8Path::from_path(source).unwrap();
            let base_source_path = source.strip_prefix(base_dir)
                .expect("Unexpected error: couldn't strip prefix from source path")
                .parent();

            let mut object_filename = source.file_name().unwrap().to_string();
            object_filename += obj_ext;
            let object_path = if let Some(p) = base_source_path {
                object_file_dir.join(p).join(object_filename)
            } else {
                object_file_dir.join(object_filename)
            };
            let object_file = BoasStr::Arc(Arc::new(object_path.into_string()));

            builds.push(ninja::BuildStmt {
                outputs: Boa::Owned(vec![object_file.clone()]),
                implicit_outputs: Boa::Borrowed(&[]),
                rule: cc_rule.clone(),
                inputs: Boa::Owned(vec![Boas::Owned(source.to_string())]),
                implicit: BoaVec::Arc(dependency_steps.clone()),
                order_only: &[],
                vars: Boa::Owned(vec![
                    (Boas::Borrowed("cflags"), cflags.clone())
                ])
            });

            object_file
        }).collect()
    }

    fn c_register_artifact<'a>(
        &self,
        artifact: ArtifactType,
        inputs: Option<&BoaVec<'a, BoasStr<'a>>>,
        implicit_dependencies: BoaVec<'a, BoasStr<'a>>,
        linker_flags: BoasStr<'a>,
        artifact_file_path: &Utf8Path,
        artifact_ninja_name: Arc<String>,
        link_rule: BoasStr<'static>,
        ar_rule: BoasStr<'static>,
        jslib_rule: Option<BoasStr<'static>>,
        builds: &mut Vec<ninja::BuildStmt<'a>>
    ) -> crate::Result<()> {
        let artifact_file: BoasStr = Boas::Arc(Arc::new(artifact_file_path.to_string()));
        match artifact {
            ArtifactType::Library(LibraryArtifactType::Dynlib) => builds.push(ninja::BuildStmt {
                rule: link_rule.clone(),
                outputs: Boa::Owned(vec![artifact_file.clone()]),
                inputs: inputs.unwrap().clone(),
                implicit: implicit_dependencies,
                vars: Boa::Owned(vec![
                    ("linkerFlags".into(), linker_flags)
                ]),
                ..Default::default()
            }),
            ArtifactType::Library(LibraryArtifactType::Staticlib) => builds.push(ninja::BuildStmt {
                rule: ar_rule.clone(),
                outputs: Boa::Owned(vec![artifact_file.clone()]),
                inputs: inputs.unwrap().clone(),
                implicit: implicit_dependencies,
                vars: Boa::Borrowed(&[]),
                ..Default::default()
            }),
            ArtifactType::Library(LibraryArtifactType::JSLib) => builds.push(ninja::BuildStmt {
                rule: jslib_rule.unwrap().clone(),
                outputs: Boa::Owned(vec![artifact_file.clone()]),
                inputs: inputs.unwrap().clone(),
                implicit: implicit_dependencies,
                vars: Boa::Owned(vec![
                    ("linkerFlags".into(), linker_flags)
                ]),
                ..Default::default()
            }),
            ArtifactType::Library(LibraryArtifactType::Framework) => todo!(),
            ArtifactType::Library(LibraryArtifactType::XCFramework) => todo!(),
            ArtifactType::Library(LibraryArtifactType::PkgConfig) => todo!(),
            ArtifactType::Executable(ExecutableArtifactType::Executable) => builds.push(ninja::BuildStmt {
                rule: link_rule,
                outputs: Boa::Owned(vec![artifact_file.clone()]),
                inputs: inputs.unwrap().clone(),
                implicit: implicit_dependencies,
                vars: Boa::Owned(vec![
                    ("linkerFlags".into(), linker_flags)
                ]),
                ..Default::default()
            }),
            ArtifactType::Executable(ExecutableArtifactType::App) => todo!("App have a dependency on executable and then construct app"),
            _ => unreachable!()
        }

        // let artifact_step: BoasStr = Boas::Arc(Arc::new(format!("{}:{}", self.ninja_name, artifact.as_str())));

        builds.push(ninja::BuildStmt::phony(artifact_ninja_name.into(), vec![artifact_file].into()));

        Ok(())
    }
}
