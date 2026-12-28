// Modularized facade: implementation lives in the sibling `mod` files below.
mod ai_drawer;
mod analytics_drawer;
mod appearance_pickers;
mod card;
mod developer_drawer;
mod drawer;
mod email;
mod git_status;
mod github_activity;
mod helpers;
mod insights;
mod media_style_picker;
mod net_speed;
mod opencode_drawer;
pub(crate) mod personalize;
mod preview;
mod resource_pickers;
mod screen_time;
mod stock_market;
mod weather_appearance;

pub(crate) use self::appearance_pickers::*;
pub(crate) use self::card::*;
pub use self::developer_drawer::*;
pub use self::helpers::*;
pub use self::preview::*;
