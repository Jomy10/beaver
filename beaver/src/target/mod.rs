use utils::moduse;

moduse!(target);
moduse!(library);
moduse!(executable);
moduse!(dependency);

pub mod params;
pub mod kinds;
pub mod flag_writer;
