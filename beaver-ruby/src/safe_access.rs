use std::sync::Arc;

use magnus::value::ReprValue;

use crate::{BeaverRubyContext, BeaverRubyError};

struct UnsafeSendable<T>(T);
unsafe impl<T> Send for UnsafeSendable<T> {}

pub struct SafeAccessRubyValue(pub(crate) magnus::value::Opaque<magnus::Value>, pub(crate) Arc<BeaverRubyContext>);

unsafe impl Send for SafeAccessRubyValue {}
unsafe impl Sync for SafeAccessRubyValue {}

impl SafeAccessRubyValue {
    pub fn into_value(self) -> magnus::Value {
        self.1.block_on(move || {
            let ruby = magnus::Ruby::get().unwrap();
            UnsafeSendable(ruby.get_inner(self.0))
        }).0
    }

    pub fn call_proc(&self) -> Result<(), magnus::Error> {
        let opaque = self.0;
        self.1.block_on(move || {
            let ruby = magnus::Ruby::get().unwrap();
            let value = ruby.get_inner(opaque);
            let _: magnus::Value = value.funcall("call", ())?;
            Ok::<(), BeaverRubyError>(())
        }).map_err(Into::into)
    }
}
