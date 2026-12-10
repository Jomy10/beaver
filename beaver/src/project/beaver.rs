use std::borrow::Cow;
use std::ops::Deref;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock, Weak};
use std::sync::nonpoison::{Mutex, RwLock};

use camino::Utf8PathBuf;
use log::warn;
use url::Url;

use crate::BeaverError;
use crate::project::traits::{MutableProjectDetail, ProjectDetail};
use crate::target::Target;

pub struct BeaverProject {
    parent: Weak<crate::project::Project>,
    targets: RwLock<Vec<Arc<Target>>>,

    // Added to each target
    targets_added: AtomicBool,
    add_flag_logged: AtomicBool,
    flags: Mutex<(Vec<String>, Vec<String>)>,

    homepage: OnceLock<Url>,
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
            targets_added: false.into(),
            add_flag_logged: false.into(),
            flags: Mutex::new((Vec::new(), Vec::new())),
            homepage: OnceLock::new()
        })
    }

    fn log_flag_if_targets_added(&self) {
        if self.targets_added.load(Ordering::Relaxed) && !self.add_flag_logged.swap(true, Ordering::Relaxed) {
            warn!("Adding flags to project {} while there are already targets defined in the project. Existing targets will not received the flag", self.parent().name)
        }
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

    fn homepage(&self) -> Option<&Url> {
        self.homepage.get()
    }
}

impl MutableProjectDetail for BeaverProject {
    fn add_target(&self, mut target: Target) -> Arc<Target> {
        self.targets_added.store(true, Ordering::Relaxed);
        let mut guard = self.targets.write();
        let id = guard.len();
        target.id = Some(id);
        assert_eq!(target.projid, self.parent().id());
        if let Some(url) = self.homepage.get() && target.homepage.is_none() {
            target.homepage = Some(url.clone());
        }
        let target = Arc::new(target);
        guard.push(target.clone());
        return target;
    }

    fn add_cflag(&self, cflag: String) {
        self.log_flag_if_targets_added();
        self.flags.lock().0.push(cflag);
    }

    fn add_linker_flag(&self, lflag: String) {
        self.log_flag_if_targets_added();
        self.flags.lock().1.push(lflag);
    }

    fn set_homepage(&self, url: Url) -> crate::Result<()> {
        if self.homepage.try_insert(url).is_err() {
            Err(BeaverError::HomepageAlreadySet(self.parent().name.clone()))
        } else {
            Ok(())
        }
    }
}
