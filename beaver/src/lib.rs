#![feature(iter_intersperse, once_cell_try, error_generic_member_access, env_split_paths_ref, hasher_prefixfree_extras, once_lock_new_init, sync_nonpoison, nonpoison_mutex, nonpoison_rwlock)]
#![cfg_attr(target_os = "wasi", feature(wasi_ext))]

use utils::moduse;

pub(crate) mod backend;
pub(crate) mod platform;
pub(crate) mod cache;
pub(crate) mod triple;
pub(crate) mod path;
// pub(crate) mod _clean_list;
pub(crate) mod sync;
pub(crate) mod lazy;
pub mod phase_hook;
pub mod command;
pub mod project;
pub mod target;
pub mod tools;
moduse!(beaver);
moduse!(beaver_ninja);
moduse!(error);
moduse!(optimization_mode);
// moduse!(_print);

// pub mod traits {
//     pub use crate::project::traits::*;
//     pub use crate::target::traits::*;
// }
