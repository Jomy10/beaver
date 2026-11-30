use std::any::Any;
use std::borrow::Cow;
use std::io;

use beaver::BeaverError;
use beaver_ruby::BeaverRubyError;
use socket_listener::SendError;
use utils::path::BoxIntoUtf8PathError;

#[derive(thiserror::Error, Debug)]
pub enum Error {
    #[error(transparent)]
    Beaver(#[from] BeaverError),

    #[error(transparent)]
    BeaverRuby(#[from] BeaverRubyError),
    #[error("Ruby thread panicked: {0}")]
    RubyThreadPanic(String),

    #[error("Runtime creation failed: {0}")]
    RuntimeCreationError(io::Error),

    #[error("{0}")]
    NonUTF8Path(BoxIntoUtf8PathError),

    #[error("No default executable in project {0}")]
    NoDefaultExecutable(Cow<'static, str>),
    #[error("No artifact {0} in target {1}")]
    NoArtifact(String, String),

    #[error("Could not send message to socket: {0}")]
    SocketError(SendError),

    #[error("Failed to change directory before executing script: {0}")]
    ChdirFailed(io::Error),
}

impl Error {
    pub fn ruby_panic(err: Box<dyn Any>) -> Self {
        Self::RubyThreadPanic(err.downcast_ref::<&str>().map(|s| s.to_string())
            .or_else(|| err.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "".to_string()))
    }
}

impl From<BoxIntoUtf8PathError> for Error {
    fn from(value: BoxIntoUtf8PathError) -> Self {
        Error::NonUTF8Path(value)
    }
}

pub(crate) type Result<T> = std::result::Result<T, Error>;
