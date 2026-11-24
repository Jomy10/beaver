use camino::Utf8PathBuf;

use crate::{BeaverRubyError, get_ctx};

fn build_dir(str: String) {
    let ctx = get_ctx();
    ctx.set_build_dir(Utf8PathBuf::from(str.as_str()));
}

pub fn register(ruby: &magnus::Ruby) -> Result<(), BeaverRubyError> {
    ruby.define_global_function("build_dir", magnus::function!(build_dir, 1))?;
    // deprecated
    // ruby.define_global_function("add_global_cflags", magnus::function!(add_global_cflags, 1))?;
    // ruby.define_global_function("add_global_linker_flags", magnus::function!(add_global_linker_flags, 1))?;

    return Ok(());
}
