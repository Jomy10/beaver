#![feature(once_cell_try)]

moduse!(error);

use std::cell::Cell;
use std::mem::ManuallyDrop;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use log::*;
use beaver::{Beaver, BeaverError, OptimizationMode};
use beaver_ruby::BeaverRubyContext;
use camino::{Utf8Path, Utf8PathBuf};
use target_lexicon::Triple;
use utils::moduse;
use utils::path::IntoUtf8PathBuf;

pub fn beaver(
    base_dir: Utf8PathBuf,
    color_enabled: Option<bool>,
    target_triple: Triple,
    opt: OptimizationMode,
    debug: bool,
    verbose: bool,

    script_file: Utf8PathBuf,
) -> crate::Result<()> {
    let (_bvr, _rb) = execute_beaver_script(base_dir, color_enabled, target_triple, opt, debug, verbose, script_file)?;

    Ok(())
}

/// Initializes ruby and beaver
pub fn execute_beaver_script<'a>(
    base_dir: impl IntoUtf8PathBuf + 'a,
    color_enabled: Option<bool>,
    target_triple: Triple,
    opt: OptimizationMode,
    debug: bool,
    verbose: bool,

    script_file: impl AsRef<Path>
) -> crate::Result<(Arc<Beaver>, Arc<BeaverRubyContext>)> {
    let bvr: OnceLock<Arc<Beaver>> = OnceLock::new();

    let base_dir = base_dir.into_utf8_path_buf().map_err(|err| crate::Error::NonUTF8Path(err))?;
    let init_fn = Cell::from(Some(move |build_dir: Option<&Utf8Path>| {
        let build_dir = base_dir.join(build_dir.map(|s| s.as_str()).unwrap_or("build"));
        Beaver::new(
            base_dir,
            build_dir,
            color_enabled,
            target_triple,
            opt,
            debug, verbose
        )
    }));
    let get_or_init_bvr: Arc<Box<dyn Fn(Option<&Utf8Path>) -> std::result::Result<Arc<Beaver>, BeaverError>>> = Arc::new(Box::new(move |build_dir| {
        bvr.get_or_try_init(|| init_fn.replace(None).unwrap()(build_dir)).cloned()
    }));

    let rb = BeaverRubyContext::new(get_or_init_bvr.clone())?;
    rb.execute_script(script_file)?;

    return Ok(((*get_or_init_bvr)(None)?.clone(), rb));
}

/// This consumes the values inside of the Arc's. The user must make sure that
/// the values are not used after calling this function.
pub unsafe fn close(
    bvr: Arc<Beaver>,
    rb: Arc<BeaverRubyContext>
) -> crate::Result<()> {
    debug!("Closing contexts. Reference counts are:");
    debug!("Beaver: {}", Arc::strong_count(&bvr));
    debug!("Ruby: {}", Arc::strong_count(&rb));

    // Close ruby -> it holds beaver, so we close this first
    unsafe { beaver_ruby::close(rb)?; }

    let bvr_raw = Arc::into_raw(bvr) as *mut Beaver;
    let bvr = unsafe { bvr_raw.read() };
    bvr.close()?;
    drop(unsafe { Arc::from_raw(bvr_raw as *const ManuallyDrop<Beaver>) });

    Ok(())
}
