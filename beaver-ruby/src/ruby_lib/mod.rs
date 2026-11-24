use crate::BeaverRubyError;

mod project_accessor;
pub(crate) mod target_accessor;
mod project;
mod target;
pub(crate) mod dependency;
mod globals;
mod phase_hooks;
mod command;
mod target_triple;
mod cache;
mod compiler_constants;
mod check;

pub fn register(ruby: &magnus::Ruby) -> Result<(), BeaverRubyError> {
    project_accessor::register(ruby)?;
    target_accessor::register(ruby)?;
    project::register(ruby)?;
    target::register(ruby)?;
    dependency::register(ruby)?;
    globals::register(ruby)?;
    phase_hooks::register(ruby)?;
    command::register(ruby)?;
    target_triple::register(ruby)?;
    cache::register(ruby)?;
    compiler_constants::register(ruby)?;
    check::register(ruby)?;

    Ok(())
}
