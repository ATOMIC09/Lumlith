//! The pinhole camera.

/// A pinhole camera looking along a yaw and pitch.
///
/// Angles are in degrees with the game's convention: yaw 0 looks south (+z), 90 west (-x), 180
/// north (-z), 270 east (+x); a positive pitch looks down. Pixel (0, 0) is the top left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    /// The eye, in block coordinates.
    pub eye: [f64; 3],
    /// Yaw in degrees.
    pub yaw: f64,
    /// Pitch in degrees; positive looks down.
    pub pitch: f64,
    /// Field of view in degrees, vertical unless `horizontal_fov` is set.
    pub fov: f64,
    /// True when `fov` is the horizontal angle.
    pub horizontal_fov: bool,
    /// Image width in pixels.
    pub width: u32,
    /// Image height in pixels.
    pub height: u32,
    /// When set, parallel rays: the number of blocks the image height spans. `fov` is then ignored.
    pub ortho: Option<f64>,
}

fn normalised(v: [f64; 3]) -> [f64; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    v.map(|c| c / len)
}

impl Camera {
    /// Checks that the image has pixels and the field of view lies between 0 and 180 degrees.
    pub fn validate(&self) -> Result<(), String> {
        if self.width == 0 || self.height == 0 {
            return Err("the image size must be at least 1 x 1".to_string());
        }
        if let Some(blocks) = self.ortho {
            if !(blocks > 0.0 && blocks.is_finite()) {
                return Err(
                    "the orthographic height must be a positive number of blocks".to_string(),
                );
            }
        } else if !(self.fov > 0.0 && self.fov < 180.0) {
            return Err("the field of view must be between 0 and 180 degrees".to_string());
        }
        if !self
            .eye
            .iter()
            .chain([&self.yaw, &self.pitch])
            .all(|v| v.is_finite())
        {
            return Err("the eye, yaw and pitch must be finite".to_string());
        }
        Ok(())
    }

    /// The unit vector the camera looks along.
    pub fn forward(&self) -> [f64; 3] {
        let (sy, cy) = self.yaw.to_radians().sin_cos();
        let (sp, cp) = self.pitch.to_radians().sin_cos();
        [-sy * cp, -sp, cy * cp]
    }

    /// The unit vector to the right of the image; it is horizontal.
    pub fn right(&self) -> [f64; 3] {
        let (sy, cy) = self.yaw.to_radians().sin_cos();
        [-cy, 0.0, -sy]
    }

    /// The unit vector to the top of the image.
    pub fn up(&self) -> [f64; 3] {
        let (sy, cy) = self.yaw.to_radians().sin_cos();
        let (sp, cp) = self.pitch.to_radians().sin_cos();
        [-sy * sp, cp, cy * sp]
    }

    /// The origin and unit direction of the camera ray through the point (`px`, `py`), as for
    /// [`Camera::ray`]. Perspective rays start at the eye; orthographic rays all look along
    /// `forward()` and start on the plane through the eye, spread over the image.
    pub fn ray_from(&self, px: f64, py: f64) -> ([f64; 3], [f64; 3]) {
        let Some(blocks) = self.ortho else {
            return (self.eye, self.ray(px, py));
        };
        let (w, h) = (f64::from(self.width), f64::from(self.height));
        let half_h = blocks / 2.0;
        let half_w = half_h * w / h;
        let x = (px / w * 2.0 - 1.0) * half_w;
        let y = (1.0 - py / h * 2.0) * half_h;
        let (r, u) = (self.right(), self.up());
        let origin = [0, 1, 2].map(|k| self.eye[k] + r[k] * x + u[k] * y);
        (origin, self.forward())
    }

    /// The unit direction of the ray through the point (`px`, `py`) of the image, in pixels from
    /// the top left corner: pixel (0, 0) has its centre at (0.5, 0.5).
    pub fn ray(&self, px: f64, py: f64) -> [f64; 3] {
        let (w, h) = (f64::from(self.width), f64::from(self.height));
        let half = (self.fov.to_radians() / 2.0).tan();
        let (tx, ty) = if self.horizontal_fov {
            (half, half * h / w)
        } else {
            (half * w / h, half)
        };
        let x = (px / w * 2.0 - 1.0) * tx;
        let y = (1.0 - py / h * 2.0) * ty;
        let (f, r, u) = (self.forward(), self.right(), self.up());
        normalised([0, 1, 2].map(|k| f[k] + r[k] * x + u[k] * y))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn camera(yaw: f64, pitch: f64) -> Camera {
        Camera {
            eye: [0.0; 3],
            yaw,
            pitch,
            fov: 90.0,
            horizontal_fov: false,
            width: 100,
            height: 100,
            ortho: None,
        }
    }

    fn near(a: [f64; 3], b: [f64; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9)
    }

    #[test]
    fn yaw_follows_the_game() {
        assert!(near(camera(0.0, 0.0).forward(), [0.0, 0.0, 1.0]));
        assert!(near(camera(90.0, 0.0).forward(), [-1.0, 0.0, 0.0]));
        assert!(near(camera(180.0, 0.0).forward(), [0.0, 0.0, -1.0]));
        assert!(near(camera(270.0, 0.0).forward(), [1.0, 0.0, 0.0]));
        // Looking south, the right of the image is west; looking north, east.
        assert!(near(camera(0.0, 0.0).right(), [-1.0, 0.0, 0.0]));
        assert!(near(camera(180.0, 0.0).right(), [1.0, 0.0, 0.0]));
        assert!(near(camera(90.0, 0.0).right(), [0.0, 0.0, -1.0]));
        assert!(near(camera(270.0, 0.0).right(), [0.0, 0.0, 1.0]));
    }

    #[test]
    fn positive_pitch_looks_down() {
        assert!(near(camera(0.0, 90.0).forward(), [0.0, -1.0, 0.0]));
        assert!(near(camera(0.0, -90.0).forward(), [0.0, 1.0, 0.0]));
        assert!(camera(123.0, 30.0).forward()[1] < 0.0);
        // Looking straight down with yaw 0 (south), the top of the image points south.
        assert!(near(camera(0.0, 90.0).up(), [0.0, 0.0, 1.0]));
        assert!(near(camera(180.0, 90.0).up(), [0.0, 0.0, -1.0]));
        // The three vectors are perpendicular.
        let c = camera(37.0, 22.0);
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        assert!(dot(c.forward(), c.right()).abs() < 1e-12);
        assert!(dot(c.forward(), c.up()).abs() < 1e-12);
        assert!(dot(c.right(), c.up()).abs() < 1e-12);
    }

    #[test]
    fn rays_cover_the_field_of_view() {
        let c = camera(0.0, 0.0);
        // The centre of a 100 x 100 image looks straight ahead.
        assert!(near(c.ray(50.0, 50.0), [0.0, 0.0, 1.0]));
        // The top left corner: left of the image is east (+x) for a camera looking south, up is +y.
        let d = c.ray(0.0, 0.0);
        assert!(d[0] > 0.0 && d[1] > 0.0 && d[2] > 0.0);
        // A vertical field of 90 degrees: the top edge is 45 degrees up.
        let top = c.ray(50.0, 0.0);
        assert!((top[1] / top[2] - 1.0).abs() < 1e-9);
        // Pixel (0, 0) is the top left: its centre is left of and above the image centre.
        let first = c.ray(0.5, 0.5);
        assert!(first[0] > 0.0 && first[1] > 0.0);
        // A wide image: the vertical field stays 90 degrees, the horizontal one grows.
        let wide = Camera { width: 200, ..c };
        let side = wide.ray(0.0, 50.0);
        assert!((side[0] / side[2] - 2.0).abs() < 1e-9);
        // With a horizontal field the width is 90 degrees and the height shrinks.
        let h = Camera {
            horizontal_fov: true,
            ..wide
        };
        let side = h.ray(0.0, 50.0);
        assert!((side[0] / side[2] - 1.0).abs() < 1e-9);
        let top = h.ray(100.0, 0.0);
        assert!((top[1] / top[2] - 0.5).abs() < 1e-9);
    }

    #[test]
    fn orthographic_rays_are_parallel_and_spread_over_the_image() {
        let c = Camera {
            ortho: Some(10.0),
            eye: [1.0, 2.0, 3.0],
            ..camera(180.0, 90.0)
        };
        let (o, d) = c.ray_from(50.0, 50.0);
        assert!(near(o, [1.0, 2.0, 3.0]) && near(d, [0.0, -1.0, 0.0]));
        // Straight down looking north: the top of the image is north, the right is east.
        let (o, d) = c.ray_from(100.0, 0.0);
        assert!(near(o, [6.0, 2.0, -2.0]) && near(d, [0.0, -1.0, 0.0]));
        assert!(near(camera(0.0, 0.0).ray_from(10.0, 20.0).0, [0.0; 3]));
        let bad = Camera {
            ortho: Some(0.0),
            ..c
        };
        assert!(bad.validate().is_err());
    }

    #[test]
    fn validation() {
        assert!(camera(0.0, 0.0).validate().is_ok());
        assert!(
            Camera {
                width: 0,
                ..camera(0.0, 0.0)
            }
            .validate()
            .is_err()
        );
        assert!(
            Camera {
                fov: 0.0,
                ..camera(0.0, 0.0)
            }
            .validate()
            .is_err()
        );
        assert!(
            Camera {
                fov: 180.0,
                ..camera(0.0, 0.0)
            }
            .validate()
            .is_err()
        );
        assert!(
            Camera {
                yaw: f64::NAN,
                ..camera(0.0, 0.0)
            }
            .validate()
            .is_err()
        );
    }
}
