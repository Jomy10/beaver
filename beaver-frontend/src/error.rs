use std::any::Any;
use std::io;

use beaver::BeaverError;
use beaver_ruby::BeaverRubyError;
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
}

impl Error {
    pub fn ruby_panic(err: Box<dyn Any>) -> Self {
        Self::RubyThreadPanic(err.downcast_ref::<&str>().map(|s| s.to_string())
            .or_else(|| err.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "".to_string()))
    }
}

pub(crate) type Result<T> = std::result::Result<T, Error>;
