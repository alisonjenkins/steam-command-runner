pub mod game_type;
pub mod gamescope;
pub mod launch;
pub mod launch_entry;
pub mod resolution;
pub mod stream_target;

pub use gamescope::{handle_gamescope_shim, is_invoked_as_gamescope};
