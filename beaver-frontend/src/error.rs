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

    #[error("Runtime creation failed: {0}")]
    RuntimeCreationError(io::Error),

    #[error("{0}")]
    NonUTF8Path(BoxIntoUtf8PathError),
}

pub(crate) type Result<T> = std::result::Result<T, Error>;
