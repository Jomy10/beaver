use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::OnceLock;

use camino::{Utf8Path, Utf8PathBuf};
use log::*;
use target_lexicon::{OperatingSystem, Triple};

use crate::lazy::ConstLazy;

// TODO: should this be async as well? which, etc -> convert to async variants
#[derive(Default)]
pub struct Tool<'a> {
    name: &'a str,
    aliases: Option<&'a [&'a str]>,
    env: Option<&'a str>
}

impl<'a> Tool<'a> {
    fn path_from_env_var(env_var: &str) -> Option<Utf8PathBuf> {
        if let Some(path) = std::env::var_os(env_var) {
            let pathbuf = PathBuf::from(&path);
            if pathbuf.exists() {
                return Some(Utf8PathBuf::from_path_buf(pathbuf).unwrap());
            } else {
                match path.to_str() {
                    Some(path) => match utils::which(path, ENV_PATH.get().iter(), ENV_PATHEXT.get().as_ref().map(|v| v.as_slice())) {
                        Some(path) => return Some(Utf8PathBuf::from_path_buf(path).unwrap()),
                        None => warn!("Environment variable `{}` does not point to a valid path", env_var)
                    },
                    None => warn!("Environment variable `{}` contains an invalid UTF-8 string", env_var)
                }
            }
        }

        return None;
    }

    fn find(&self) -> Utf8PathBuf {
        if let Some(env) = self.env {
            if let Some(path) = Self::path_from_env_var(env) {
                return path;
            }
        }

        let path_ext = ENV_PATHEXT.get().as_ref().map(|v| v.as_slice());

        if let Some(path) = utils::which(self.name, ENV_PATH.get().iter(), path_ext) {
            return Utf8PathBuf::from_path_buf(path).unwrap();
        }

        if let Some(aliases) = self.aliases {
            for alias in aliases {
                if let Some(path) = utils::which(alias, ENV_PATH.get().iter(), path_ext) {
                    return Utf8PathBuf::from_path_buf(path).unwrap();
                }
            }
        }

        trace!("PATH: {:?}", ENV_PATH.get());
        trace!("PATHEXT: {:?}", ENV_PATHEXT.get());

        panic!("Can't find `{}` in path", self.name)
    }
}

#[derive(Clone)]
pub struct Compiler {
    pub path: Utf8PathBuf,
    invoke_args: Option<OnceLock<String>>,
    invoke_args_fn: Option<fn(&Utf8Path) -> String>,
}

impl Compiler {
    fn new(path: Utf8PathBuf) -> Self {
        Self {
            path: path,
            invoke_args: None,
            invoke_args_fn: None
        }
    }

    fn new_from_tool<'a>(tool: Tool<'a>) -> Self {
        Self {
            path: tool.find(),
            invoke_args: None,
            invoke_args_fn: None
        }
    }

    fn new_with_args<'a>(tool: Tool<'a>, invoke_args: fn(&Utf8Path) -> String) -> Self {
        let cc = tool.find();
        Self {
            path: cc,
            invoke_args: Some(OnceLock::new()),
            invoke_args_fn: Some(invoke_args),
        }
    }

    pub fn invoke_str<'a>(&'a self) -> &'a str {
        if let Some(args) = &self.invoke_args {
            args.get_or_init(|| self.invoke_args_fn.unwrap()(&self.path))
        } else {
            self.path.as_str()
        }
    }
}

static TARGET_TRIPLE: OnceLock<Triple> = OnceLock::new();

pub fn set_target_triple(triple: Triple) {
    if TARGET_TRIPLE.set(triple).is_err() {
        panic!("Target triple already initialized {:?} (bug)", TARGET_TRIPLE.get());
    }
}

pub fn target_triple() -> &'static Triple {
    &TARGET_TRIPLE.get_or_init(|| Triple::host())
}

pub static ENV_PATH: ConstLazy<Vec<PathBuf>> = ConstLazy::new(|| utils::path().expect("PATH environment variable not defined") );
pub static ENV_PATHEXT: ConstLazy<Option<Vec<OsString>>> = ConstLazy::new(|| utils::pathext() );

pub static NINJA: ConstLazy<Utf8PathBuf> = ConstLazy::new(|| Tool { name: "ninja", ..Default::default() }.find());

pub static CC: ConstLazy<Compiler> = ConstLazy::new(|| {
    Compiler::new_with_args(match target_triple().operating_system {
        OperatingSystem::Emscripten => Tool { name: "emcc", ..Default::default() },
        _ => Tool { name: "cc", aliases: Some(&["clang", "gcc", "zig", "icx", "icc"]), env: Some("CC") }
    }, |cc| if cc.file_name() == Some("zig") { format!("{} cc", cc) } else { cc.to_string() })
});

pub static CXX: ConstLazy<Compiler> = ConstLazy::new(|| {
    Compiler::new_with_args(match target_triple().operating_system {
        OperatingSystem::Emscripten => Tool { name: "em++", ..Default::default() },
        _ => Tool { name: "cxx", aliases: Some(&["clang++", "g++", "zig", "icpx", "icpc"]), env: Some("CXX") }
    }, |cxx| if cxx.file_name() == Some("zig") { format!("{} cxx", cxx) } else { cxx.to_string() })
});

pub static GNUSTEP_CONFIG: ConstLazy<Utf8PathBuf> = ConstLazy::new(|| Tool { name: "gnustep-config", ..Default::default() }.find());

pub static LINKER: ConstLazy<Compiler> = ConstLazy::new(|| {
    if let Some(path) = Tool::path_from_env_var("LINKER") {
        Compiler::new(path)
    } else {
        CC.get().clone()
    }
});

pub static LINKERXX: ConstLazy<Compiler> = ConstLazy::new(|| {
    if let Some(path) = Tool::path_from_env_var("LINKERXX") {
        Compiler::new(path)
    } else {
        CXX.get().clone()
    }
});

pub static AR: ConstLazy<Compiler> = ConstLazy::new(|| {
    Compiler::new_from_tool(match target_triple().operating_system {
        OperatingSystem::Emscripten => Tool { name: "emar", ..Default::default() },
        _ => Tool { name: "ar", aliases: None, env: Some("AR") },
    })
});

pub static PKG_CONFIG: ConstLazy<Utf8PathBuf> = ConstLazy::new(|| {
    Tool { name: "pkgconf", aliases: Some(&["pkg-config", "pkgconfig", "pkg-conf"]), env: Some("PKG_CONFIG") }.find()
});

pub static CMAKE: ConstLazy<Utf8PathBuf> = ConstLazy::new(|| {
    Tool { name: "cmake", env: Some("CMAKE"), ..Default::default() }.find()
});

pub static CARGO: ConstLazy<Utf8PathBuf> = ConstLazy::new(|| {
    Tool { name: "cargo", env: Some("CARGO"), ..Default::default() }.find()
});

pub static SWIFT: ConstLazy<Utf8PathBuf> = ConstLazy::new(|| {
    Tool { name: "swift", env: Some("SWIFT"), ..Default::default() }.find()
});

pub static MESON: ConstLazy<Utf8PathBuf> = ConstLazy::new(|| {
    Tool { name: "meson", env: Some("MESON"), ..Default::default() }.find()
});

pub static SH: ConstLazy<Utf8PathBuf> = ConstLazy::new(|| {
    Tool { name: "sh", aliases: Some(&["zsh", "bash", "fish", "csh", "tcsh", "ksh", "powershell"]), env: Some("SHELL") }.find()
});

#[cfg(target_os = "macos")]
pub static XCRUN: ConstLazy<Utf8PathBuf> = ConstLazy::new(|| {
    Tool { name: "xcrun", ..Default::default() }.find()
});

#[cfg(target_os = "macos")]
pub static XCODE_SELECT: ConstLazy<Utf8PathBuf> = ConstLazy::new(|| {
    Tool { name: "xcode-select", ..Default::default() }.find()
});
