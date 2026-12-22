//! The CPU reference tracer: a camera, a walk through the scene's bricks and the colour of what a
//! ray meets first.
//!
//! The tracer knows no edition. It reads a [`scene::Scene`], the models of a [`blocks::Registry`]
//! and a [`blocks::atlas::Atlas`].

mod aim;
mod camera;
mod colour;
mod compiled;
mod emitter;
mod icon;
mod pack;
mod path;
mod render;
mod sky;
mod walk;
mod watch;

pub use camera::Camera;
pub use colour::{SHOULDER_START, Tone, shoulder};
pub use emitter::{EMITTER_C, day_factor};
pub use icon::{Icon, IconLevel, IconTerm, SplitIcon, Vary, make_icon, make_split_icons};
pub use pack::{
    BRICKS_PER_PAGE, MAX_BUFFER_BYTES, MAX_PAGES, Packed, Unpacked, page_count, unpack,
};
pub use path::{
    PathOutput, PathSettings, byte_steps, finish_path, render_path, render_path_watched,
    sample_scale,
};
pub use render::{
    Image, Render, RenderStats, SKY, Settings, render, render_watched, write_exr, write_png,
    write_png16,
};
pub use sky::{
    SKY_IRRADIANCE, SUN_IRRADIANCE, SUN_RADIUS_DEGREES, sky_k, sky_luminance, sky_radiance,
    sun_at_angles, sun_at_time,
};
pub use walk::{Hit, Spot, Tracer};
pub use watch::{Unwatched, Watch};
