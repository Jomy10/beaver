use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::marker::PhantomData;

use camino::{Utf8Path, Utf8PathBuf};
use log::*;
use sha2::Digest;
use url::Url;
use utils::path::IntoUtf8PathBuf;

use crate::BeaverError;

fn download_file(url: &Url, dest: &mut File) -> crate::Result<()> {
    info!("Downloading {url}");

    let resp = ureq::get(url.as_str())
        .call()
        .map_err(|err| BeaverError::RemoteFileRequestFailed(url.clone(), err))?;

    let status = resp.status();
    if status.is_client_error() || status.is_server_error() {
        let body = resp.into_body()
            .with_config()
            .limit(64 * 1024)
            .read_to_string()
            .unwrap_or_default();
        return Err(BeaverError::RemoteFileFailedStatus(url.clone(), status, body))
    }

    let mut reader = resp.into_body().into_reader();
    io::copy(&mut reader, dest).map_err(|err| BeaverError::io(err, format!("while writing request from {} to file", url)))?;
    dest.flush().map_err(|err| BeaverError::io(err, format!("while flushing file")))?;

    Ok(())
}

pub(crate) struct Signature<'a, D: Digest> {
    signature: &'a str,
    _algo: PhantomData<D>,
}

impl<'a, D: Digest> Signature<'a, D> {
    pub fn verify(&self, file: &mut File) -> crate::Result<bool> {
        let expected_hash = hex::decode(self.signature)?;

        let mut hasher = D::new();
        let mut buffer = [0_u8; 1024];
        loop {
            let count = file.read(&mut buffer)
                .map_err(|err| BeaverError::io(err, "while hashing file for comparing sha256 hash"))?;
            if count == 0 { break; }
            hasher.update(&buffer[..count]);
        }
        let file_hash = hasher.finalize();

        Ok(file_hash.as_ref() == expected_hash)
    }
}

pub(crate) fn unzip_url<'a, D: Digest>(
    archive_url: &Url,
    signature: Option<Signature<'a, D>>,
    tmp_dir: &Utf8Path,
    dest: &Utf8Path
) -> crate::Result<Utf8PathBuf> {
    let archive_path = tmp_dir.join(format!("{}.tmp", uuid::Uuid::new_v4()));
    let mut archive_file = fs::File::create(archive_path)
        .map_err(|err| BeaverError::io(err, "while creating temp file for request"))?;
    download_file(archive_url, &mut archive_file)?;

    if let Some(signature) = signature {
        if !signature.verify(&mut archive_file)? {
            return Err(BeaverError::ChecksumFailed(archive_url.to_string()));
        }
    }

    compress_tools::uncompress_archive(&mut archive_file, dest.as_std_path(), compress_tools::Ownership::Preserve)?;

    let meta = dest.metadata().map_err(|err| BeaverError::io(err, "while checking extracted file"))?;
    if meta.is_file() {
        Ok(dest.to_path_buf())
    } else {
        let mut files = std::fs::read_dir(dest)
            .map_err(|err| BeaverError::io(err, "while checking extracted directory"))?;

        let Some(dir) = files.next() else {
            warn!("Extracted directory of {} is empty", archive_url);
            return Ok(dest.to_path_buf());
        };

        if files.next().is_some() {
            return Ok(dest.to_path_buf());
        }

        Ok(dir.map_err(|err| BeaverError::io(err, format!("while reading contents of extracted directory at {}", archive_url)))?
            .path()
            .into_utf8_path_buf()?)
    }
}
