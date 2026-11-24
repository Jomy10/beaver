use beaver::BeaverError;
use beaver::target::{Dependency, Target, TargetType};
use beaver::target::params::{ArtifactType, CStd, CxxStd, ExecutableArtifactType, Language, LibraryArtifactType};
use globtree::GlobTree;
use magnus::Object;
use magnus::typed_data::Inspect;

use crate::args::Args;
use crate::ext::StringOrSymbol;
use crate::ruby_lib::dependency::DependencyAccessor;
use crate::{BeaverRubyContext, BeaverRubyError, ext, get_ctx};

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

// fn def_custom_library(args: magnus::RHash) -> Result<TargetAccessor, magnus::Error> {
//     // let context: &Arc<Beaver> = unsafe { &*RBCONTEXT.assume_init_ref() };
//     let context = &CTX.get().unwrap().context();
//
//     context.with_current_project_mut(|project| {
//         // let project_base_dir = project.base_dir();
//
//         let mut name = Arg::<String>::new("name");
//         let mut desc = Arg::<String>::new("description");
//         let mut homepage = Arg::<url::Url>::new("homepage");
//         let mut version = Arg::<Version>::new("version");
//         let mut license = Arg::<String>::new("license");
//         let mut language = Arg::<Language>::new("language");
//         // let mut sources = Arg::<Files>::new("sources");
//         let mut cflags = Arg::<Vec<String>>::new("cflags");
//         let mut headers = Arg::<Vec<String>>::new("headers");
//         let mut linker_flags = Arg::<Vec<String>>::new("linker_flags");
//         let mut artifacts = Arg::<HashMap<LibraryArtifactType, PathBuf>>::new("artifacts");
//         let mut dependencies = Arg::<Vec<Dependency>>::new("dependencies");
//         let mut build_cmd = Arg::<BuildCommand>::new("build");
//
//         args.foreach(|key: magnus::Symbol, value: magnus::Value| {
//             match key.name()?.as_ref() {
//                 "name" => {
//                     let value = String::from_string_or_sym(value)?;
//                     name.set(value)?;
//                 },
//                 "description" => {
//                     let Some(value) = magnus::RString::from_value(value) else {
//                         return Err(BeaverRubyError::IncompatibleType(value, "String").into());
//                     };
//                     desc.set(value.to_string()?)?;
//                 },
//                 "homepage" => {
//                     let url = Url::try_from_value(value)?;
//                     homepage.set(url)?;
//                 },
//                 "version" => {
//                     let ver = Version::try_from_value(value)?;
//                     version.set(ver)?;
//                 },
//                 "license" => {
//                     let Some(value) = magnus::RString::from_value(value) else {
//                         return Err(BeaverRubyError::IncompatibleType(value, "String").into());
//                     };
//                     license.set(value.to_string()?)?;
//                 },
//                 "language" => {
//                     let langval = Language::try_from_value(value)?;
//                     language.set(langval)?;
//                 },
//                 // "sources" => {
//                 //     let files = Files::try_from_value(value, project_base_dir)?;
//                 //     sources.set(files)?;
//                 // },
//                 "cflags" => {
//                     let flags = Vec::<String>::try_from_value(value)?;
//                     cflags.set(flags)?;
//                 },
//                 "headers" | "include" => {
//                     let value = Vec::<String>::try_from_value(value)?;
//                     headers.set(value)?;
//                 },
//                 "linker_flags" | "ldflags" | "lflags" => {
//                     let flags = Vec::<String>::try_from_value(value)?;
//                     linker_flags.set(flags)?;
//
//                 },
//                 "artifacts" => {
//                     let value = HashMap::<LibraryArtifactType, PathBuf>::try_from_value(value)?;
//                     artifacts.set(value)?
//                 },
//                 "dependencies" => {
//                     let value = Vec::<Dependency>::try_from_value(value, context)?;
//                     dependencies.set(value)?;
//                 },
//                 "build" => {
//                     let cmd = BuildCommand::try_from_value(value)?;
//                     build_cmd.set(cmd)?
//                 },
//                 keyname => { return Err(BeaverRubyError::InvalidKey(keyname.to_string()).into()); }
//             }
//
//             Ok(magnus::r_hash::ForEach::Continue)
//         })?;
//
//         let library = AnyLibrary::Custom(target::custom::Library::new(
//             name.get()?,
//             version.get_opt(),
//             desc.get_opt(),
//             homepage.get_opt(),
//             license.get_opt(),
//             language.get_opt(),
//             dependencies.get_opt().unwrap_or(Vec::new()),
//             artifacts.get()?,
//             headers.get_opt().unwrap_or(Vec::new()),
//             linker_flags.get_opt().unwrap_or(Vec::new()),
//             cflags.get_opt().unwrap_or(Vec::new()),
//             build_cmd.get()?
//         ));
//
//         // context.with_current_project_mut(|project| {
//         match project.as_mutable() {
//             Some(mutproject) => {
//                 let target_id = mutproject.add_target(context, AnyTarget::Library(library))?;
//                 let target_accessor = TargetAccessor {
//                     projid: project.id().unwrap(),
//                     id: target_id
//                 };
//                 Ok(target_accessor)
//             },
//             None => Err(BeaverRubyError::from(BeaverError::ProjectNotMutable(project.name().to_string()))),
//         }
//     }).map_err(|err| err.into())
// }

pub fn register(ruby: &magnus::Ruby) -> Result<(), BeaverRubyError> {
    let c_mod = ruby.define_module("C")?;
    c_mod.define_singleton_method("Library", magnus::function!(def_c_library, 1))?;
    c_mod.define_singleton_method("Executable", magnus::function!(def_c_executable, 1))?;

    // let custom_mod = ruby.define_module("Custom")?;
    // custom_mod.define_singleton_method("Library", magnus::function!(def_custom_library, 1))?;

    Ok(())
}
