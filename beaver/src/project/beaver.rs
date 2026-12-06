use std::borrow::Cow;
use std::ops::Deref;
use std::sync::{Arc, Weak};
use std::sync::nonpoison::RwLock;

use camino::Utf8PathBuf;

use crate::project::traits::{MutableProjectDetail, ProjectDetail};
use crate::target::Target;

pub struct BeaverProject {
    parent: Weak<crate::project::Project>,
    targets: RwLock<Vec<Arc<Target>>>,
}

impl crate::project::Project {
    pub(crate) fn new_beaver(id: usize, name: Cow<'static, str>, base_dir: Utf8PathBuf, build_dir: Utf8PathBuf) -> Arc<Self> {
        Self::new(id, name, base_dir, build_dir, BeaverProject::new)
    }
}

impl BeaverProject {
    pub fn new(parent: Weak<crate::project::Project>) -> Box<dyn ProjectDetail + Send + Sync> {
        Box::new(Self {
            parent,
            targets: RwLock::new(Vec::new()),
        })
    }
}

impl ProjectDetail for BeaverProject {
    fn parent(&self) -> &crate::project::Project {
        unsafe { &*self.parent.as_ptr() }
    }

    fn targets<'a>(&'a self) -> crate::Result<Box<dyn Deref<Target = Vec<Arc<Target>>> + 'a>> {
        Ok(Box::new(self.targets.read()))
    }

    fn as_mutable(&self) -> Option<Box<&dyn super::traits::MutableProjectDetail>> {
        Some(Box::new(self))
    }

    fn is_mutable(&self) -> bool { true }
}

impl MutableProjectDetail for BeaverProject {
    fn add_target(&self, mut target: Target) -> Arc<Target> {
        let mut guard = self.targets.write();
        let id = guard.len();
        target.id = Some(id);
        assert_eq!(target.projid, self.parent().id());
        // target.projid = self.id.unwrap();
        // target.build_dir = self.parent().build_dir.join(target.name.as_ref());
        let target = Arc::new(target);
        guard.push(target.clone());
        return target;
    }
}
