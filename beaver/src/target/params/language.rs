use crate::target::flag_writer::FlagWriter;
use crate::{Beaver, BeaverError, tools};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, strum::Display)]
pub enum Language {
    C,
    #[strum(serialize = "C++")]
    CXX,
    #[strum(serialize = "Obj-C")]
    OBJC,
    #[strum(serialize = "Obj-C++")]
    OBJCXX,

    Rust,
    Swift,
}

impl Language {
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_uppercase().as_str() {
            "C" => Some(Self::C),
            "CXX" | "C++" | "CPP" => Some(Self::CXX),
            "OBJ-C" | "OBJC" => Some(Self::OBJC),
            "OBJ-CXX" | "OBJ-CPP" | "OBJ-C++" |
                "OBJ_CXX" | "OBJ_CPP" | "OBJ_C++" |
                "OBJCXX" | "OBJCPP" | "OBJC++" => Some(Self::OBJCXX),
            _ => None
        }
    }

    pub fn try_parse(s: &str) -> Result<Self, BeaverError> {
        Self::parse(s).ok_or_else(|| BeaverError::InvalidLanguage(s.to_string()))
    }

    pub fn is_objc(self) -> bool {
        self == Language::OBJC || self == Language::OBJCXX
    }

    const CXX_RT: u8 = 1 << 0;
    const OBJC_RT: u8 = 1 << 1;
    const RUST_RT: u8 = 1 << 2;
    // const SWIFT_RT: u8 = 1 << 0;

    const fn runtimes(self) -> u8 {
        use Language::*;

        match self {
            C => 0,
            CXX => Self::CXX_RT,
            OBJC => Self::OBJC_RT,
            OBJCXX => Self::OBJC_RT | Self::CXX_RT,
            Rust => Self::RUST_RT,
            Swift => 0
        }
    }

    pub(crate) fn linker_flags(ctx: &Beaver, from: Language, to: Language, flags: &mut impl FlagWriter) -> crate::Result<()> {
        let needed = from.runtimes() & !to.runtimes();
        if needed == 0 {
            return Ok(());
        }

        if needed & Self::CXX_RT != 0 {
            flags.extend_from_slice(ctx.check().cxx_stdlib(&tools::CXX.get().path)?.linker_flags());
        }

        if needed & Self::OBJC_RT != 0 {
            ctx.check().objc_linker_flags(flags)?;
        }

        if needed & Self::RUST_RT != 0 {
            flags.extend_from_slice(rust_native_libs());
        }

        Ok(())
    }
}

// TODO for rust: rustc --print native-static-libs --crate-type staticlib src/lib.rs
// -> get the link flags to link against the library. Do this for each rust target
// separately instead of globally here
#[cfg(target_os = "macos")]
fn rust_native_libs() -> &'static [&'static str] {
    &["-lSystem", "-lc", "-lm"]
}

#[cfg(not(target_os = "macos"))]
fn rust_native_libs() -> &'static [&'static str] {
    &["-lpthread", "-ldl", "-lm"]
}
