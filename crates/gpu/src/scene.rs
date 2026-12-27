//! What a scene must give the pipelines to be drawn: one box ([`crate::GpuScene`]) or many regions
//! ([`crate::RegionScene`]).

/// The source of one shader: the walk, the questions of one kind of scene and the shader's own
/// parts.
macro_rules! shader_source {
    ($scene:literal, $($part:literal),+) => {
        concat!(
            include_str!("shaders/walk.wgsl"),
            "\n",
            include_str!(concat!("shaders/", $scene))
            $(, "\n", include_str!(concat!("shaders/", $part)))+
        )
    };
}
pub(crate) use shader_source;

/// A scene on the GPU that albedo and path renders can draw; only the scenes of this crate.
pub trait Traceable: private::Sealed {}

impl<T: private::Sealed> Traceable for T {}

pub(crate) mod private {
    /// The things of a scene that the pipelines bind, as they are now.
    pub struct Bound<'a> {
        pub device: &'a wgpu::Device,
        pub queue: &'a wgpu::Queue,
        pub albedo: &'a wgpu::ComputePipeline,
        pub words: &'a wgpu::Buffer,
        pub pages: &'a [wgpu::Buffer; 4],
        pub atlas: &'a wgpu::TextureView,
        /// Aimed emitter rays are on and the scene has emitters.
        pub aims: bool,
        /// The word of `words` where the sky's pictures begin; 0 without them.
        pub sky_at: crate::path::SkyAt,
        /// Where the noise filter's pipelines are kept once built, the source of the guides
        /// shader of this scene, and the page size it is built for.
        pub clean: &'a std::sync::OnceLock<crate::clean::CleanPipelines>,
        pub guides: &'static str,
        pub page_shift: u32,
        /// Where the pipelines of [`crate::ViewImage`] are kept once built.
        pub view: &'a std::sync::OnceLock<crate::view_image::ViewPipelines>,
    }

    /// The part of [`super::Traceable`] that other crates cannot write.
    pub trait Sealed {
        fn bound(&self) -> Bound<'_>;
        /// The path pipeline for renders with or without sunbeams and the look Vibrant, built on
        /// first use.
        fn path_pipeline(
            &self,
            beams: bool,
            vibrant: bool,
        ) -> Result<&wgpu::ComputePipeline, String>;
        /// The quick light pipeline, built on first use.
        fn quick_pipeline(&self) -> Result<&wgpu::ComputePipeline, String>;
    }
}
