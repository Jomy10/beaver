use camino::{Utf8Path, Utf8PathBuf};
use magnus::Module;
use magnus::value::ReprValue;

use crate::{BeaverRubyError, ext, get_ctx};

fn files_changed(ruby: &magnus::Ruby, files: &[magnus::Value]) -> Result<bool, magnus::Error> {
    let ctx = get_ctx();
    let bvr = ctx.beaver().map_err(BeaverRubyError::from)?;

    let caller_location: magnus::RArray = ruby.module_kernel().funcall("caller_locations", (0,))?;
    let flattened_locations = caller_location.to_string();

    let script_dir: magnus::RString = ruby.module_kernel().funcall("__dir__", ())?;
    let script_dir = Utf8Path::new(unsafe { script_dir.as_str()? });

    let cache = bvr.cache();
    cache.files_changed_in_context(
        flattened_locations,
        files.into_iter()
            .map(|f| ext::Path::try_from(*f)
                .map(Into::<Utf8PathBuf>::into)
                .map(|f| script_dir.join(f)))
            .collect::<Result<Vec<Utf8PathBuf>, BeaverRubyError>>()?
            .into_iter()
    ).map_err(BeaverRubyError::from)
    .map_err(Into::into)
}

fn store(ruby: &magnus::Ruby, var_name: magnus::RString, val: magnus::Value) -> Result<(), magnus::Error> {
    let ctx = get_ctx();
    let bvr = ctx.beaver().map_err(BeaverRubyError::from)?;

    let script_file = ctx.script_file();

    let marshal: magnus::Value = ruby.class_object().const_get("Marshal")?;
    let serialized_value: magnus::RString = marshal.funcall("dump", (val,))?;

    let cache = bvr.cache();
    cache.set_user_var(&script_file, unsafe { var_name.as_str()? }, unsafe { serialized_value.as_str()? })
        .map_err(BeaverRubyError::from)
        .map_err(Into::into)
}

fn get(ruby: &magnus::Ruby, var_name: magnus::RString) -> Result<Option<magnus::Value>, magnus::Error> {
    let ctx = get_ctx();
    let bvr = ctx.beaver().map_err(BeaverRubyError::from)?;

    let script_file = ctx.script_file();

    let marshal: magnus::Value = ruby.class_object().const_get("Marshal")?;

    let cache = bvr.cache();
    let var: Option<String> = cache.get_user_var(&script_file, unsafe { var_name.as_str()? })
        .map_err(BeaverRubyError::from)?;

    var.map(|v| marshal.funcall("load", (v,))).transpose()
}

fn get_or_store(ruby: &magnus::Ruby, var_name: magnus::RString, val: magnus::Value) -> Result<magnus::Value, magnus::Error> {
    let ctx = get_ctx();
    let bvr = ctx.beaver().map_err(BeaverRubyError::from)?;

    let script_file = ctx.script_file();

    let marshal: magnus::Value = ruby.class_object().const_get("Marshal")?;

    let cache = bvr.cache();
    let val_se = if let Some(proc) = magnus::block::Proc::from_value(val) {
        cache.get_or_set_user_variable(
            &script_file,
            unsafe { var_name.as_str()? },
            move || {
                let res: magnus::Value = proc.call(())?;
                let val: magnus::RString = marshal.funcall("dump", (res,))?;
                Ok::<String, BeaverRubyError>(val.to_string()?)
            }
        ).map_err(BeaverRubyError::from)?
    } else {
        cache.get_or_set_user_variable(
            &script_file,
            unsafe { var_name.as_str()? },
            move || {
                let res: magnus::RString = marshal.funcall("dump", (val,))?;
                Ok::<String, BeaverRubyError>(res.to_string()?)
            }
        ).map_err(BeaverRubyError::from)?
    };

    marshal.funcall("load", (val_se,))
}

pub fn register(ruby: &magnus::Ruby) -> Result<(), BeaverRubyError> {
    ruby.define_global_function("files_changed", magnus::function!(files_changed, -1))?;
    ruby.define_global_function("store", magnus::function!(store, 2))?;
    ruby.define_global_function("get", magnus::function!(get, 1))?;
    ruby.define_global_function("get_or_store", magnus::function!(get_or_store, 2))?;

    Ok(())
}
