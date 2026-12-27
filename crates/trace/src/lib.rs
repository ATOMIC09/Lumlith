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
mod fancy;
mod icon;
mod levels;
mod pack;
mod panorama;
mod path;
mod place;
mod reach;
mod render;
mod sky;
mod vibrant;
mod walk;
mod water;

pub use camera::Camera;
pub use colour::{SHOULDER_START, Tone, shoulder, to_linear, to_srgb};
pub use emitter::{EMITTER_C, day_factor};
pub use fancy::{
    fancy_curve, fancy_even_ambient, fancy_even_sides, fancy_lamps, fancy_shown, fancy_sky_colour,
};
pub use icon::{Icon, IconLevel, IconTerm, SplitIcon, Vary, make_icon, make_split_icons};
pub use levels::{DARK_CELL, Levels, SOLID_CELL};
pub use pack::{
    FACE_WORDS, MAX_BUFFER_BYTES, MAX_PAGE_BYTES, MAX_PAGE_SHIFT, MAX_PAGES, MIN_PAGE_SHIFT,
    ModelWords, NO_TEXTURE, PART_WORDS, Packed, Unpacked, column_words, model_words, page_shift,
    too_large, unpack,
};
pub use panorama::mark_panorama;
pub use path::{
    PathOutput, PathSettings, byte_steps, finish_path, render_path, render_path_watched,
    sample_scale,
};
pub use place::{END_LIGHT, NETHER_LIGHT, Place};
pub use reach::ReachStats;
pub use render::{
    Image, Render, RenderStats, SKY, Settings, render, render_watched, write_exr, write_png,
    write_png_rows, write_png_watched, write_png16,
};
pub use scene::{Unwatched, Watch};
pub use sky::{
    CLOUD_BASE, Lamp, MOONLIGHT, SKY_IRRADIANCE, SUN_IRRADIANCE, SUN_RADIUS_DEGREES, SeenSky,
    SkyLight, sky_k, sky_light, sky_luminance, sky_pictures, sky_radiance, sun_at_angles,
    sun_at_time, sun_light,
};
pub use vibrant::{VIBRANT_CONTRAST, VIBRANT_SATURATION, vibrant_bytes};
pub use walk::{Hit, Spot, Tracer};
pub use water::{WATER_DEEP, WATER_LOSS, water_level};
