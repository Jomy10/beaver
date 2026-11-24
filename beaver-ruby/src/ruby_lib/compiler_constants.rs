use beaver::tools::Compiler;
use beaver::tools;
use camino::Utf8Path;
use magnus::{Module, Object};

use crate::{BeaverRubyError, ext, get_ctx};

#[magnus::wrap(class = "Tool")]
enum Tool {
    Compiler(&'static Compiler),
    Path(&'static Utf8Path),
}

impl Tool {
    fn to_s(&self) -> magnus::RString {
        let ruby = unsafe { magnus::Ruby::get_unchecked() };
        match self {
            Tool::Compiler(compiler) => ruby.str_new(compiler.invoke_str()),
            Tool::Path(path) => ruby.str_new(path.as_str()),
        }
    }

    fn path(&self) -> magnus::RString {
        let ruby = unsafe { magnus::Ruby::get_unchecked() };
        match self {
            Tool::Compiler(compiler) => ruby.str_new(compiler.path.as_str()),
            Tool::Path(path) => ruby.str_new(path.as_str()),
        }
    }
}

fn get_tool(name: magnus::Value) -> Result<Option<Tool>, magnus::Error> {
    let name = ext::StringOrSymbol::try_from(name)?;

    let tool = match name.as_cow()?.to_uppercase().as_str() {
        "CC" => Some(Tool::Compiler(tools::CC.get())),
        "CXX" => Some(Tool::Compiler(tools::CXX.get())),
        "LINKER" => Some(Tool::Compiler(tools::LINKER.get())),
        "LINKERXX" => Some(Tool::Compiler(tools::LINKERXX.get())),
        "GNUSTEP_CONFIG" => Some(Tool::Path(tools::GNUSTEP_CONFIG.get())),
        "PKGCONFIG" => Some(Tool::Path(tools::PKG_CONFIG.get())),
        "CMAKE" => Some(Tool::Path(tools::CMAKE.get())),
        "CARGO" => Some(Tool::Path(tools::CARGO.get())),
        "SWIFT" => Some(Tool::Path(tools::SWIFT.get())),
        "MESON" => Some(Tool::Path(tools::MESON.get())),
        _ => None,
    };

    Ok(tool)
}

fn opt(ruby: &magnus::Ruby) -> Result<magnus::Symbol, magnus::Error> {
    Ok(ruby.to_symbol(get_ctx()
        .beaver()
        .map_err(BeaverRubyError::from)?
        .optimization_mode()
        .to_string()))
}

pub fn register(ruby: &magnus::Ruby) -> Result<(), BeaverRubyError> {

    ruby.define_global_function("OPT", magnus::function!(opt, 0))?;

    let tools = ruby.define_module("TOOLS")?;
    tools.define_singleton_method("[]", magnus::function!(get_tool, 1))?;

    let tool = ruby.define_class("Tool", ruby.class_basic_object())?;
    tool.define_method("to_s", magnus::method!(Tool::to_s, 0))?;
    tool.define_method("path", magnus::method!(Tool::path, 0))?;

    Ok(())
}
