use std::cell::UnsafeCell;
use std::sync::Arc;

use crate::BeaverError;

#[allow(unused)]
#[derive(Debug)]
pub struct Lazy<T> {
    data: std::sync::OnceLock<crate::Result<T>>,
    init: UnsafeCell<Option<Box<dyn FnOnce() -> crate::Result<T>>>>
}

// SAFETY: `init` is only touched inside `get_or_init` closure, which
// is guaranteed to be accessed only once, so not concurrent access
unsafe impl<T: Send + Sync> Send for Lazy<T> {}
unsafe impl<T: Send + Sync> Sync for Lazy<T> {}

#[allow(unused)]
impl<T> Lazy<T> {
    pub fn new(f: impl FnOnce() -> Result<T, BeaverError> + 'static) -> Self {
        Self {
            data: std::sync::OnceLock::new(),
            init: UnsafeCell::new(Some(Box::new(f)))
        }
    }

    pub fn get(&self) -> Result<&T, BeaverError> {
        self.data
            .get_or_init(|| {
                let init = unsafe { self.init.get().as_mut() }.unwrap();
                init.take().unwrap()()
                    .map_err(|err| BeaverError::Arc(Arc::new(err)))
            }).as_ref()
            .map_err(|err| err.try_clone().unwrap())
    }
}

/// The same as `Lazy`, but can be used in a const context and can't capture anything
#[derive(Debug)]
pub struct ConstLazy<T> {
    data: std::sync::OnceLock<T>,
    init: fn() -> T
}

// unsafe impl<T: Send + Sync> Sync for SyncConstLazy<T> {}

impl<T> ConstLazy<T> {
    pub const fn new(init: fn() -> T) -> Self {
        Self {
            data: std::sync::OnceLock::new(),
            init
        }
    }

    pub fn get(&self) -> &T {
        self.data
            .get_or_init(self.init)
    }
}
