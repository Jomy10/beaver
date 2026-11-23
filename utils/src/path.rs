use std::error::Error;
use std::path::{Path, PathBuf};

use camino::{Utf8Path, Utf8PathBuf};

pub trait IntoUtf8PathError: Error + Send + Sync + 'static + std::fmt::Display + std::fmt::Debug {}

impl IntoUtf8PathError for camino::FromPathError {}
impl IntoUtf8PathError for camino::FromPathBufError {}

pub type BoxIntoUtf8PathError = Box<dyn IntoUtf8PathError>;

pub trait IntoUtf8PathBuf {
    fn into_utf8_path_buf(self) -> Result<Utf8PathBuf, BoxIntoUtf8PathError>;
}

impl IntoUtf8PathBuf for PathBuf {
    fn into_utf8_path_buf(self) -> Result<Utf8PathBuf, BoxIntoUtf8PathError> {
        Utf8PathBuf::try_from(self).map_err(|err| Box::new(err) as _)
    }
}

impl IntoUtf8PathBuf for &Path {
    fn into_utf8_path_buf(self) -> Result<Utf8PathBuf, BoxIntoUtf8PathError> {
        Utf8PathBuf::try_from(self.to_path_buf()).map_err(|err| Box::new(err) as _)
    }
}

impl IntoUtf8PathBuf for &Utf8Path {
    fn into_utf8_path_buf(self) -> Result<Utf8PathBuf, BoxIntoUtf8PathError> {
        Ok(Utf8PathBuf::from(self))
    }
}

impl IntoUtf8PathBuf for Utf8PathBuf {
    fn into_utf8_path_buf(self) -> Result<Utf8PathBuf, BoxIntoUtf8PathError> {
        Ok(self)
    }
}

impl IntoUtf8PathBuf for String {
    fn into_utf8_path_buf(self) -> Result<Utf8PathBuf, BoxIntoUtf8PathError> {
        Ok(Utf8PathBuf::from(self))
    }
}

impl<'a> IntoUtf8PathBuf for &'a str {
    fn into_utf8_path_buf(self) -> Result<Utf8PathBuf, BoxIntoUtf8PathError> {
        Ok(Utf8PathBuf::from(self))
    }
}
