use std::sync::Arc;

use magnus::value::ReprValue;
use utils::UnsafeSendable;

use crate::{BeaverRubyContext, BeaverRubyError};

// struct UnsafeSendable<T>(T);
//
// unsafe impl<T> Send for UnsafeSendable<T> {}
//
// impl<T> UnsafeSendable<T> {
//     unsafe fn get(&self) -> &T {
//         &self.0
//     }
//
//     unsafe fn take(self) -> T {
//         self.0
//     }
// }

pub struct SafeAccessRubyValue(pub(crate) magnus::value::Opaque<magnus::Value>, pub(crate) Arc<BeaverRubyContext>);

unsafe impl Send for SafeAccessRubyValue {}
unsafe impl Sync for SafeAccessRubyValue {}

impl SafeAccessRubyValue {
    pub fn new(v: impl ReprValue, ctx: Arc<BeaverRubyContext>) -> Self {
        Self(magnus::value::Opaque::from(v.as_value()), ctx)
    }

    pub fn into_value(self) -> magnus::Value {
        self.1.block_on(move || {
            let ruby = magnus::Ruby::get().unwrap();
            UnsafeSendable(ruby.get_inner(self.0))
        }).0
    }

    pub fn call_proc<A: magnus::ArgList + 'static>(&self, a: UnsafeSendable<A>) -> Result<(), magnus::Error> {
        let opaque = self.0;
        self.1.block_on(move || {
            let ruby = magnus::Ruby::get().unwrap();
            let value = ruby.get_inner(opaque);
            let _: magnus::Value = value.funcall("call", unsafe { a.take() })?;
            Ok::<(), BeaverRubyError>(())
        }).map_err(Into::into)
    }
}
