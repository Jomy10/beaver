use std::ops::Deref;
use std::sync::{Arc, Weak};
use std::sync::nonpoison::RwLock;

use crate::project::traits::{MutableProjectDetail, ProjectDetail};
use crate::target::Target;

pub struct BeaverProject {
    parent: Weak<crate::project::Project>,
    targets: RwLock<Vec<Arc<Target>>>,
}

impl BeaverProject {
    pub fn new(parent: Weak<crate::project::Project>) -> Self {
        Self {
            parent,
            targets: RwLock::new(Vec::new()),
        }
    }
}

impl ProjectDetail for BeaverProject {
    fn parent(&self) -> &crate::project::Project {
        unsafe { &*self.parent.as_ptr() }
    }

    fn targets<'a>(&'a self) -> Box<dyn Deref<Target = Vec<Arc<Target>>> + 'a> {
        Box::new(self.targets.read())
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
