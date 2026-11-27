use std::sync::Arc;

use beaver::BeaverError;
use beaver::target::{Dependency, Target, TargetType};
use beaver::target::params::{ArtifactType, CStd, CxxStd, ExecutableArtifactType, Language, LibraryArtifactType};
use boar::BoasStr;
use camino::{Utf8Path, Utf8PathBuf};
use globtree::GlobTree;
use log::warn;
use magnus::{Object, kwargs};
use magnus::value::ReprValue;
use utils::UnsafeSendable;

use crate::args::Args;
use crate::ext::StringOrSymbol;
use crate::ruby_lib::dependency::DependencyAccessor;
use crate::ruby_lib::target_accessor::TargetAccessor;
use crate::safe_access::SafeAccessRubyValue;
use crate::{BeaverRubyContext, BeaverRubyError, ext, get_ctx, get_ctx_arc};

fn artifacts_from_value(value: magnus::Value) -> Result<Vec<ArtifactType>, BeaverRubyError> {
    if let Some(arr) = magnus::RArray::from_value(value) {
        arr.into_iter().map(|value| {
            if let Some(sym) = magnus::Symbol::from_value(value) {
                Ok(ArtifactType::parse(sym.name()?.as_ref())?)
            } else if let Some(str) = magnus::RString::from_value(value) {
                Ok(ArtifactType::parse(unsafe { str.as_str()? })?)
            } else {
                Err(BeaverRubyError::TryFromError(value.inspect(), "Array or Symbol or String".into()))
            }
        }).collect::<Result<Vec<ArtifactType>, BeaverRubyError>>()
    } else if let Some(sym) = magnus::Symbol::from_value(value) {
        Ok(vec![ArtifactType::parse(sym.name()?.as_ref())?])
    } else if let Some(str) = magnus::RString::from_value(value) {
        Ok(vec![ArtifactType::parse(unsafe { str.as_str()? })?])
    } else {
        Err(BeaverRubyError::TryFromError(value.inspect(), "Array or Symbol or String".into()))
    }
}

fn dependencies_from_value(value: magnus::Value) -> Result<Vec<Dependency>, BeaverRubyError> {
    let Some(arr) = magnus::RArray::from_value(value) else {
        return Err(BeaverRubyError::TryFromError(value.inspect(), "Array".into()));
    };

    // let bvr = ctx.weak_beaver()?;

    arr.into_iter()
        .map(|value| {
            DependencyAccessor::try_from_value(value)
                .map(|dep| Dependency::new(dep.0.clone()))
//             if let Some(str) = magnus::RString::from_value(value) {
//                 Ok(Dependency::new_target_from_string(str.to_string()?, bvr.clone()))
//             } else if let Some(sym) = magnus::Symbol::from_value(value) {
//                 let target_name = sym.name()?;
//                 let bvr = bvr.clone();
//                 Ok(Dependency::new_target_from_fut(async move {
//                     Ok((
//                         bvr.upgrade().unwrap()
//                             .get_current_project().await?
//                             .get_target_by_name(target_name.as_ref()).await?,
//                         None
//                     ))
//                 }))
//                 // TODO:
// //             } else if let Some(obj) = magnus::RObject::from_value(value) && obj.is_kind_of(DependencyWrapper) {
// //
//             } else {
//                 Err(BeaverRubyError::TryFromError(value.inspect(), "Dependency, String or Symbol".into()))
//             }
        }).collect()
}

fn parse_c_target(
    target_type: TargetType,
    args: magnus::RHash,
    default_artifacts: &[ArtifactType],
    ctx: &BeaverRubyContext
) -> Result<Target, BeaverRubyError> {
    let proj = ctx.beaver()?.get_current_project()?;

    let fnname = match target_type {
        TargetType::Library => "C::Library",
        TargetType::Executable => "C::Executable",
    };
    let target_args = Args::new(fnname)
        .with_arg("name")
        .with_arg("description")
        .with_arg("homepage")
        .with_arg("version")
        .with_arg("license")
        .with_arg("language")
        .with_arg("sources")
        .with_alias("src", "sources")
        .with_arg("cflags")
        .with_alias("compiler_flags", "cflags")
        .with_arg("headers")
        .with_alias("include", "headers")
        .with_arg("linker_flags")
        .with_alias("lflags", "linker_flags")
        .with_alias("ldflags", "linker_flags")
        .with_arg("artifacts")
        .with_arg("dependencies")
        .with_arg("std")
        .with_arg("objc_arc")
        .with_alias("arc", "objc_arc")
        .parsed_from_hash(args)?;

    let lang = target_args.get::<ext::Language>("language")?.map(Into::into).unwrap_or(Language::C);

    let (c_std, cxx_std) = if let Some(std) = target_args.get::<ext::StringOrSymbol>("std")? {
        match lang {
            Language::C | Language::OBJC => (
                Some(CStd::parse(&std.as_cow()?).ok_or_else(|| BeaverRubyError::TryFromError(std.to_string(), "CLanguageStandard".into()))?),
                None
            ),
            Language::CXX | Language::OBJCXX => (
                None,
                Some(CxxStd::parse(&std.as_cow()?).ok_or_else(|| BeaverRubyError::TryFromError(std.to_string(), "CXXLanguageStandard".into()))?)
            ),
            _ => return Err(BeaverRubyError::InvalidLanguage(lang, "C"))
        }
    } else { (None, None) };

    Target::new_c(
        &proj,
        target_type,
        target_args.get_required::<ext::StringOrSymbol>("name")?.try_into()?,
        target_args.get::<ext::Version>("version")?.map(Into::into),
        target_args.get::<ext::Str>("description")?.map(TryInto::<String>::try_into).transpose()?,
        target_args.get::<ext::Url>("homepage")?.map(Into::into),
        target_args.get::<ext::Array<StringOrSymbol, String>>("license")?.map(Into::into),
        lang,
        target_args.get::<ext::FlagsDefaultPrivate>("cflags")?.map(Into::into).unwrap_or_default(),
        target_args.get::<ext::FlagsDefaultPublic>("linker_flags")?.map(Into::into).unwrap_or_default(),
        target_args.get::<ext::FlagsDefaultPublic>("headers")?.map(Into::into).unwrap_or_default(),
        target_args.get_mapped("artifacts", artifacts_from_value)?.unwrap_or_else(|| default_artifacts.to_vec()),
        target_args.get_mapped("dependencies", |val| dependencies_from_value(val))?.unwrap_or_default(),
        {
            let raw_sources: Vec<String> = target_args.get_required::<ext::StringOrArray>("sources")?.into();
            move |base_path| {
                let glob = GlobTree::new(raw_sources.iter().map(|s| s.as_str()))?;
                glob.collect_matches(base_path, globtree::WalkSettings::default())
                    .map_err(|err| BeaverError::io(err, "while walking source globs"))
            }

        },
        c_std,
        cxx_std,
        target_args.get::<ext::Boolean>("objc_arc")?.map(Into::into).unwrap_or(false)
    ).map_err(Into::into)
}

fn def_c_library(args: magnus::RHash) -> Result<() /* TODO: TargetAccessor */, magnus::Error> {
    let ctx = get_ctx();

    let target = parse_c_target(
        TargetType::Library,
        args,
        &[
            ArtifactType::Library(LibraryArtifactType::Dynlib),
            ArtifactType::Library(LibraryArtifactType::Staticlib),
            ArtifactType::Library(LibraryArtifactType::PkgConfig),
        ],
        ctx
    )?;

    ctx.beaver()
        .and_then(|bvr| bvr.add_target(target))
        .map_err(BeaverRubyError::from)?;

    Ok(())
}

fn def_c_executable(args: magnus::RHash) -> Result<() /* TODO: TargetAccessor */, magnus::Error> {
    let ctx = get_ctx();

    let target = parse_c_target(
        TargetType::Executable,
        args,
        &[
            ArtifactType::Executable(ExecutableArtifactType::Executable)
        ],
        ctx
    )?;

    ctx.beaver()
        .and_then(|bvr| bvr.add_target(target))
        .map_err(BeaverRubyError::from)?;

    Ok(())
}

fn parse_custom_artifact_entry(
    name: &str,
    base: &Utf8Path,
    artifact: &str,
    path: &str,
    artifacts: &mut Vec<(ArtifactType, Utf8PathBuf)>,
    extra_outputs: &mut Vec<String>,
) {
    let path = base.join(path);
    match ArtifactType::parse(artifact) {
        Ok(artifact) => {
            artifacts.push((artifact, path));
        },
        Err(_) => {
            warn!("'{artifact}' is not a valid artifact known to beaver. The custom target {name} will be rebuilt if it is missing, but you will not be able to link to it from other targets.");
            extra_outputs.push(path.into_string())
        },
    }
}

fn parse_custom_target(
    target_type: TargetType,
    args: magnus::RHash,
    proc: magnus::block::Proc,
    ctx: Arc<BeaverRubyContext>
) -> Result<Arc<Target>, BeaverRubyError> {
    let proj = ctx.beaver()?.get_current_project()?;

    let fnname = match target_type {
        TargetType::Library => "Custom::Library",
        TargetType::Executable => "Custom::Executable",
    };
    let target_args = Args::new(fnname)
        .with_arg("name")
        .with_arg("description")
        .with_arg("homepage")
        .with_arg("version")
        .with_arg("license")
        .with_arg("language")
        .with_arg("inputs")
        .with_alias("input", "inputs")
        .with_alias("src", "inputs")
        .with_alias("sources", "inputs")
        .with_arg("cflags")
        .with_alias("compiler_flags", "cflags")
        .with_arg("headers")
        .with_alias("include", "headers")
        .with_arg("linker_flags")
        .with_alias("lflags", "linker_flags")
        .with_alias("ldflags", "linker_flags")
        .with_arg("artifacts")
        .with_alias("output", "artifacts")
        .with_alias("outputs", "artifacts")
        .with_arg("dependencies")
        .with_arg("std")
        .parsed_from_hash(args)?;

    let lang = target_args.get::<ext::Language>("language")?.map(Into::into);

    let (c_std, cxx_std) = if let Some(std) = target_args.get::<ext::StringOrSymbol>("std")? {
        match lang {
            Some(Language::C) | Some(Language::OBJC) => (
                Some(CStd::parse(&std.as_cow()?).ok_or_else(|| BeaverRubyError::TryFromError(std.to_string(), "CLanguageStandard".into()))?),
                None
            ),
            Some(Language::CXX) | Some(Language::OBJCXX) => (
                None,
                Some(CxxStd::parse(&std.as_cow()?).ok_or_else(|| BeaverRubyError::TryFromError(std.to_string(), "CXXLanguageStandard".into()))?)
            ),
            _ => (None, None)
        }
    } else { (None, None) };

    let cflags = target_args.get::<ext::Iter<ext::Str, String>>("cflags")?.map(|v| v.into_iter());
    let headers = target_args.get::<ext::Iter<ext::Str, String>>("headers")?.map(|v| v.into_iter());
    let name = target_args.get_required::<ext::StringOrSymbol>("name")?;
    let name = name.as_cow()?;

    let mut artifacts: Vec<(ArtifactType, Utf8PathBuf)> = Vec::new();
    let mut extra_outputs: Vec<String> = Vec::new();

    if let Some(val) = target_args.get_value("artifacts")? {
        let Some(arr) = magnus::RArray::from_value(val) else {
            return Err(BeaverRubyError::TryFromError(val.inspect(), "Array".into()));
        };

        arr.into_iter().map(|v| {
            if let Some(arr) = magnus::RArray::from_value(v) {
                if arr.len() != 2 {
                    Err(BeaverRubyError::TryFromError(v.inspect(), "Array of length 2 (artifact and path)".into()))
                } else {
                    let artifact: magnus::Value = arr.funcall("[]", (0,))?;
                    let artifact = ext::StringOrSymbol::try_from(artifact)?;
                    let path: magnus::Value = arr.funcall("[]", (1,))?;
                    let path = ext::Path::try_from(path)?;
                    parse_custom_artifact_entry(
                        &name, proj.base_dir(),
                        &artifact.as_cow()?,
                        &path.as_str(),
                        &mut artifacts, &mut extra_outputs
                    );
                    Ok(())
                }
            } else if v.respond_to("artifact", false)? && v.respond_to("path", false)? {
                let artifact: magnus::Value = v.funcall("artifact", ())?;
                let artifact = ext::StringOrSymbol::try_from(artifact)?;
                let path: magnus::Value = v.funcall("path", ())?;
                let path = ext::Path::try_from(path)?;
                parse_custom_artifact_entry(
                    &name, proj.base_dir(),
                    &artifact.as_cow()?,
                    &path.as_str(),
                    &mut artifacts, &mut extra_outputs
                );
                Ok(())
            } else {
                Err(BeaverRubyError::TryFromError(v.inspect(), "an artifact and a path".into()))
            }
        }).collect::<Result<(), BeaverRubyError>>()?;
    }

    let inputs = if let Some(inputs) = target_args.get_value("inputs")? {
        if let Some(input) = magnus::RString::from_value(inputs) {
            vec![BoasStr::Owned(input.to_string()?)]
        } else {
             ext::Iter::<ext::Str, String>::try_from(inputs)?
                .into_iter()
                .map(|s: Result<String, BeaverRubyError>| s.map(BoasStr::Owned))
                .collect::<Result<Vec<BoasStr<'static>>, BeaverRubyError>>()?
        }
    } else {
        Vec::new()
    };

    let proc = SafeAccessRubyValue::new(proc, ctx.clone());

    let target = Target::new_custom(
        &proj,
        target_type,
        Into::<String>::into(name).into(),
        target_args.get::<ext::Version>("version")?.map(Into::into),
        target_args.get::<ext::Str>("description")?.map(TryInto::<String>::try_into).transpose()?,
        target_args.get::<ext::Url>("homepage")?.map(Into::into),
        target_args.get::<ext::Array<StringOrSymbol, String>>("license")?.map(Into::into),
        lang,
        match (headers, cflags) {
            (Some(h), Some(c)) => c.chain(h).collect::<Result<Vec<String>, BeaverRubyError>>(),
            (Some(h), None) => h.collect::<_>(),
            (None, Some(c)) => c.collect::<_>(),
            (None, None) => Ok(Vec::new()),
        }?,
        target_args.get::<ext::Array<ext::Str, String>>("linker_flags")?.map(Into::into).unwrap_or_default(),
        inputs.into(),
        artifacts,
        extra_outputs,
        target_args.get_mapped("dependencies", |val| dependencies_from_value(val))?.unwrap_or_default(),
        c_std,
        cxx_std,
        move |cflags: &[String], lflags: &[String], base: &Utf8Path, build: &Utf8Path| {
            ctx.block_on(|| {
                let ruby = magnus::Ruby::get().unwrap();
                let cflags = magnus::RArray::from_iter(cflags.iter().map(|v| ruby.str_new(v)));
                let lflags = magnus::RArray::from_iter(lflags.iter().map(|v| ruby.str_new(v)));
                let kw = kwargs!("base_dir" => base.as_str(), "build_dir" => build.as_str());
                proc.call_proc(UnsafeSendable((cflags, lflags, kw))).map_err(BeaverRubyError::from)
            })?;
            Ok(())
        }
    )?;

    return Ok(proj.try_as_mutable()?.add_target(target));
}

fn custom_args(args: &[magnus::Value]) -> Result<(magnus::RHash, magnus::block::Proc), BeaverRubyError> {
    let args = magnus::scan_args::scan_args::<
        (),
        (),
        (),
        (),
        magnus::RHash,
        Option<magnus::block::Proc>
    >(args)?;

    let Some(proc) = args.block.or_else(|| args.keywords.get("build")
        .and_then(|proc| magnus::block::Proc::from_value(proc)))
    else {
        return Err(BeaverRubyError::CustomTargetMissingBuild(args.keywords.get("name").map(|v| v.to_string()).unwrap_or("<unnamed>".to_string())))
    };
    Ok((args.keywords, proc))
}

fn def_custom_library(args: &[magnus::Value]) -> Result<TargetAccessor, magnus::Error> {
    let args = custom_args(args)?;
    let target = parse_custom_target(TargetType::Library, args.0, args.1, get_ctx_arc())?;

    Ok(TargetAccessor(target))
}

fn def_custom_executable(args: &[magnus::Value]) -> Result<TargetAccessor, magnus::Error> {
    let args = custom_args(args)?;
    let target = parse_custom_target(TargetType::Executable, args.0, args.1, get_ctx_arc())?;

    Ok(TargetAccessor(target))
}

pub fn register(ruby: &magnus::Ruby) -> Result<(), BeaverRubyError> {
    let c_mod = ruby.define_module("C")?;
    c_mod.define_singleton_method("Library", magnus::function!(def_c_library, 1))?;
    c_mod.define_singleton_method("Executable", magnus::function!(def_c_executable, 1))?;

    let custom_mod = ruby.define_module("Custom")?;
    custom_mod.define_singleton_method("Library", magnus::function!(def_custom_library, -1))?;
    custom_mod.define_singleton_method("Executable", magnus::function!(def_custom_executable, -1))?;

    Ok(())
}
