use std::borrow::Cow;
use std::sync::Arc;
use std::sync::nonpoison::{RwLock, RwLockReadGuard};

use camino::{Utf8Path, Utf8PathBuf};

use crate::BeaverError;
use crate::target::Target;

#[derive(Debug)]
pub struct Project {
    pub(crate) id: usize,
    pub(crate) name: Cow<'static, str>,
    targets: RwLock<Vec<Arc<Target>>>,
    pub(crate) base_dir: Utf8PathBuf,
    pub(crate) build_dir: Utf8PathBuf,
}

impl Project {
    pub(crate) fn new(id: usize, name: Cow<'static, str>, base_dir: Utf8PathBuf, build_dir: Utf8PathBuf) -> Self {
        Self {
            id,
            name,
            targets: RwLock::new(Vec::new()),
            base_dir,
            build_dir
        }
    }

    pub fn id(&self) -> usize {
        self.id
    }

    pub fn name(&self) -> &Cow<'static, str> {
        &self.name
    }

    pub fn base_dir(&self) -> &Utf8Path {
        &self.base_dir
    }

    pub fn build_dir(&self) -> &Utf8Path {
        &self.build_dir
    }

    pub fn get_target(&self, id: usize) -> crate::Result<Arc<Target>> {
        self.targets.read()
            .get(id)
            .ok_or(BeaverError::NoTargetWithId(id, self.name.clone()))
            .cloned()
    }

    pub fn get_target_by_name(&self, name: &str) -> crate::Result<Arc<Target>> {
        self.targets.read()
            .iter().find(|t| t.name.as_ref() == name)
            .ok_or_else(|| BeaverError::NoTargetNamed { target: name.to_string(), project: self.name.clone() })
            .cloned()
    }

    pub fn targets(&self) -> RwLockReadGuard<'_, Vec<Arc<Target>>> {
        self.targets.read()
    }

    pub fn add_target(&self, mut target: Target) {
        let mut guard = self.targets.write();
        let id = guard.len();
        target.id = Some(id);
        assert_eq!(target.projid, self.id);
        // target.projid = self.id.unwrap();
        target.build_dir = self.build_dir.join(target.name.as_ref());
        guard.push(Arc::new(target));
    }
}
