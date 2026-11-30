use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::Arc;

use camino::Utf8Path;
use serde::{Deserialize, Serialize};

use crate::BeaverError;
use crate::cache::Cache;
use crate::target::flag_writer::FlagWriter;

/// Check performs common checks. It can be seen as Beaver's equivalent of
/// ./configure
#[derive(Debug)]
pub struct Check {
    cache: Arc<Cache>
}

impl Check {
    pub(crate) fn new(cache: Arc<Cache>) -> Check {
        Check { cache }
    }

    pub fn cxx_stdlib(&self, cxx: &Utf8Path) -> crate::Result<CxxStdLib> {
        self.cache.get_or_probe_compiler_entry(cxx, "stdlib", || {
            CxxStdLib::detect(cxx, &[])
        }, None)
    }

    pub fn version(&self, cc: &Utf8Path) -> crate::Result<CCVersion> {
        self.cache.get_or_probe_compiler_entry(cc, "version", || {
            CCVersion::detect(cc)
        }, None)
    }

    #[cfg(target_os = "macos")]
    pub fn objc_cflags(&self, writer: &mut impl FlagWriter) -> crate::Result<()> {
        writer.write_flag("-fmodules");
        Ok(())
    }

    #[cfg(target_os = "macos")]
    pub fn objc_linker_flags(&self, writer: &mut impl FlagWriter) -> crate::Result<()> {
        writer.write_flag("-lobjc");
        Ok(())
    }

    #[cfg(not(target_os = "macos"))]
    pub fn objc_cflags(&self, writer: &mut impl FlagWriter) -> crate::Result<()> {
        use crate::tools;

        let cflags = self.cache.get_or_probe(tools::GNUSTEP_CONFIG.get(), "cflags", || {
            let output = Command::new(tools::GNUSTEP_CONFIG.get())
                .args(["--objc-flags"])
                .stdout(Stdio::piped())
                .output()
                .expect("Failed to get objc-flags from gnustep-config")
                .stdout;


            let cflags = shlex::bytes::Shlex::new(output.as_slice())
                .map(|arg| String::from_utf8(arg).expect("Invalid UTF-8"))
                .collect::<Vec<_>>();

            Ok(Arc::new(cflags))
        }, Some("determining cflags for Obj-C"))?;

        writer.extend(cflags.iter());

        Ok(())
    }

    #[cfg(not(target_os = "macos"))]
    pub fn objc_linker_flags(&self, writer: &mut impl FlagWriter) -> crate::Result<()> {
        use crate::tools;

        let cflags = self.cache.get_or_probe(tools::GNUSTEP_CONFIG.get(), "cflags", || {
            let output = Command::new(gnustep)
                .args(["--objc-libs", "--base-libs"])
                .stdout(Stdio::piped())
                .output()
                .expect("Failed to get objc-libs from gnustep-config")
                .stdout;

            let linker_flags = shlex::bytes::Shlex::new(output.as_slice())
                .map(|arg| String::from_utf8(arg).expect("Invalid UTF-8"))
                .collect::<Vec<_>>();
        }, Some("determining linker flags for Obj-C"))?;

        writer.extend(cflags.iter());

        Ok(())
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum CxxStdLib {
    LibCxx,
    LibStdCxx,
    Msvc
}

impl CxxStdLib {
    fn detect(cxx: &Utf8Path, extra_flags: &[&'static str]) -> Result<CxxStdLib, BeaverError> {
        let mut child = Command::new(cxx)
            .args(extra_flags)
            .args(["-x", "c++", "-E", "-dM", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|err| BeaverError::CouldntDetectCxxStdLib(err.to_string().into()))?;

        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(b"#include <cstddef>\n").map_err(|err| BeaverError::CouldntDetectCxxStdLib(err.to_string().into()))?;
        drop(stdin); // close stdin -> EOF

        let out = child.wait_with_output().map_err(|err| BeaverError::CouldntDetectCxxStdLib(err.to_string().into()))?;
        if !out.status.success() {
            return Err(BeaverError::CouldntDetectCxxStdLib(String::from_utf8_lossy(&out.stderr).to_string().into()));
        }

        let stdout = String::from_utf8_lossy(&out.stdout);
        for line in stdout.lines() {
            match line.split_whitespace().nth(1) {
                Some("_LIBCPP_VERSION") => return Ok(CxxStdLib::LibCxx),
                Some("__GLIBCXX__" | "_GLIBCXX_RELEASE") => return Ok(CxxStdLib::LibStdCxx),
                Some("_MSVC_STL_VERSION") => return Ok(CxxStdLib::Msvc),
                _ => {}
            }
        }

        Err(BeaverError::CouldntDetectCxxStdLib("not found in sample program".into()))
    }

    pub fn linker_flags(self) -> &'static [&'static str] {
        match self {
            CxxStdLib::LibCxx => &["-lc++"],
            CxxStdLib::LibStdCxx => &["-lstdc++"],
            CxxStdLib::Msvc => &[]
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            CxxStdLib::LibCxx => "libc++",
            CxxStdLib::LibStdCxx => "libstdc++",
            CxxStdLib::Msvc => "msvc",
        }
    }
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub enum CCVersion {
    Clang(semver::Version),
    Gcc(semver::Version),
    Emscripten(semver::Version),
    Icc(i32),
    Icx(i32)
}

impl CCVersion {
    fn detect(cc: &Utf8Path) -> crate::Result<CCVersion> {
        let mut proc = Command::new(cc)
            .stdout(Stdio::piped())
            .stdin(Stdio::piped())
            .args(["-E", "-x", "c", "-"])
            .spawn()
            .map_err(|err| BeaverError::CouldntDetectCCVersion(err.to_string().into()))?;

        let mut stdin = proc.stdin.take().expect("Failed to take stdin");
        stdin.write_all("#if defined(__EMSCRIPTEN__)\nemscripten\n__clang_major__.__clang_minor__.__clang_patchlevel__\n#elif defined(__clang_version__)\nclang\n__clang_major__.__clang_minor__.__clang_patchlevel__\n#elif defined(__INTEL_COMPILER)\nicc\n__INTEL_COMPILER\n#elif defined(__INTEL__LLVM_COMPILER)\nicx\n__INTEL_LLVM_COMPILER\n#else\ngcc\n__VERSION__\n#endif".as_bytes())
            .map_err(|err| BeaverError::CouldntDetectCCVersion(format!("Failed to pipe: {}", err).into()))?;
        drop(stdin);

        let output = proc.wait_with_output().map_err(|err| BeaverError::CouldntDetectCCVersion(err.to_string().into()))?;
        let output = str::from_utf8(&output.stdout).unwrap();

        let version = output.split("\n")
            .filter(|line| !line.starts_with("#"))
            .map(|line| line.replace(" ", ""))
            .collect::<Vec<String>>();
        let mut version = version.iter()
            .map(|line| line.trim())
            .filter(|line| *line != "");

        let ty = version.next().ok_or_else(|| BeaverError::CouldntDetectCCVersion("No compiler type returned by probe script".into()))?;
        let version = version.next().ok_or_else(|| BeaverError::CouldntDetectCCVersion("No version returned by probe script".into()))?;

        match ty {
            "clang" | "gcc" | "emscripten" => semver::Version::parse(version)
                .map(match ty {
                    "clang" => CCVersion::Clang,
                    "gcc" => CCVersion::Gcc,
                    "emscripten" => CCVersion::Emscripten,
                    _ => unreachable!()
                })
                .map_err(|err| BeaverError::CouldntDetectCCVersion(err.to_string().into())),
            "icc" | "icx" => version.parse::<i32>()
                .map(if ty == "icc" { CCVersion::Icc } else { CCVersion::Icx })
                .map_err(|err| BeaverError::CouldntDetectCCVersion(err.to_string().into())),
            _ => panic!("Unreachable match variant for cc type: {}", ty)
        }
    }
}
