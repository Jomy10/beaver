use beaver::phase_hook::{Phase, PhaseStep};
use utils::UnsafeSendable;

use crate::safe_access::SafeAccessRubyValue;
use crate::{BeaverRubyError, ext, flush, get_ctx, get_ctx_arc};

fn register_phase_hook(phase: Phase, args: &[magnus::Value]) -> Result<(), magnus::Error> {
    let args = magnus::scan_args::scan_args::<
        (magnus::Value,), // required (step name)
        (),
        // (magnus::Value,), // TODO: check optional (proc)
        (), // splat
        (), // trailing
        (), // keyword
        magnus::block::Proc,
    >(args)?;

    let ctx = get_ctx_arc();
    let bvr = ctx.beaver().map_err(BeaverRubyError::from)?;

    let step = ext::StringOrSymbol::try_from(args.required.0)?;
    let step = PhaseStep::try_from(step.as_cow()?.as_ref()).map_err(BeaverRubyError::from)?;
    let block = SafeAccessRubyValue::new(args.block, ctx);

    bvr.hooks().add_hook(phase, step, Box::new(move || {
        let res = block.call_proc(UnsafeSendable(()));
        _ = flush(get_ctx());
        res.map_err(|err| Box::new(err) as _)
    }));

    Ok(())
}

fn pre(args: &[magnus::Value]) -> Result<(), magnus::Error> {
    register_phase_hook(Phase::Pre, args)
}

fn post(args: &[magnus::Value]) -> Result<(), magnus::Error> {
    register_phase_hook(Phase::Post, args)
}

pub fn register(ruby: &magnus::Ruby) -> Result<(), BeaverRubyError> {
    ruby.define_global_function("pre", magnus::function!(pre, -1))?;
    ruby.define_global_function("post", magnus::function!(post, -1))?;

    Ok(())
}
