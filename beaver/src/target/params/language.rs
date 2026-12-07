use crate::lazy::ConstLazy;
use crate::target::flag_writer::FlagWriter;
use crate::tools::target_triple;
use crate::{Beaver, BeaverError, platform, tools};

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
    const SWIFT_RT: u8 = 1 << 3;

    const fn runtimes(self) -> u8 {
        use Language::*;

        match self {
            C => 0,
            CXX => Self::CXX_RT,
            OBJC => Self::OBJC_RT,
            OBJCXX => Self::OBJC_RT | Self::CXX_RT,
            Rust => Self::RUST_RT,
            Swift => Self::SWIFT_RT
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

        if needed & Self::SWIFT_RT != 0 {
            flags.extend(swift_linker_flags().iter());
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

#[cfg(target_os = "macos")]
fn swift_linker_flags<'a>() -> &'a [String] {
    static SWIFT_LINKER_FLAGS: ConstLazy<Vec<String>> = ConstLazy::new(|| {
        let sdk_paths_lookup = platform::darwin::sdk_path::get_sdk_paths();
        let sdk_paths = sdk_paths_lookup.get(target_triple());

        let sdk_name = &sdk_paths.sdk_name;
        let sdk_root = &sdk_paths.sdk_root;
        let toolchain_path = &sdk_paths.toolchain_path;

        let sdk_frameworks_path = sdk_root.join("System/Library/Frameworks");
        let sdk_include_path = sdk_root.join("usr/include");
        let sdk_link_path = sdk_root.join("usr/lib");
        let toolchain_link_base_path_swift = toolchain_path.join("usr/lib/swift");
        let toolchain_link_path_swift = toolchain_link_base_path_swift.join(sdk_name);

        let linker_flags = [
            "--sysroot",
            sdk_root.to_str().expect("should be UTF-8"),
            "-F",
            sdk_frameworks_path.to_str().expect("should be UTF-8"),
            "-I",
            sdk_include_path.to_str().expect("should be UTF-8"),
            "-L",
            sdk_link_path.to_str().expect("should be UTF-8"),
            "-L",
            toolchain_link_path_swift.to_str().expect("should be UTF-8")
        ];

        linker_flags.into_iter().map(|str| str.to_string()).collect()
    });

    SWIFT_LINKER_FLAGS.get()
}

#[cfg(not(target_os = "macos"))]
fn swift_linker_flags<'a>() -> &'a [String] {
    log::warn!("Linking to swift on non-macos is not fully supported yet, pull requests are welcome");
    return &[];
}
