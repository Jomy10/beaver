use std::any::Any;
use std::borrow::Cow;
use std::io;
use std::process::ExitStatus;

use beaver::BeaverError;
use beaver::target::params::Language;
use camino::Utf8PathBuf;
use magnus::value::ReprValue;

use crate::safe_access::SafeAccessRubyValue;
use crate::{get_ctx_arc};

#[derive(Debug, thiserror::Error)]
pub enum BeaverRubyError {
    #[error(transparent)]
    BeaverError(#[from] BeaverError),

    #[error("IO Error{}: {}", .1.as_ref().map(|msg| format!(" {msg}")).unwrap_or("".to_string()), .0)]
    Io(io::Error, Option<Cow<'static, str>>),

    // Ruby
    #[error("Ruby is already initialized")]
    AlreadyInitialized,
    #[error(transparent)]
    RubyUnavailable(#[from] magnus::error::RubyUnavailableError),
    #[error("{0}")]
    MagnusError(SafeAccessRubyError),

    // Function args
    #[error("Unknown argument {arg_name} for {function_name}")]
    UnknownArg {
        arg_name: String,
        function_name: String,
        // TODO
        // valid: Option<Vec<String>>
    },
    #[error("Duplicate argument {0}")]
    DuplicateArg(String),
    #[error("Argument {arg_name} is not present for {function_name}")]
    RequiredArgNotPresent {
        arg_name: String,
        function_name: String
    },
    #[error("Too many arguments passed to {function_name}, expected {expected}")]
    TooManyArguments {
        function_name: String,
        expected: String
    },

    #[error("Custom target {0} is missing the build function")]
    CustomTargetMissingBuild(String),

    #[error("Invalid language {0:?} for {1} target")]
    InvalidLanguage(Language, &'static str),
    #[error("{0} is not a dependency")]
    NotADependency(String),
    #[error("Invalid key '{0}', expected 'public' and/or 'private'")]
    InvalidKeyForFlags(String),

    // Pkg-config
    #[error("Pkg-config file {0} is invalid. Could not parse flags '{1}'")]
    PkgConfigFileInvalid(Utf8PathBuf, String),
    #[error("Couldn't parse pkg-config file {0}: {1}")]
    PkgConfigParseFailed(Utf8PathBuf, pkgconfig_parser::Error),

    // Paths
    #[error("Couldn't convert path to utf8: {0}")]
    NonUtf8Path(#[from] camino::FromPathBufError),

    // Parsing
    #[error("Couldn't convert {0} to {1}")]
    TryFromError(String, Cow<'static, str>),
    #[error("Failed to parse {1} from {0}")]
    ParseError(String, Cow<'static, str>),
    #[error("Failed to parse URL from {0}: {1}")]
    UrlParseError(String, url::ParseError),

    // Arguments
    #[error("Argument {0} was passed as an option")]
    ArgPassedAsOption(String),
    #[error("Argument {0} value was consumed")]
    ConsumedArgumentValue(String),
    #[error("Cannot use {0} as a short name for `arg`. Short names should be a single character.")]
    InvalidShortName(String),
    #[error("Couldn't convert argument value {value} of argument {arg} to {expected_type}: {error}")]
    ArgParseError {
        arg: String,
        value: String,
        expected_type: &'static str,
        error: Box<dyn std::error::Error + Send + Sync>
    },

    // SplitArgs
    #[error("'{0}' are not valid shell arguments")]
    ErroneousSplitArgsInput(String),

    // Sh
    #[error("Could not find {0} in PATH")]
    NotACommand(String),

    #[error("`sh` exited with non-zero exit code ({0})")]
    ShExitFailure(ExitStatus),

    #[error("Ruby thread panicked: {0}")]
    Panic(String),
}

impl BeaverRubyError {
    pub fn io(err: io::Error, ctx: impl Into<Cow<'static, str>>) -> Self {
        BeaverRubyError::Io(err, Some(ctx.into()))
    }

    pub fn panic(err: Box<dyn Any>) -> Self {
        Self::Panic(err.downcast_ref::<&str>().map(|s| s.to_string())
            .or_else(|| err.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "".to_string()))
    }
}

impl From<magnus::Error> for BeaverRubyError {
    fn from(err: magnus::Error) -> Self {
        let val = err.value().expect("found jump as magnus::Error");
        BeaverRubyError::MagnusError(SafeAccessRubyError(SafeAccessRubyValue(magnus::value::Opaque::from(val), get_ctx_arc())))
    }
}

pub struct SafeAccessRubyError(SafeAccessRubyValue);

impl std::fmt::Display for SafeAccessRubyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let opaque = self.0.0;
        let s: String = self.0.1.block_on(move || {
            let ruby = magnus::Ruby::get().unwrap();
            let obj = ruby.get_inner(opaque);
            format!("{}{}", obj.to_string(), magnus_err_backtrace(&obj))
        });
        f.write_str(&s)
    }
}

impl std::fmt::Debug for SafeAccessRubyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let opaque = self.0.0;
        let s: String = self.0.1.block_on(move || {
            let ruby = magnus::Ruby::get().unwrap();
            let obj = ruby.get_inner(opaque);
            format!("{obj:?}")
        });
        f.write_str(&s)
    }
}

fn magnus_err_backtrace(err: &magnus::Value) -> String {
    err.funcall("backtrace", ())
        .map_or(String::new(), |value: magnus::Value|
            value.funcall("join", ("\n",))
                .map_or(String::new(), |value: magnus::RString| {
                    match unsafe { value.as_str() } {
                        Ok(val) => "\n".to_string() + val,
                        Err(_) => "".to_string()
                    }
                })
        )
}

impl From<BeaverRubyError> for magnus::Error {
    fn from(value: BeaverRubyError) -> magnus::Error {
        let ruby = magnus::Ruby::get().unwrap();
        match value {
            BeaverRubyError::MagnusError(error) => magnus::Error::from(magnus::Exception::from_value(error.0.into_value()).unwrap()),
            BeaverRubyError::UnknownArg{ arg_name:_, function_name:_ }
                | BeaverRubyError::RequiredArgNotPresent{ arg_name:_, function_name:_ }
                | BeaverRubyError::DuplicateArg(_) =>
            {
                let exc_class = ruby.exception_arg_error();
                magnus::Error::new(exc_class, value.to_string())
            },
            _ => {
                let exc_class = ruby.exception_runtime_error();
                magnus::Error::new(exc_class, value.to_string())
            }
        }
    }
}

impl From<std::convert::Infallible> for BeaverRubyError {
    fn from(e: std::convert::Infallible) -> Self {
        match e {}
    }
}
