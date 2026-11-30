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

    pub fn call_proc<A: magnus::ArgList + 'static>(&self, a: UnsafeSendable<A>) -> Result<(), BeaverRubyError> {
        let opaque = self.0;
        self.1.block_on(move || {
            let ruby = magnus::Ruby::get().unwrap();
            let value = ruby.get_inner(opaque);
            let _: magnus::Value = value.funcall("call", unsafe { a.take() })?;
            Ok::<(), BeaverRubyError>(())
        })
    }

    pub fn proc_params(&self) -> Result<UnsafeSendable<ProcParams>, BeaverRubyError> {
        let opaque = self.0;
        self.1.block_on(move || {
            let mut proc_params = ProcParams::default();
            let ruby = magnus::Ruby::get().unwrap();
            let value = ruby.get_inner(opaque);
            let params: magnus::RArray = value.funcall("parameters", ())?;
            params.into_iter().map(|v: magnus::Value| {
                let arr = magnus::RArray::from_value(v).unwrap();
                let ty: magnus::Symbol = arr.entry(0)?;
                let name: magnus::Symbol = arr.entry(1)?;

                match ty.name()?.as_ref() {
                    "opt" => proc_params.opt.push(name),
                    "keyreq" => proc_params.keyreq.push(name),
                    _ => todo!()
                }

                Ok::<(), BeaverRubyError>(())
            }).collect::<Result<(), BeaverRubyError>>()?;
            Ok(UnsafeSendable(proc_params))
        })
    }
}

#[derive(Default)]
pub struct ProcParams {
    pub opt: Vec<magnus::Symbol>,
    pub keyreq: Vec<magnus::Symbol>,
}
