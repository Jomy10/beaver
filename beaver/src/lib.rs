#![feature(once_cell_try, once_cell_try_insert, sync_nonpoison, nonpoison_mutex, nonpoison_rwlock, mapped_lock_guards, iter_collect_into)]
#![cfg_attr(target_os = "wasi", feature(wasi_ext))]

use utils::moduse;

pub(crate) mod backend;
pub(crate) mod platform;
pub mod cache;
pub(crate) mod triple;
// pub(crate) mod _clean_list;
pub(crate) mod lazy;
pub mod phase_hook;
pub mod command;
pub mod project;
pub mod target;
pub mod tools;
moduse!(beaver);
moduse!(beaver_ninja);
moduse!(beaver_print);
moduse!(error);
moduse!(optimization_mode);
// moduse!(_print);

// pub mod traits {
//     pub use crate::project::traits::*;
//     pub use crate::target::traits::*;
// }
