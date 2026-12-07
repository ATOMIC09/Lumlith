//! The CPU reference tracer: a camera, a walk through the scene's bricks and the colour of what a
//! ray meets first.
//!
//! The tracer knows no edition. It reads a [`scene::Scene`], the models of a [`blocks::Registry`]
//! and a [`blocks::atlas::Atlas`].

mod camera;
mod compiled;
mod render;
mod walk;

pub use camera::Camera;
pub use render::{Image, Render, RenderStats, SKY, Settings, render, write_png};
pub use walk::{Hit, Tracer};
