use beaver::cache::RemoteType;
use camino::{Utf8Path, Utf8PathBuf};
use magnus::IntoValue;
use magnus::value::ReprValue;

use crate::args::Args;
use crate::ext::StringOrSymbol;
use crate::{BeaverRubyError, ext, get_ctx};

use super::project_accessor::ProjectAccessor;

// TODO: allow first argument to be string (name)
fn define_project(ruby: &magnus::Ruby, args: magnus::RHash) -> Result<ProjectAccessor, magnus::Error> {
    let ctx = get_ctx();
    let bvr = ctx.beaver().map_err(BeaverRubyError::from)?;

    let mut proj_args = Args::new("Project")
        .with_arg("name")
        .with_arg("base_dir");

    args.foreach(|key: magnus::Symbol, value: magnus::Value| {
        proj_args.set(&key.name()?, value)?;
        Ok(magnus::r_hash::ForEach::Continue)
    })?;

    // let curdir = std::env::current_dir().map_err(|err| BeaverRubyError::from(err))?;
    let script_dir: magnus::RString = ruby.module_kernel().funcall("__dir__", ())?;
    let script_dir = Utf8Path::new(unsafe { script_dir.as_str()? });
    let base_dir: Utf8PathBuf = if let Some(base_dir) = proj_args.get::<ext::Path>("base_dir")? {
        script_dir.join(Into::<Utf8PathBuf>::into(base_dir))
    } else {
        script_dir.to_path_buf()
    };

    let proj = bvr.new_project(
        proj_args.get_required::<StringOrSymbol>("name")?.into_static_cow()?,
        base_dir
    );

    let project_accessor = ProjectAccessor(proj);

    Ok(project_accessor)
}

// fn import_cmake(dir: String, cmake_flags: Option<magnus::RArray>) -> Result<(), magnus::Error> {
fn import_cmake(ruby: &magnus::Ruby, args: &[magnus::Value]) -> Result<magnus::Value, magnus::Error> {
    let args = magnus::scan_args::scan_args::<
        (magnus::Value, magnus::Value,), // required
        (Option<magnus::Value>,), // optional
        (),
        (),
        (),
        ()
    >(args)?;

    let project_names = ext::StringOrArray::try_from(args.required.0)?; // TODO: allow symbols too
    let url = ext::PathOrURL::try_from(args.required.1)?;
    let cmake_config_args: Vec<String> = args.optional.0
        .map(|arr| ext::Array::<ext::Str, String>::try_from(arr))
        .transpose()?
        .map(|arr| arr.into())
        .unwrap_or(Vec::new());

    let ctx = get_ctx();
    let bvr = ctx.beaver().map_err(BeaverRubyError::from)?;

    let path = match url {
        ext::PathOrURL::PathBuf(utf8_path_buf) => utf8_path_buf,
        ext::PathOrURL::Git(url) => bvr.get_or_copy_remote_path(RemoteType::Git, url).map_err(BeaverRubyError::from)?.to_path_buf(),
        ext::PathOrURL::Web(url) => bvr.get_or_copy_remote_path(RemoteType::Git, url).map_err(BeaverRubyError::from)?.to_path_buf(),
    };

    let mut projs = Vec::new();
    for project_name in Into::<Vec<String>>::into(project_names).into_iter() {
        projs.push(ProjectAccessor(bvr.import_cmake(project_name, path.clone(), cmake_config_args.clone())));
    }

    if projs.len() == 1 {
        Ok(projs.pop().unwrap().into_value_with(ruby))
    } else {
        Ok(ruby.ary_from_iter(projs.into_iter().map(|v| v.into_value_with(ruby))).into_value_with(ruby))
    }
}

// TODO: optional splat -> cargo flags
fn import_cargo(_dir: String) -> Result<(), magnus::Error> {
    todo!()
    // let context = &CTX.get().unwrap().context();
    // project::cargo::import(&PathBuf::from(dir), vec![], &context)
    //     .map_err(|err| BeaverRubyError::from(err).into())
}

fn import_spm(_dir: String) -> Result<ProjectAccessor, magnus::Error> {
    todo!()
    // let context = &CTX.get().unwrap().context();
    // let id = project::spm::import(&PathBuf::from(dir), &context)
    //     .map_err(BeaverRubyError::from)?;
    // let project_accessor = ProjectAccessor { id };
    // return Ok(project_accessor);
}

fn import_meson(_args: &[magnus::Value]) -> Result<(), magnus::Error> {
    // Params:
    // - path to meson project
    // - An array of flags to pass to `meson configure`
    // - Additional files to check for reconfigure. For example when using `--cross-file`,
    //   the *crossfile*.ini can be passed here to reconfigure the meson project when
    //   the crossfile has changed.
    // Example:
    // ```rb
    // ini_file = File.absolute_path("emscripten.ini")
    // import_meson cairo_p, ["--cross-file", ini_file], [ini_file]
    // ```
//     let args = magnus::scan_args::scan_args::<
//         (String,), // required
//         (Option<magnus::RArray>, Option<magnus::RArray>), // optional
//         (),
//         (),
//         (),
//         ()
//     >(args)?;
//     let dir = args.required.0;
//
//     let meson_flags = if let Some(flags) = args.optional.0 {
//         flags.into_iter().map(|v| v.to_string()).collect()
//     } else {
//         Vec::new()
//     };
//     let meson_flags: Vec<_> = meson_flags.iter().map(|str| str.as_str()).collect();
//
//     let additional_dep_files = if let Some(files) = args.optional.1 {
//         files.into_iter().map(|v| v.to_string()).collect()
//     } else {
//         Vec::new()
//     };
//     let additional_dep_files: Vec<_> = additional_dep_files.iter().map(|str| PathBuf::from(str)).collect();
//
//     let context = &CTX.get().unwrap().context();
//     project::meson::import(&PathBuf::from(dir), &meson_flags, &additional_dep_files, &context)
//         .map_err(|err| magnus::Error::from(BeaverRubyError::from(err)))?;
//     Ok(())
    todo!()
}

fn set_current_project(proj: magnus::Value) -> Result<(), magnus::Error> {
    let proj = StringOrSymbol::try_from(proj)?;

    let ctx = get_ctx();
    let bvr = ctx.beaver().map_err(BeaverRubyError::from)?;
    let id = bvr.get_project_by_name(&proj.as_cow()?)
        .map_err(BeaverRubyError::from)?
        .id();
    bvr.set_current_project(id);
    Ok(())
}

pub fn register(ruby: &magnus::Ruby) -> Result<(), BeaverRubyError> {
    ruby.define_global_function("Project", magnus::function!(define_project, 1))?;
    ruby.define_global_function("import_cmake", magnus::function!(import_cmake, -1))?;
    ruby.define_global_function("import_cargo", magnus::function!(import_cargo, 1))?;
    ruby.define_global_function("import_spm", magnus::function!(import_spm, 1))?;
    ruby.define_global_function("import_meson", magnus::function!(import_meson, -1))?;

    ruby.define_global_function("set_current_project", magnus::function!(set_current_project, 1))?;

    Ok(())
}
