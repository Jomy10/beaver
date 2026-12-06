use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::nonpoison::Mutex;

use log::*;

use crate::BeaverError;

pub type PhaseHook = Box<dyn FnOnce() -> Result<(), Box<dyn std::error::Error + Send + Sync>> + Send>;

pub struct PhaseHooks {
    hooks: Mutex<[[Vec<PhaseHook>; 2]; 2]>,
    is_draining: AtomicBool
}

impl PhaseHooks {
    pub(crate) fn new() -> Self {
        Self {
            hooks: Mutex::new([[Vec::new(), Vec::new()], [Vec::new(), Vec::new()]]),
            is_draining: false.into()
        }
    }

    pub fn run(&self, phase: Phase, step: PhaseStep) -> crate::Result<()> {
        // Prevent hooks calling build/run to call the hooks again and deadlocking
        if self.is_draining.swap(true, Ordering::SeqCst) { return Ok(()); };
        let mut hooks = self.hooks.lock();
        let hooks = &mut hooks[phase as usize];
        let step_hooks = &mut hooks[step as usize];
        trace!("Running {} {} hooks", step_hooks.len(), phase.as_ref());
        for hook in step_hooks.drain(..) {
            hook().map_err(|err| BeaverError::HookError(phase, err))?;
        }
        if self.is_draining.swap(false, Ordering::SeqCst) { return Ok(()); };
        Ok(())
    }

    pub fn add_hook(&self, phase: Phase, step: PhaseStep, hook: PhaseHook) {
        let mut hooks = self.hooks.lock();
        let hooks = &mut hooks[phase as usize];
        let step_hooks = &mut hooks[step as usize];
        step_hooks.push(hook);
    }
}

#[derive(Clone, Copy, Debug, strum::AsRefStr, strum::Display)]
#[repr(usize)]
#[strum(serialize_all = "kebab_case")]
pub enum Phase {
    Pre,
    Post
}

#[derive(Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum PhaseStep {
    Build,
    Run,
}

impl TryFrom<&str> for PhaseStep {
    type Error = BeaverError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        match value {
            "build" => Ok(PhaseStep::Build),
            "run" => Ok(PhaseStep::Run),
            _ => Err(BeaverError::InvalidPhaseStep(value.to_string()))
        }
    }
}

impl std::fmt::Debug for PhaseHooks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let hooks = self.hooks.lock();
        f.write_fmt(format_args!("PhaseHooks(pre: {}, post: {})", hooks[Phase::Pre as usize].len(), hooks[Phase::Post as usize].len()))
    }
}
