use std::path::PathBuf;
use std::sync::OnceLock;

use globtree::{GlobTree, WalkSettings};

use crate::BeaverError;

pub struct Files {
    patterns: Vec<String>,
    base_dir: PathBuf,
    files_storage: OnceLock<Vec<PathBuf>>,
}

impl Files {
    pub fn from_pat(pat: String, base_dir: PathBuf) -> Files {
        Self::from_pats(vec![pat], base_dir)
    }

    pub fn from_pats(pats: Vec<String>, base_dir: PathBuf) -> Files {
        Files { patterns: pats, base_dir, files_storage: OnceLock::new() }
    }

    pub(crate) fn resolve(&self) -> crate::Result<&Vec<PathBuf>> {
        self.files_storage.get_or_try_init(|| {
            let tree = GlobTree::new(self.patterns.iter().map(|s| s.as_str()))?;
            tree.collect_matches(&self.base_dir, WalkSettings::default())
                .map_err(|err| BeaverError::GlobTreeError(err))
        })
    }
}

impl std::fmt::Debug for Files {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Files { ... }")
    }
}
