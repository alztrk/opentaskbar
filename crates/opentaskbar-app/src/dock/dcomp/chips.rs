use crate::dock::dcomp::*;

mod geometry;
mod ghost;
mod helpers;
mod net_speed;
mod opencode;
mod paint;
mod productivity;
mod screen_time;
mod text;

pub use self::geometry::*;
pub use self::ghost::*;
pub use self::helpers::*;
pub use self::paint::*;
pub(crate) use self::productivity::flip_clock_anim_active;
pub use self::text::*;
