use std::cell::UnsafeCell;
use std::mem::MaybeUninit;
use std::ops::Deref;
use std::sync::Arc;

use itertools::Itertools;
use url::Url;

use crate::BeaverError;
use crate::target::Target;
use crate::target::params::{ArtifactType, ExecutableArtifactType};

pub trait ProjectDetail {
    fn parent(&self) -> &crate::project::Project;

    fn get_target_by_id(&self, id: usize) -> crate::Result<Arc<Target>> {
        self.targets()?
            .get(id)
            .ok_or(BeaverError::NoTargetWithId(id, self.parent().name().clone()))
            .cloned()
    }

    fn get_target_by_name(&self, name: &str) -> crate::Result<Arc<Target>> {
        self.targets()?.iter()
            .find(|t| t.name().as_ref() == name)
            .ok_or_else(|| BeaverError::NoTargetNamed { target: name.to_string(), project: self.parent().name().clone() })
            .cloned()
    }

    fn targets<'a>(&'a self) -> crate::Result<Box<dyn Deref<Target = Vec<Arc<Target>>> + 'a>>;

    fn default_executable(&self) -> crate::Result<Option<Arc<Target>>> {
        Ok(self.targets()?.iter()
            .filter(|target| target.detail().is_exe())
            .filter(|target| target.artifacts().contains(&ArtifactType::Executable(ExecutableArtifactType::Executable)))
            .next()
            .cloned())
    }

    fn homepage(&self) -> Option<&Url> {
        None
    }

    fn is_mutable(&self) -> bool {
        self.as_mutable().is_some()
    }
    fn as_mutable(&self) -> Option<Box<&dyn MutableProjectDetail>>;
    fn try_as_mutable(&self) -> crate::Result<Box<&dyn MutableProjectDetail>> {
        self.as_mutable().ok_or_else(|| BeaverError::ProjectNotMutable(self.parent().name().clone()))
    }
}

pub trait MutableProjectDetail {
    fn add_target(&self, target: Target) -> Arc<Target>;

    fn add_cflag(&self, cflag: String);
    fn add_linker_flag(&self, lflag: String);
    fn set_homepage(&self, url: Url) -> crate::Result<()>;
}

#[derive(Debug)]
pub(crate) struct ProjectDetailWrapper(pub(crate) UnsafeCell<MaybeUninit<Box<dyn ProjectDetail + Send + Sync>>>);

// UnsafeCell is only used in initialization of the project to set the parent
// never mutated after that
unsafe impl Send for ProjectDetailWrapper {}
unsafe impl Sync for ProjectDetailWrapper {}
