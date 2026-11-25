use std::borrow::Cow;
use std::cell::UnsafeCell;
use std::mem::MaybeUninit;
use std::ops::Deref;
use std::sync::Arc;

use camino::{Utf8Path, Utf8PathBuf};

use crate::project::BeaverProject;
use crate::project::traits::ProjectDetail;

#[derive(Debug)]
pub struct Project {
    pub(crate) id: usize,
    pub(crate) name: Cow<'static, str>,
    pub(crate) base_dir: Utf8PathBuf,
    pub(crate) build_dir: Utf8PathBuf,
    detail: ProjectDetailWrapper,
}

#[derive(Debug)]
struct ProjectDetailWrapper(pub(crate) UnsafeCell<MaybeUninit<Box<dyn ProjectDetail + Send + Sync>>>);

// UnsafeCell is only used in initialization of the project to set the parent
// never mutated after that
unsafe impl Send for ProjectDetailWrapper {}
unsafe impl Sync for ProjectDetailWrapper {}

impl Project {
    pub(crate) fn new_beaver(id: usize, name: Cow<'static, str>, base_dir: Utf8PathBuf, build_dir: Utf8PathBuf) -> Arc<Self> {
        let proj = Arc::new(Self {
            id,
            name,
            base_dir,
            build_dir,
            detail: ProjectDetailWrapper(UnsafeCell::new(MaybeUninit::uninit()))
        });

        let weak = Arc::downgrade(&proj);
        unsafe { proj.detail.0.get().write(MaybeUninit::new(Box::new(BeaverProject::new(weak)))) };

        return proj;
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

    fn detail(&self) -> &Box<dyn ProjectDetail + Send + Sync> {
        unsafe { self.detail.0.as_ref_unchecked().assume_init_ref() }
    }
}

impl Deref for Project {
    type Target = Box<dyn ProjectDetail + Send + Sync>;

    fn deref(&self) -> &Self::Target {
        self.detail()
    }
}

// impl ProjectDetail for Project {
//     fn parent(&self) -> &crate::project::Project {
//         &self
//     }
//
//     fn targets<'a>(&'a self) -> Box<dyn std::ops::Deref<Target = Vec<Arc<Target>>> + 'a> {
//         self.detail().targets()
//     }
//
//     fn as_mutable(&self) -> Option<Box<&dyn super::traits::MutableProjectDetail>> {
//         self.detail().as_mutable()
//     }
//
//     fn get_target_by_id(&self, id: usize) -> crate::Result<Arc<Target>> {
//         self.detail().get_target_by_id(id)
//     }
//
//     fn get_target_by_name(&self, name: &str) -> crate::Result<Arc<Target>> {
//         self.detail().get_target_by_name(name)
//     }
//
//     fn default_executable(&self) -> Option<Arc<Target>> {
//         self.detail().default_executable()
//     }
//
//     fn try_as_mutable(&self) -> crate::Result<Box<&dyn super::traits::MutableProjectDetail>> {
//         self.detail().try_as_mutable()
//     }
// }
