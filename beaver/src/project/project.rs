use std::borrow::Cow;
use std::cell::UnsafeCell;
use std::mem::MaybeUninit;
use std::ops::Deref;
use std::sync::{Arc, Weak};

use camino::{Utf8Path, Utf8PathBuf};

use crate::project::traits::{ProjectDetail, ProjectDetailWrapper};

#[derive(Debug)]
pub struct Project {
    pub(crate) id: usize,
    pub(crate) name: Cow<'static, str>,
    pub(crate) base_dir: Utf8PathBuf,
    pub(crate) build_dir: Utf8PathBuf,
    detail: ProjectDetailWrapper,
}

impl Project {
    pub(crate) fn new(
        id: usize, name: Cow<'static, str>,
        base_dir: Utf8PathBuf, build_dir: Utf8PathBuf,
        init_detail: impl FnOnce(Weak<Project>) -> Box<dyn ProjectDetail + Send + Sync>
    ) -> Arc<Self> {
        let proj = Arc::new(Self {
            id,
            name,
            base_dir,
            build_dir,
            detail: ProjectDetailWrapper(UnsafeCell::new(MaybeUninit::uninit())),
        });

        let weak = Arc::downgrade(&proj);
        unsafe { proj.detail.0.get().write(MaybeUninit::new(init_detail(weak))); };

        return proj;
    }

    pub(crate) fn try_new(
        id: usize, name: Cow<'static, str>,
        base_dir: Utf8PathBuf, build_dir: Utf8PathBuf,
        init_detail: impl FnOnce(Weak<Project>) -> crate::Result<Box<dyn ProjectDetail + Send + Sync>>
    ) -> crate::Result<Arc<Self>> {
        let proj = Arc::new(Self {
            id,
            name,
            base_dir,
            build_dir,
            detail: ProjectDetailWrapper(UnsafeCell::new(MaybeUninit::uninit())),
        });

        let weak = Arc::downgrade(&proj);
        unsafe { proj.detail.0.get().write(MaybeUninit::new(init_detail(weak)?)); };

        return Ok(proj);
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
