//! The camera as the shaders take it.

/// What the shader needs for the camera ray of each pixel centre; matches `CameraU` in
/// `albedo.wgsl`. All positions are relative to the scene box minimum.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct CameraParams {
    /// The eye (perspective) or the centre of the image plane (orthographic); the last is unused.
    pub eye: [f32; 4],
    /// The unit vector the camera looks along.
    pub forward: [f32; 4],
    /// The unit vector to the right of the image.
    pub right: [f32; 4],
    /// The unit vector to the top of the image.
    pub up: [f32; 4],
    /// The step of the image plane per pixel: twice the half size (tan of the half field of view
    /// per axis, or blocks when orthographic) over the image size.
    pub step: [f32; 2],
    /// Image width and height in pixels.
    pub size: [u32; 2],
    /// 1 for parallel rays, else 0.
    pub ortho: u32,
    /// The place of the image's first pixel in a larger picture, see [`CameraParams::placed_at`].
    pub place: [i32; 2],
    /// 1 when the noise of a pixel follows its place in that picture, else 0.
    pub placed: u32,
}

impl CameraParams {
    /// The parameters of `camera` for a scene whose box starts at `box_min` (block coordinates).
    /// The subtraction is done in f64, then the numbers are cast to f32.
    pub fn new(camera: &trace::Camera, box_min: [i32; 3]) -> CameraParams {
        let v4 = |v: [f64; 3]| [v[0] as f32, v[1] as f32, v[2] as f32, 0.0];
        let eye = std::array::from_fn(|k| camera.eye[k] - f64::from(box_min[k]));
        let (w, h) = (f64::from(camera.width), f64::from(camera.height));
        let (extent, ortho) = match camera.ortho {
            Some(blocks) => {
                let half_h = blocks / 2.0;
                ([half_h * w / h, half_h], 1)
            }
            None => {
                let half = (camera.fov.to_radians() / 2.0).tan();
                let e = if camera.horizontal_fov {
                    [half, half * h / w]
                } else {
                    [half * w / h, half]
                };
                (e, 0)
            }
        };
        CameraParams {
            eye: v4(eye),
            forward: v4(camera.forward()),
            right: v4(camera.right()),
            up: v4(camera.up()),
            step: [(2.0 * extent[0] / w) as f32, (2.0 * extent[1] / h) as f32],
            size: [camera.width, camera.height],
            ortho,
            place: [0; 2],
            placed: 0,
        }
    }

    /// The camera of a part of a larger picture whose first pixel lies at `place` there: the noise
    /// of a pixel then follows its place in that picture, so that parts that overlap, drawn with
    /// one seed, have the same noise there.
    pub fn placed_at(self, place: [i32; 2]) -> CameraParams {
        CameraParams {
            place,
            placed: 1,
            ..self
        }
    }
}

impl CameraParams {
    /// Like [`CameraParams::new`] for parallel rays, with the rays starting on the horizontal plane
    /// at block height `plane_y` instead of on the camera's image plane, which keeps them near the
    /// blocks: a ray that starts far off can slip through an edge in `f32`. The pixels keep their
    /// rays. The camera must look down.
    pub fn on_plane(
        camera: &trace::Camera,
        box_min: [i32; 3],
        plane_y: i32,
    ) -> Result<CameraParams, String> {
        let forward = camera.forward();
        if camera.ortho.is_none() || forward[1] >= 0.0 {
            return Err("only parallel rays that look down start on a plane".to_string());
        }
        // The centre moves along the view direction, and `up` is slanted along it until it lies in
        // the plane: `eye + right * x + up * y` then stays on the plane.
        let along = (f64::from(plane_y) - camera.eye[1]) / forward[1];
        let mut moved = *camera;
        moved.eye = std::array::from_fn(|k| camera.eye[k] + forward[k] * along);
        let mut params = CameraParams::new(&moved, box_min);
        let up = camera.up();
        let slant = up[1] / forward[1];
        params.up = [0, 1, 2, 3].map(|k| match k {
            0 | 2 => (up[k] - forward[k] * slant) as f32,
            _ => 0.0,
        });
        Ok(params)
    }
}
