use camino::Utf8PathBuf;

use crate::{BeaverRubyError, ext, get_ctx};

fn build_dir(ruby: &magnus::Ruby, args: magnus::RArray) -> Result<magnus::RString, magnus::Error> {
    let ctx = get_ctx();
    let args_len = args.len();
    if args_len == 0 {
        ctx.get_build_dir()
            .map(|s| ruby.str_new(s.as_str()))
            .map_err(Into::into)
    } else if args_len == 1 {
        let path: magnus::Value = args.pop()?;
        let path = ext::Path::try_from(path)?;
        let path: Utf8PathBuf = path.into();
        let str = ruby.str_new(path.as_str());
        ctx.set_build_dir(path);
        Ok(str)
    } else {
        Err(BeaverRubyError::TooManyArguments { function_name: "build_dir".to_string(), expected: "0 or 1 argument".to_string() }.into())
    }
}

pub fn register(ruby: &magnus::Ruby) -> Result<(), BeaverRubyError> {
    ruby.define_global_function("build_dir", magnus::function!(build_dir, -2))?;
    // deprecated TODO: add to project
    // ruby.define_global_function("add_global_cflags", magnus::function!(add_global_cflags, 1))?;
    // ruby.define_global_function("add_global_linker_flags", magnus::function!(add_global_linker_flags, 1))?;

    return Ok(());
}
