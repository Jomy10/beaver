use std::ffi::{self, OsString};

use crate::cache::CCVersion;
use crate::target::flag_writer::FlagWriter;
use crate::BeaverError;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum OptimizationMode {
    Debug,
    Release
    // TODO:
    // - Size (-Os)
    // - Fast (-Ofast)
    // - MinimalSize (-Oz)
}

use OptimizationMode::*;

// TODO: -march=native -msse4.1 -> C settings (in project?) (https://www.youtube.com/watch?v=egG5Kraswhc)
// lazy_static! {
//     static ref cflags_release: Vec<&'static str> = {
//         let mut v = ["-O3", "-flto", "-DNDEBUG", "-DRELEASE"].to_vec();
//         match &*tools::cc_version {
//             CCVersion::Clang(ver) => if ver.major >= 18 { v.push("-ffat-lto-objects") },
//             CCVersion::Gcc(_) => v.push("-ffat-lto-objects"),
//             _ => {}
//         }
//         return v;
//     };
//
//     static ref linker_flags_release: Vec<&'static str> = {
//         let mut v = ["-O3", "-flto"].to_vec();
//         match &*tools::cc_version {
//             CCVersion::Clang(ver) => if ver.major >= 18 { v.push("-ffat-lto-objects") },
//             CCVersion::Gcc(_) => v.push("-ffat-lto-objects"),
//             _ => {}
//         }
//         return v;
//     };
// }

/// see: [Options That Control Optimization](https://gcc.gnu.org/onlinedocs/gcc/Optimize-Options.html)
impl OptimizationMode {
    // Flags //
//     pub fn cflags(&self) -> &[&str] {
//         match self {
//             Debug => &["-g", "-O0", "-DDEBUG"],
//             Release => cflags_release.as_slice(),
//         }
//     }
//
//     pub fn linker_flags(&self) -> &[&str] {
//         match self {
//             Debug => &["-g", "-O0"],
//             Release => linker_flags_release.as_slice()
//         }
//     }
    pub fn cflags(&self, cc_version: &CCVersion, out: &mut impl FlagWriter) {
        match self {
            Debug => {
                out.extend_from_slice(&["-g", "-O0", "-DDEBUG"]);
            },
            Release => {
                out.extend_from_slice(&["-O3", "-flto", "-DNDEBUG", "-DRELEASE", "-DRELEASE_FAST"]);
                match cc_version {
                    CCVersion::Clang(ver) => if ver.major >= 18 { out.write_flag("-ffat-lto-objects") },
                    CCVersion::Gcc(_) => out.write_flag("-ffat-lto-objects"),
                    _ => {}
                }
            }
        }
    }

    pub fn linker_flags(&self, cc_version: &CCVersion, out: &mut impl FlagWriter) {
        match self {
            Debug => out.extend_from_slice(&["-g", "-O0"]),
            Release => {
                out.extend_from_slice(&["-O3", "-flto"]);
                match cc_version {
                    CCVersion::Clang(ver) => if ver.major >= 18 { out.write_flag("-ffat-lto-objects") },
                    CCVersion::Gcc(_) => out.write_flag("-ffat-lto-objects"),
                    _ => {}
                }
            },
        }
    }

    pub fn cargo_flags(&self) -> &[&str] {
        match self {
            Debug => &[],
            Release => &["--release"],
        }
    }

    // Names //
    pub fn cmake_name(&self) -> &'static str {
        match self {
            Debug => "Debug",
            Release => "Release",
        }
    }

    pub fn lowercase_name(&self) -> &'static str {
        match self {
            Debug => "debug",
            Release => "release",
        }
    }

    pub fn cargo_name(&self) -> &'static str {
        self.lowercase_name()
    }

    pub fn swift_name(&self) -> &'static str {
        self.lowercase_name()
    }

    pub fn valid_identifiers() -> [&'static str; 2] {
        [Self::Debug.lowercase_name(), Self::Release.lowercase_name()]
    }
}

impl std::fmt::Display for OptimizationMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.lowercase_name())
    }
}

impl TryFrom<&str> for OptimizationMode {
    type Error = BeaverError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        match value.to_lowercase().as_str() {
            "debug" => Ok(Debug),
            "release" => Ok(Release),
            _ => Err(BeaverError::InvalidOptimizationMode(value.to_string()))
        }
    }
}

impl Into<String> for OptimizationMode {
    fn into(self) -> String {
        self.lowercase_name().to_string()
    }
}

impl Into<ffi::OsString> for OptimizationMode {
    fn into(self) -> OsString {
        OsString::from(self.lowercase_name())
    }
}

impl Default for OptimizationMode {
    fn default() -> Self {
        Self::Debug
    }
}
