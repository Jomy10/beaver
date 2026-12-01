#![feature(oneshot_channel, sync_nonpoison, nonpoison_mutex, nonpoison_rwlock, once_lock_new_init)]

use utils::moduse;

moduse!(error);
moduse!(context);

pub(crate) mod ruby_lib;
pub(crate) mod ext;
pub(crate) mod args;
pub(crate) mod safe_access;
