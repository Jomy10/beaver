use beaver::cache::CCVersion;
use beaver::tools::{self};
use camino::Utf8Path;
use magnus::{Module, Object};

use crate::{BeaverRubyError, get_ctx};

#[magnus::wrap(class = "Version")]
struct Version(#[allow(unused)] beaver::target::params::Version);

impl Version {
    // TODO: major, minor, patch functions + > < >= ==, ...
}

#[magnus::wrap(class = "CC")]
struct CC(CCVersion);

impl CC {
    fn compiler(&self) -> magnus::Symbol {
        let ruby = unsafe { magnus::Ruby::get_unchecked() };
        match self.0 {
            CCVersion::Clang(_) => ruby.to_symbol("clang"),
            CCVersion::Gcc(_) => ruby.to_symbol("gcc"),
            CCVersion::Emscripten(_) => ruby.to_symbol("emscripten"),
            CCVersion::Icc(_) => ruby.to_symbol("icc"),
            CCVersion::Icx(_) => ruby.to_symbol("icx"),
        }
    }

    fn version(&self) -> Version {
        match &self.0 {
            CCVersion::Clang(version) |
            CCVersion::Gcc(version) |
            CCVersion::Emscripten(version) => Version(beaver::target::params::Version::Semver(version.clone())),
            CCVersion::Icc(i) |
            CCVersion::Icx(i) => Version(beaver::target::params::Version::Integer(*i))
        }
    }
}

fn cc_version(cc: &Utf8Path) -> Result<CC, BeaverRubyError> {
    let ctx = get_ctx();
    let bvr = ctx.beaver()?;
    let check = bvr.check();
    Ok(CC(check.version(cc)?))
}

fn cxx_stdlib(ruby: &magnus::Ruby) -> Result<magnus::Symbol, magnus::Error> {
    Ok(ruby.to_symbol(
        get_ctx().beaver().map_err(BeaverRubyError::from)?
            .check()
            .cxx_stdlib(&tools::CXX.get().path)
            .map_err(BeaverRubyError::from)?
            .as_str()
            .replace("+", "x")
    ))
}

pub fn register(ruby: &magnus::Ruby) -> Result<(), BeaverRubyError> {
    let _version_class = ruby.define_class("Version", ruby.class_object())?;

    let cc_class = ruby.define_class("CC", ruby.class_object())?;
    cc_class.define_method("compiler", magnus::method!(CC::compiler, 0))?;
    cc_class.define_method("version", magnus::method!(CC::version, 0))?;

    let check = ruby.define_module("CHECK")?;
    check.define_singleton_method("cc_version", magnus::function!(|| cc_version(&tools::CC.get().path).map_err(Into::<magnus::Error>::into), 0))?;
    check.define_singleton_method("cxx_version", magnus::function!(|| cc_version(&tools::CXX.get().path).map_err(Into::<magnus::Error>::into), 0))?;
    check.define_singleton_method("cxx_stdlib", magnus::function!(cxx_stdlib, 0))?;

    Ok(())
}
