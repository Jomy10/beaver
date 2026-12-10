use std::borrow::Cow;
use std::fs;

use beaver::target::params::{LibraryArtifactType, VersionReq};
use beaver::target::{DependencyData, PkgconfigFlagOption};
use camino::Utf8Path;
use magnus::value::ReprValue;
use magnus::TryConvert;

use crate::args::Args;
use crate::{BeaverRubyError, ext, get_ctx};

#[magnus::wrap(class = "Dependency")]
#[derive(Debug, Clone)]
pub(crate) struct DependencyAccessor(pub(crate) DependencyData);

impl DependencyAccessor {
    pub fn try_from_value<'a>(value: magnus::Value) -> Result<Cow<'a, DependencyAccessor>, BeaverRubyError> {
        if let Ok(s) = ext::StringOrSymbol::try_from(value) {
            let ctx = get_ctx();
            let bvr = ctx.weak_beaver()?;
            let data = DependencyData::parse_target(&s.as_cow()?, bvr)
                .map_err(BeaverRubyError::from)?;
            Ok(Cow::Owned(DependencyAccessor(data)))
        } else if let Ok(acc) = <&DependencyAccessor>::try_convert(value) {
            Ok(Cow::Borrowed(acc))
        } else {
            Err(BeaverRubyError::NotADependency(value.inspect()).into())
        }
    }
}

fn set_dep_artifact(val: magnus::Value, artifact: LibraryArtifactType) -> Result<DependencyAccessor, magnus::Error> {
    let mut dep = DependencyAccessor::try_from_value(val)?.into_owned();
    dep.0.set_artifact(artifact).map_err(BeaverRubyError::from)?;
    return Ok(dep);
}

fn set_static(val: magnus::Value) -> Result<DependencyAccessor, magnus::Error> {
    set_dep_artifact(val, LibraryArtifactType::Staticlib)
}

fn set_dynamic(val: magnus::Value) -> Result<DependencyAccessor, magnus::Error> {
    set_dep_artifact(val, LibraryArtifactType::Dynlib)
}

fn new_pkgconfig(args: &[magnus::Value]) -> Result<DependencyAccessor, magnus::Error> {
    let args = magnus::scan_args::scan_args(args)?;
    let (name,): (ext::StringOrSymbol,) = args.required;
    let _: () = args.optional;
    let options: Vec<ext::StringOrSymbol> = args.splat;
    let _: () = args.trailing;
    let kw = magnus::scan_args::get_kwargs::<_, (), (Option<String>,), ()>(args.keywords, &[], &["version"])?;
    let _: () = args.block;

    let version_req = kw.optional.0
        .map(|s| VersionReq::parse(s.as_str()))
        .transpose()
        .map_err(BeaverRubyError::from)?;

    let options = options.iter()
        .map(|s| PkgconfigFlagOption::parse(&s.as_cow()?).map_err(BeaverRubyError::from))
        .collect::<Result<Vec<_>, BeaverRubyError>>()
        .map_err(BeaverRubyError::from)?;

    Ok(DependencyAccessor(DependencyData::new_pkg_config(name.into(), version_req, options)))
}

fn new_system(name: String) -> DependencyAccessor {
    DependencyAccessor(DependencyData::new_system(name))
}

fn new_system_framework(name: String) -> DependencyAccessor {
    DependencyAccessor(DependencyData::new_system_framework(name))
}

fn flags(ruby: &magnus::Ruby, args: magnus::RHash) -> Result<DependencyAccessor, magnus::Error> {
    let flags_args = Args::new("flags")
        .with_arg("cflags")
        .with_arg("headers")
        .with_alias("include", "headers")
        .with_arg("linker_flags");

    let flags_args = flags_args.parsed_from_hash(args)?;

    let mut cflags = flags_args.get::<ext::StringOrArray>("cflags")?
        .map(Into::<Vec<String>>::into)
        .unwrap_or_default();

    if let Some(headers) = flags_args.get::<ext::StringOrArray>("headers")? {
        let script_dir: magnus::RString = ruby.module_kernel().funcall("__dir__", ())?;
        let script_dir = Utf8Path::new(unsafe { script_dir.as_str()? });
        let headers: Vec<String> = headers.into();
        for header in headers {
            cflags.push(script_dir.join(header).into_string());
        }
    }

    Ok(DependencyAccessor(DependencyData::Flags {
        cflags,
        linker_flags: flags_args.get::<ext::StringOrArray>("linker_flags")?.map(Into::<Vec<String>>::into).unwrap_or_default()
    }))
}

fn new_pkgconfig_direct(file: magnus::Value) -> Result<DependencyAccessor, magnus::Error> {
    let file = ext::Path::try_from(file)?;
    let file_contents = fs::read_to_string(file.as_std_path()).map_err(|err| BeaverRubyError::io(err, format!("while reading pkg-config file {}", file.as_str())))?;
    let pkg_config = pkgconfig_parser::PkgConfig::parse(&file_contents)
        .map_err(|err| BeaverRubyError::PkgConfigParseFailed(file.to_path_buf(), err))?;
    let cflags = pkg_config.cflags().as_ref()
        .map(|cflags| shlex::split(&cflags).ok_or_else(|| BeaverRubyError::PkgConfigFileInvalid(file.to_path_buf(), cflags.clone().into_owned())))
        .transpose()?
        .unwrap_or_default();
    let linker_flags = pkg_config.libs().as_ref()
        .map(|linker_flags| shlex::split(&linker_flags).ok_or_else(|| BeaverRubyError::PkgConfigFileInvalid(file.to_path_buf(), linker_flags.clone().into_owned())))
        .transpose()?
        .unwrap_or_default();
    Ok(DependencyAccessor(DependencyData::Flags {
        cflags,
        linker_flags
    }))
}

pub fn register(ruby: &magnus::Ruby) -> Result<(), BeaverRubyError> {
    let _class = ruby.define_class("Dependency", ruby.class_object())?;

    ruby.define_global_function("static", magnus::function!(set_static, 1))?;
    ruby.define_global_function("dynamic", magnus::function!(set_dynamic, 1))?;
    ruby.define_global_function("pkgconfig", magnus::function!(new_pkgconfig, -1))?;
    ruby.define_global_function("system_lib", magnus::function!(new_system, 1))?;
    ruby.define_global_function("system_framework", magnus::function!(new_system_framework, 1))?;
    ruby.define_global_function("flags", magnus::function!(flags, 1))?;
    // pkf-config directly from a file
    ruby.define_global_function("pkgconfig_direct", magnus::function!(new_pkgconfig_direct, 1))?;

    // TODO
    // reimplement this
    //     ruby.define_global_function("file_dep", magnus::function!(DependencyWrapper::new_file, 1))?;
    // also add framework + xcframework like static and dynamic

    Ok(())
}

// #[magnus::wrap(class = "Dependency")]
// pub struct DependencyWrapper(pub(crate) Dependency);
//
// impl DependencyWrapper {
//     fn get_name(obj: magnus::Value) -> Result<String> {
//         if let Some(value) = magnus::RString::from_value(obj) {
//             value.to_string().map_err(|err| err.into())
//         } else if let Some(value) = magnus::Symbol::from_value(obj) {
//             Ok(value.name()?.to_string())
//         } else {
//             Err(BeaverRubyError::IncompatibleType(obj, "String or Symbol"))
//         }
//     }
//
//     fn new_static(obj: magnus::Value) -> Result<DependencyWrapper, magnus::Error> {
//         // let context = unsafe { &*RBCONTEXT.assume_init_ref() };
//         let context = &CTX.get().unwrap().context();
//
//         let name = Self::get_name(obj)?;
//         let target_ref = context.parse_target_ref_lazy(&name).map_err(|err| BeaverRubyError::from(err))?;
//         let dependency = Dependency::Library(LibraryTargetDependency::new_lazy(target_ref, LazyLibraryArtifactType::Init(LibraryArtifactType::Staticlib)));
//
//         return Ok(DependencyWrapper(dependency));
//     }
//
//     fn new_dynamic(obj: magnus::Value) -> Result<DependencyWrapper, magnus::Error> {
//         let context = &CTX.get().unwrap().context();
//
//         let name = Self::get_name(obj)?;
//         let target_ref = context.parse_target_ref_lazy(&name).map_err(|err| BeaverRubyError::from(err))?;
//         let dependency = Dependency::Library(LibraryTargetDependency::new_lazy(target_ref, LazyLibraryArtifactType::Init(LibraryArtifactType::Dynlib)));
//
//         return Ok(DependencyWrapper(dependency));
//     }
//
//     fn parse_pkgconfig(name: &str, args: magnus::RArray) -> crate::Result<DependencyWrapper> {
//         let mut iter = args.into_iter().peekable();
//         let Some(first) = iter.peek() else {
//             return Ok(DependencyWrapper(Dependency::pkgconfig(name, None, &[], &[])?));
//         };
//
//         let version_req: Option<String> = if let Some(str) = magnus::RString::from_value(*first) {
//             _ = iter.next();
//             Some(str.to_string()?)
//         } else {
//             None
//         };
//
//         #[allow(unused_mut)]
//         let mut pkgconf_opts: Vec<PkgconfigOption> = Vec::new();
//         let mut pkgconf_flag_opts: Vec<PkgconfigFlagOption> = Vec::new();
//
//         for opt in iter {
//             let Some(sym) = magnus::Symbol::from_value(opt) else {
//                 return Err(BeaverRubyError::IncompatibleType(opt, "Symbol"));
//             };
//
//             let str = sym.name()?;
//             match str.as_ref() {
//                 "static" => { pkgconf_flag_opts.push(PkgconfigFlagOption::PreferStatic) },
//                 _ => { return Err(BeaverRubyError::ArgumentError(format!("Invalid pkgconfig option :{}", str))) },
//             }
//         }
//
//         let pkgconf = Dependency::pkgconfig(name, version_req.as_ref().map(|str| str.as_str()), &pkgconf_opts, &pkgconf_flag_opts)?;
//
//         Ok(DependencyWrapper(pkgconf))
//     }
//
//     fn new_pkgconfig(args: &[magnus::Value]) -> Result<DependencyWrapper, magnus::Error> {
//         let args = magnus::scan_args::scan_args::<
//             (magnus::Value,), // required
//             (), // optional
//             magnus::RArray, // splat
//             (), // trailing
//             (), // keyword
//             () // block
//         >(args)?;
//
//         let name = Self::get_name(args.required.0)?;
//         return Self::parse_pkgconfig(&name, args.splat).map_err(|err| err.into());
//     }
//
//     fn new_pkgconfig_direct(file: String) -> Result<DependencyWrapper, magnus::Error> {
//         let file = PathBuf::from(file);
//         let dependencies = Dependency::pkgconfig_from_file(&file, None).map_err(|err| BeaverRubyError::from(err))?;
//         Ok(DependencyWrapper(dependencies))
//     }
//
//     fn new_system(name: magnus::Value) -> Result<DependencyWrapper, magnus::Error> {
//         let name = Self::get_name(name)?;
//         return Ok(DependencyWrapper(Dependency::system(&name)));
//     }
//
//     fn new_framework(name: magnus::Value) -> Result<DependencyWrapper, magnus::Error> {
//         let name = Self::get_name(name)?;
//         return Ok(DependencyWrapper(Dependency::framework(&name)));
//     }
//
//     fn new_flags(object: magnus::RHash) -> Result<DependencyWrapper, magnus::Error> {
//         let mut cflags: Option<Vec<String>> = None;
//         let mut linker_flags: Option<Vec<String>> = None;
//         let mut headers: Option<Vec<PathBuf>> = None;
//
//         object.foreach(|key: magnus::Value, val: magnus::Value| {
//             let key = unsafe { key.to_s() }?;
//
//             match key.as_ref() {
//                 "cflags" => cflags = Some(parse_to_string_vec(val)?),
//                 "linker_flags" | "lflags" | "ldflags" => linker_flags = Some(parse_to_string_vec(val)?),
//                 "headers" => headers = Some(parse_to_string_vec(val)?.iter().map(|str| PathBuf::from(str)).collect()),
//                 _ => return Err(BeaverRubyError::ArgumentError(format!("Unexpected key \"{}\" in `flags` (expected \"cflags\", \"linker_flags\", \"headers\")", key)).into())
//             }
//
//             Ok(magnus::r_hash::ForEach::Continue)
//         })?;
//
//         return Ok(DependencyWrapper(Dependency::Flags { cflags, linker_flags, headers }));
//     }
//
//     fn new_file(file: String) -> Result<DependencyWrapper, magnus::Error> {
//         return Ok(DependencyWrapper(Dependency::File(PathBuf::from(file))));
//     }
// }
//
// pub fn register(ruby: &magnus::Ruby) -> crate::Result<()> {
//     let _class = ruby.define_class("Dependency", ruby.class_object())?;
//
//     ruby.define_global_function("static", magnus::function!(DependencyWrapper::new_static, 1))?;
//     ruby.define_global_function("dynamic", magnus::function!(DependencyWrapper::new_dynamic, 1))?;
//     ruby.define_global_function("pkgconfig", magnus::function!(DependencyWrapper::new_pkgconfig, -1))?;
//     ruby.define_global_function("pkgconfig_direct", magnus::function!(DependencyWrapper::new_pkgconfig_direct, 1))?;
//     ruby.define_global_function("system_lib", magnus::function!(DependencyWrapper::new_system, 1))?;
//     ruby.define_global_function("framework", magnus::function!(DependencyWrapper::new_framework, 1))?;
//     ruby.define_global_function("flags", magnus::function!(DependencyWrapper::new_flags, 1))?;
//     ruby.define_global_function("file_dep", magnus::function!(DependencyWrapper::new_file, 1))?;
//
//     Ok(())
// }
