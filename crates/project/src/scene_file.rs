//! Scene files: a view saved as JSON, so that it can be drawn again.

use std::fs;
use std::path::{Path, PathBuf};

use scene::RenderBox;
use serde::{Deserialize, Serialize, Serializer};
use serde_json::Value;
use trace::{CLOUD_BASE, Camera, PathSettings, Place, Settings, Tone};
use world::Dimension;

use crate::{Error, Mode, PngDepth};

/// The version of a scene file that uses nothing newer.
const VERSION: u32 = 1;
/// The newest version written and read here.
const NEWEST_VERSION: u32 = 2;
/// What the file calls itself.
const FORMAT: &str = "lumlith-scene";

/// A saved view: the world, the box, the camera, the image and how it is rendered.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneFile {
    /// The version of the file form as read; a file is written with the one its contents need.
    pub version: u32,
    /// The world, as the user named it.
    pub world: String,
    /// The dimension of the box.
    pub dimension: Dimension,
    /// The render box.
    pub bounds: SceneBox,
    /// The camera.
    pub camera: SceneCamera,
    /// The image.
    pub image: SceneImage,
    /// How the view is rendered.
    pub render: SceneRender,
    /// One biome to tint everything with; `None` takes the world's own biomes.
    pub biome: Option<String>,
    /// Other places to look from, saved with the scene.
    pub views: Vec<SceneView>,
}

/// A named camera saved with a scene.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneView {
    /// What the user calls it; need not be unique.
    pub name: String,
    /// The eye, in block coordinates.
    pub position: [f64; 3],
    /// Yaw in degrees.
    pub yaw: f64,
    /// Pitch in degrees; positive looks down.
    pub pitch: f64,
    /// The vertical field of view in degrees.
    pub field_of_view: f64,
    /// A point the sharp plane goes through, with blur.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sharp_at: Option<[f64; 3]>,
}

/// The corners of the render box.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneBox {
    /// The lowest block, inclusive.
    pub min: [i32; 3],
    /// The block just past the highest one, exclusive.
    pub max: [i32; 3],
}

/// Where the camera is and where it looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneCamera {
    /// The eye, in block coordinates.
    pub eye: [f64; 3],
    /// Yaw in degrees.
    pub yaw: f64,
    /// Pitch in degrees; positive looks down.
    pub pitch: f64,
    /// The kind of rays.
    pub lens: Lens,
    /// The blur of a perspective lens, 0 (none) to 1.
    pub blur: f64,
    /// A point the sharp plane goes through; `None` takes what the middle of the picture shows.
    pub sharp_at: Option<[f64; 3]>,
}

/// The kind of rays a camera casts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lens {
    /// Rays from the eye.
    Perspective {
        /// The field of view in degrees.
        fov: f64,
        /// The direction the field of view is measured in.
        axis: Axis,
    },
    /// Parallel rays.
    Orthographic {
        /// How many blocks the image height spans.
        height: f64,
    },
    /// The full sphere around the eye, in a picture twice as wide as high.
    Panorama,
}

/// The direction of a field of view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    /// Across the image height.
    Vertical,
    /// Across the image width.
    Horizontal,
}

/// The size and depth of the image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SceneImage {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Bits per channel of the PNG: 8 or 16.
    pub bits: u32,
}

/// The settings of the renderer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneRender {
    /// The look: albedo, path, preview or fancy.
    pub mode: SceneMode,
    /// Samples per pixel.
    pub samples: u32,
    /// Seed of the jitter.
    pub seed: u64,
    /// Bounces after the first hit.
    pub depth: u32,
    /// The sun's place.
    pub sun: Sun,
    /// Exposure in stops.
    pub exposure: f32,
    /// The tone curve.
    pub tone: Tone,
    /// Aimed emitter rays.
    pub aimed_rays: bool,
    /// The distance in blocks from which on nothing but fog is seen; 0: no fog.
    pub fog: f32,
    /// How strongly the light of the sun or the moon shows in the air, 0 (not at all) to 1;
    /// only path traced pictures have it.
    pub sunbeams: f32,
    /// The clouds are in the sky; in the End, which has none, the purple glow is.
    pub clouds: bool,
    /// The clouds are drawn also when the eye is above them; see [`SceneFile::clouds_shown`].
    pub clouds_above: bool,
    /// The height of the clouds' under side; usually [`CLOUD_BASE`].
    pub cloud_height: f64,
}

/// What is rendered.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SceneMode {
    /// The texture colour of the first surface.
    Albedo,
    /// Path traced light.
    Path,
    /// The quick light: without noise, done in one go.
    Preview,
    /// The game's own light; [`SceneRender::exposure`] is its brightness setting, see
    /// [`crate::game_brightness`].
    Fancy,
    /// The look Vibrant: path traced light with another sky, light, water and mood; on a graphics
    /// card only.
    Vibrant,
}

/// The sun's place, by game time or by angles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sun {
    /// The game time in ticks.
    Time(f64),
    /// Compass degrees and height above the horizon.
    Angles {
        /// 0 is north, 90 east.
        azimuth: f64,
        /// Degrees above the horizon.
        altitude: f64,
    },
}

// The fields of the file's form are written in the order they are declared in.

/// The scene file as it is written.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Form {
    format: String,
    version: u32,
    world: String,
    #[serde(with = "DimensionForm")]
    dimension: Dimension,
    #[serde(rename = "box")]
    bounds: SceneBox,
    camera: CameraForm,
    /// Left out when `advanced.sun` takes its place.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "whole"
    )]
    time: Option<f64>,
    clouds: bool,
    /// Only written when it says something, so that other files keep their form.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    clouds_above: bool,
    /// Left out at the usual height, so that other files keep their form.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "whole"
    )]
    cloud_height: Option<f64>,
    brightness: f32,
    #[serde(serialize_with = "whole_fog")]
    fog: f32,
    /// Left out without them, so that other files keep their form.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sunbeams: Option<f32>,
    output: OutputForm,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    views: Vec<SceneView>,
    #[serde(default, skip_serializing_if = "Advanced::is_empty")]
    advanced: Advanced,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CameraForm {
    position: [f64; 3],
    yaw: f64,
    pitch: f64,
    /// The vertical one; left out when `advanced` has another lens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    field_of_view: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    blur: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sharp_at: Option<[f64; 3]>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OutputForm {
    resolution: [u32; 2],
    samples: u32,
    /// Only written for a picture that is not the usual flat one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    picture: Option<PictureForm>,
}

/// The kinds of picture with a name in the file.
#[derive(Serialize, Deserialize)]
enum PictureForm {
    #[serde(rename = "360")]
    Panorama,
}

/// What the window has no control for; only what differs from the usual is written.
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Advanced {
    #[serde(skip_serializing_if = "Option::is_none")]
    mode: Option<SceneMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    seed: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    depth: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tone: Option<ToneValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    aimed_rays: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bits: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    biome: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sun: Option<Angles>,
    #[serde(skip_serializing_if = "Option::is_none")]
    horizontal_field_of_view: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    orthographic_height: Option<f64>,
}

impl Advanced {
    fn is_empty(&self) -> bool {
        matches!(
            self,
            Advanced {
                mode: None,
                seed: None,
                depth: None,
                tone: None,
                aimed_rays: None,
                bits: None,
                biome: None,
                sun: None,
                horizontal_field_of_view: None,
                orthographic_height: None,
            }
        )
    }
}

/// The sun by angles.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Angles {
    azimuth: f64,
    altitude: f64,
}

/// The usual values of what `advanced` holds.
const USUAL_MODE: SceneMode = SceneMode::Path;
const USUAL_SEED: u64 = 0;
const USUAL_DEPTH: u32 = 5;
const USUAL_TONE: Tone = Tone::Shoulder;
const USUAL_AIMED_RAYS: bool = true;
const USUAL_BITS: u32 = 8;

/// The largest number up to which every whole number is an `f64`.
const EXACT: f64 = 9_007_199_254_740_992.0;

/// True when `n` can be written without a fraction and be read back to the same bits.
fn is_whole(n: f64) -> bool {
    n.is_sign_positive() && n.fract() == 0.0 && n <= EXACT
}

/// Writes a number, without a fraction if it has none.
fn whole<S: Serializer>(n: &Option<f64>, to: S) -> Result<S::Ok, S::Error> {
    match *n {
        Some(n) if is_whole(n) => to.serialize_u64(n as u64),
        Some(n) => to.serialize_f64(n),
        None => to.serialize_none(),
    }
}

/// Writes the fog as [`whole`] does, with the shortest digits of an `f32`.
fn whole_fog<S: Serializer>(n: &f32, to: S) -> Result<S::Ok, S::Error> {
    if is_whole(f64::from(*n)) {
        to.serialize_u64(*n as u64)
    } else {
        to.serialize_f32(*n)
    }
}

impl Form {
    fn of(scene: &SceneFile) -> Form {
        fn differs<T: PartialEq>(value: T, usual: T) -> Option<T> {
            (value != usual).then_some(value)
        }
        let render = &scene.render;
        let (field_of_view, horizontal, orthographic) = match scene.camera.lens {
            Lens::Perspective {
                fov,
                axis: Axis::Vertical,
            } => (Some(fov), None, None),
            Lens::Perspective {
                fov,
                axis: Axis::Horizontal,
            } => (None, Some(fov), None),
            Lens::Orthographic { height } => (None, None, Some(height)),
            Lens::Panorama => (None, None, None),
        };
        let picture = (scene.camera.lens == Lens::Panorama).then_some(PictureForm::Panorama);
        let (time, sun) = match render.sun {
            Sun::Time(ticks) => (Some(ticks), None),
            Sun::Angles { azimuth, altitude } => (None, Some(Angles { azimuth, altitude })),
        };
        Form {
            format: FORMAT.to_string(),
            version: scene.needed_version(),
            world: scene.world.clone(),
            dimension: scene.dimension,
            bounds: scene.bounds,
            camera: CameraForm {
                position: scene.camera.eye,
                yaw: scene.camera.yaw,
                pitch: scene.camera.pitch,
                field_of_view,
                blur: differs(scene.camera.blur, 0.0),
                sharp_at: scene.camera.sharp_at,
            },
            time,
            clouds: render.clouds,
            clouds_above: render.clouds_above && scene.above_clouds(),
            cloud_height: differs(render.cloud_height, CLOUD_BASE),
            brightness: render.exposure,
            fog: render.fog,
            sunbeams: differs(render.sunbeams, 0.0),
            output: OutputForm {
                resolution: [scene.image.width, scene.image.height],
                samples: render.samples,
                picture,
            },
            views: scene.views.clone(),
            advanced: Advanced {
                mode: differs(render.mode, USUAL_MODE),
                seed: differs(render.seed, USUAL_SEED),
                depth: differs(render.depth, USUAL_DEPTH),
                tone: differs(render.tone, USUAL_TONE).map(ToneValue),
                aimed_rays: differs(render.aimed_rays, USUAL_AIMED_RAYS),
                bits: differs(scene.image.bits, USUAL_BITS),
                biome: scene.biome.clone(),
                sun,
                horizontal_field_of_view: horizontal,
                orthographic_height: orthographic,
            },
        }
    }

    /// The scene of the form; the error says which field is missing or given twice.
    fn scene(self) -> Result<SceneFile, String> {
        let advanced = self.advanced;
        let sun = match (self.time, advanced.sun) {
            (Some(ticks), None) => Sun::Time(ticks),
            (None, Some(Angles { azimuth, altitude })) => Sun::Angles { azimuth, altitude },
            (None, None) => return Err("missing field `time`".to_string()),
            (Some(_), Some(_)) => {
                return Err("time and advanced.sun cannot both be given".to_string());
            }
        };
        let perspective = |fov, axis| Lens::Perspective { fov, axis };
        let flat = match (
            self.camera.field_of_view,
            advanced.horizontal_field_of_view,
            advanced.orthographic_height,
        ) {
            (Some(fov), None, None) => Some(perspective(fov, Axis::Vertical)),
            (None, Some(fov), None) => Some(perspective(fov, Axis::Horizontal)),
            (None, None, Some(height)) => Some(Lens::Orthographic { height }),
            (None, None, None) => None,
            _ => {
                return Err("only one of camera.field_of_view, \
                    advanced.horizontal_field_of_view and advanced.orthographic_height \
                    can be given"
                    .to_string());
            }
        };
        // A 360 picture needs none of these; what a file says of them does not count.
        let lens = match (self.output.picture, flat) {
            (Some(PictureForm::Panorama), _) => Lens::Panorama,
            (None, Some(lens)) => lens,
            (None, None) => return Err("missing field `field_of_view`".to_string()),
        };
        let [width, height] = self.output.resolution;
        Ok(SceneFile {
            version: self.version,
            world: self.world,
            dimension: self.dimension,
            bounds: self.bounds,
            camera: SceneCamera {
                eye: self.camera.position,
                yaw: self.camera.yaw,
                pitch: self.camera.pitch,
                lens,
                blur: self.camera.blur.unwrap_or(0.0),
                sharp_at: self.camera.sharp_at,
            },
            image: SceneImage {
                width,
                height,
                bits: advanced.bits.unwrap_or(USUAL_BITS),
            },
            render: SceneRender {
                mode: advanced.mode.unwrap_or(USUAL_MODE),
                samples: self.output.samples,
                seed: advanced.seed.unwrap_or(USUAL_SEED),
                depth: advanced.depth.unwrap_or(USUAL_DEPTH),
                sun,
                exposure: self.brightness,
                tone: advanced.tone.map_or(USUAL_TONE, |tone| tone.0),
                aimed_rays: advanced.aimed_rays.unwrap_or(USUAL_AIMED_RAYS),
                fog: self.fog,
                sunbeams: self.sunbeams.unwrap_or(0.0),
                clouds: self.clouds,
                clouds_above: self.clouds_above,
                cloud_height: self.cloud_height.unwrap_or(CLOUD_BASE),
            },
            biome: advanced.biome,
            views: self.views,
        })
    }
}

/// A [`Tone`] by its name in the file.
#[derive(Serialize, Deserialize)]
struct ToneValue(#[serde(with = "ToneForm")] Tone);

/// The file form of [`Dimension`].
#[derive(Serialize, Deserialize)]
#[serde(remote = "Dimension", rename_all = "lowercase")]
enum DimensionForm {
    Overworld,
    Nether,
    End,
}

/// The file form of [`Tone`].
#[derive(Serialize, Deserialize)]
#[serde(remote = "Tone", rename_all = "lowercase")]
enum ToneForm {
    None,
    Shoulder,
}

impl SceneFile {
    /// Reads and checks a scene file.
    pub fn load(path: &Path) -> Result<SceneFile, Error> {
        fs::read(path)
            .map_err(|e| format!("cannot read the file: {e}"))
            .and_then(|bytes| parse(&bytes))
            .map_err(|e| at(path, e))
    }

    /// A scene of the whole box with the program's usual settings, seen from the south-east and
    /// above, as near as the box allows; see [`SceneFile::frame_box`] for the angle.
    pub fn for_box(world: String, dimension: Dimension, bounds: SceneBox) -> SceneFile {
        let mut scene = SceneFile {
            version: VERSION,
            world,
            dimension,
            bounds,
            camera: SceneCamera {
                eye: [0.0; 3],
                yaw: 135.0,
                pitch: FIRST_PITCH,
                lens: Lens::Perspective {
                    fov: 50.0,
                    axis: Axis::Vertical,
                },
                blur: 0.0,
                sharp_at: None,
            },
            image: SceneImage {
                width: 1920,
                height: 1080,
                bits: USUAL_BITS,
            },
            render: SceneRender {
                mode: USUAL_MODE,
                samples: 1024,
                seed: USUAL_SEED,
                depth: USUAL_DEPTH,
                sun: Sun::Time(9000.0),
                exposure: 0.0,
                tone: USUAL_TONE,
                aimed_rays: USUAL_AIMED_RAYS,
                fog: 0.0,
                sunbeams: 0.0,
                clouds: true,
                clouds_above: false,
                cloud_height: CLOUD_BASE,
            },
            biome: None,
            views: Vec::new(),
        };
        scene.frame_box();
        scene
    }

    /// The oldest version of the file form that can say all this scene uses.
    fn needed_version(&self) -> u32 {
        let newer = matches!(
            self.render.mode,
            SceneMode::Preview | SceneMode::Fancy | SceneMode::Vibrant
        ) || self.camera.blur != 0.0
            || self.camera.sharp_at.is_some()
            || self.camera.lens == Lens::Panorama
            || self.render.sunbeams != 0.0
            || !self.views.is_empty();
        if newer { 2 } else { VERSION }
    }

    /// The scene seen from view `n` (from 0), with its camera; `None` when there is no such view.
    /// A 360 picture stays one.
    pub fn view_scene(&self, n: usize) -> Option<SceneFile> {
        let view = self.views.get(n)?;
        let mut scene = self.clone();
        scene.camera.eye = view.position;
        scene.camera.yaw = view.yaw;
        scene.camera.pitch = view.pitch;
        scene.camera.sharp_at = view.sharp_at;
        if scene.camera.lens != Lens::Panorama {
            scene.camera.lens = Lens::Perspective {
                fov: view.field_of_view,
                axis: Axis::Vertical,
            };
        }
        Some(scene)
    }

    /// Whether the eye is above the clouds' under side, where they show only when asked for.
    fn above_clouds(&self) -> bool {
        self.camera.eye[1] > self.render.cloud_height
    }

    /// Whether the clouds are on for the height of the eye. In the End, where `clouds` is the
    /// purple glow, the height does not matter.
    pub fn clouds_shown(&self) -> bool {
        let asked = self.dimension == Dimension::Overworld && self.above_clouds();
        self.render.clouds && (!asked || self.render.clouds_above)
    }

    /// Turns the clouds on or off for the height of the eye: below them the file's `clouds`,
    /// above them `clouds_above`.
    pub fn set_clouds_shown(&mut self, on: bool) {
        if self.dimension == Dimension::Overworld && self.above_clouds() {
            self.render.clouds_above = on;
            self.render.clouds |= on;
        } else {
            self.render.clouds = on;
        }
    }

    /// Moves the eye to where the whole box is seen in an image of the present size, for a
    /// camera that nobody has moved. In the overworld it also sets the pitch: the steepest
    /// whole degree from 35 down to 15 that keeps the eye under the clouds, which would hide
    /// the box, and 35 where none does. Elsewhere the camera looks on as it did.
    pub fn frame_box(&mut self) {
        if self.dimension == Dimension::Overworld {
            for degrees in (LEAST_FIRST_PITCH..=FIRST_PITCH as u8).rev() {
                self.camera.pitch = f64::from(degrees);
                self.camera.eye = framing_eye(&self.camera(), self.bounds);
                if self.camera.eye[1] <= HIGHEST_FIRST_EYE {
                    return;
                }
            }
            self.camera.pitch = FIRST_PITCH;
        }
        self.camera.eye = framing_eye(&self.camera(), self.bounds);
    }

    /// Checks the scene and writes it, creating the folder; a failure leaves no half file.
    pub fn save(&self, path: &Path) -> Result<(), Error> {
        let text = self.to_text().map_err(|e| at(path, e.to_string()))?;
        let failed = |e: std::io::Error| at(path, format!("cannot write the file: {e}"));
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            fs::create_dir_all(dir).map_err(failed)?;
        }
        let mut part = path.as_os_str().to_owned();
        part.push(".part");
        let part = PathBuf::from(part);
        let written = fs::write(&part, text).and_then(|()| fs::rename(&part, path));
        if written.is_err() {
            // Best effort; the first failure is the one to report.
            let _ = fs::remove_file(&part);
        }
        written.map_err(failed)
    }

    /// Reads and checks the text of a scene file.
    pub fn from_text(text: &str) -> Result<SceneFile, Error> {
        parse(text.as_bytes()).map_err(Error::Other)
    }

    /// Checks the scene and gives the text of its file.
    pub fn to_text(&self) -> Result<String, Error> {
        self.validate()?;
        let mut text = serde_json::to_string_pretty(&Form::of(self)).map_err(crate::other)?;
        text.push('\n');
        Ok(text)
    }

    /// Refuses values that cannot be.
    pub fn validate(&self) -> Result<(), Error> {
        let fail = |text: String| Err(Error::Other(text));
        if !(VERSION..=NEWEST_VERSION).contains(&self.version) {
            return fail(format!("version must be {VERSION} or {NEWEST_VERSION}"));
        }
        if let Err(e) = self.render_box() {
            return fail(format!("box: {e}"));
        }
        if let Err(e) = self.camera().validate() {
            return fail(format!("camera: {e}"));
        }
        if !(0.0..=1.0).contains(&self.camera.blur) {
            return fail("camera.blur must be a number from 0 to 1".to_string());
        }
        let finite = |p: Option<[f64; 3]>| p.is_none_or(|p| p.iter().all(|v| v.is_finite()));
        if !finite(self.camera.sharp_at) {
            return fail("camera.sharp_at must be finite numbers".to_string());
        }
        let SceneImage { width, height, .. } = self.image;
        if self.camera.lens == Lens::Panorama && u64::from(width) != 2 * u64::from(height) {
            return fail(format!(
                "a 360 picture must be twice as wide as high, not {width} x {height}"
            ));
        }
        if self.views.len() > MOST_VIEWS {
            return fail(format!("views: at most {MOST_VIEWS}"));
        }
        for (n, view) in self.views.iter().enumerate() {
            let at = format!("views[{n}]");
            if !(1..=MOST_NAME).contains(&view.name.chars().count()) {
                return fail(format!("{at}.name must have 1 to {MOST_NAME} characters"));
            }
            if !finite(view.sharp_at) {
                return fail(format!("{at}.sharp_at must be finite numbers"));
            }
            let camera = Camera {
                eye: view.position,
                yaw: view.yaw,
                pitch: view.pitch,
                fov: view.field_of_view,
                ortho: None,
                panorama: false,
                ..self.camera()
            };
            if let Err(e) = camera.validate() {
                return fail(format!("{at}: {e}"));
            }
        }
        if self.render.samples == 0 {
            return fail("output.samples must be at least 1".to_string());
        }
        if self.image.bits != 8 && self.image.bits != 16 {
            return fail(format!(
                "advanced.bits must be 8 or 16, not {}",
                self.image.bits
            ));
        }
        match self.render.sun {
            Sun::Time(ticks) if !ticks.is_finite() => {
                return fail("time must be a finite number".to_string());
            }
            Sun::Angles { azimuth, altitude } if !(azimuth.is_finite() && altitude.is_finite()) => {
                return fail("advanced.sun must be finite numbers".to_string());
            }
            _ => {}
        }
        if !self.render.exposure.is_finite() {
            return fail("brightness must be a finite number".to_string());
        }
        if !(self.render.fog.is_finite() && self.render.fog >= 0.0) {
            return fail("fog must be a number of blocks, 0 or more".to_string());
        }
        if !(0.0..=1.0).contains(&self.render.sunbeams) {
            return fail("sunbeams must be a number from 0 to 1".to_string());
        }
        if !(LEAST_CLOUD_HEIGHT..=MOST_CLOUD_HEIGHT).contains(&self.render.cloud_height) {
            return fail(format!(
                "cloud_height must be a number from {LEAST_CLOUD_HEIGHT} to {MOST_CLOUD_HEIGHT}"
            ));
        }
        Ok(())
    }

    /// The render box.
    pub fn render_box(&self) -> Result<RenderBox, Error> {
        RenderBox::new(self.dimension, self.bounds.min, self.bounds.max).map_err(crate::other)
    }

    /// The camera.
    pub fn camera(&self) -> Camera {
        let (fov, horizontal_fov, ortho) = match self.camera.lens {
            Lens::Perspective { fov, axis } => (fov, axis == Axis::Horizontal, None),
            // Parallel rays have no field of view; any valid one will do.
            Lens::Orthographic { height } => (60.0, false, Some(height)),
            Lens::Panorama => (60.0, false, None),
        };
        Camera {
            eye: self.camera.eye,
            yaw: self.camera.yaw,
            pitch: self.camera.pitch,
            fov,
            horizontal_fov,
            width: self.image.width,
            height: self.image.height,
            ortho,
            blur: self.camera.blur,
            // Everything sharp until `LoadedScene::camera` finds the sharp plane.
            sharp: f64::INFINITY,
            panorama: self.camera.lens == Lens::Panorama,
        }
    }

    /// Samples and seed, with the caller's number of threads.
    pub fn settings(&self, threads: Option<usize>) -> Settings {
        Settings {
            samples: self.render.samples,
            seed: self.render.seed,
            threads,
        }
    }

    /// The settings of the light, used in path and preview mode.
    pub fn path_settings(&self) -> PathSettings {
        let sun = match self.render.sun {
            Sun::Time(ticks) => trace::sun_at_time(ticks),
            Sun::Angles { azimuth, altitude } => trace::sun_at_angles(azimuth, altitude),
        };
        PathSettings {
            depth: self.render.depth,
            sun,
            exposure: self.render.exposure,
            tone: self.render.tone,
            fog: self.render.fog,
            sunbeams: self.render.sunbeams,
            vibrant: self.render.mode == SceneMode::Vibrant,
            clouds: self.clouds_shown(),
            cloud_height: self.render.cloud_height,
            place: match place_of(self.dimension) {
                // The switch of the clouds is that of the purple glow in the End.
                Place::End { .. } => Place::End {
                    glow: self.render.clouds,
                },
                place => place,
            },
        }
    }

    /// What is rendered.
    pub fn mode(&self) -> Mode {
        match self.render.mode {
            SceneMode::Albedo => Mode::Albedo,
            SceneMode::Path | SceneMode::Vibrant => Mode::Path(self.path_settings()),
            SceneMode::Preview => Mode::Preview(self.path_settings()),
            SceneMode::Fancy => {
                let brightness = crate::game_brightness(self.render.exposure);
                Mode::Fancy(self.path_settings(), brightness)
            }
        }
    }

    /// The PNG's depth.
    pub fn png_depth(&self) -> PngDepth {
        if self.image.bits == 16 {
            PngDepth::Sixteen
        } else {
            PngDepth::Eight
        }
    }
}

/// How a dimension is lit.
pub fn place_of(dimension: Dimension) -> Place {
    match dimension {
        Dimension::Overworld => Place::Overworld,
        Dimension::Nether => Place::NETHER,
        Dimension::End => Place::End { glow: false },
    }
}

/// `light` as it is in `dimension`.
pub fn light_in(light: PathSettings, dimension: Dimension) -> PathSettings {
    PathSettings {
        place: place_of(dimension),
        ..light
    }
}

/// The most views of one scene.
const MOST_VIEWS: usize = 100;
/// The most characters of a view's name.
const MOST_NAME: usize = 60;

/// The lowest height a scene's clouds may have.
const LEAST_CLOUD_HEIGHT: f64 = -64.0;
/// The highest.
const MOST_CLOUD_HEIGHT: f64 = 2048.0;

/// How steeply a new box is looked down on, in degrees, where the clouds allow it.
const FIRST_PITCH: f64 = 35.0;
/// The flattest first look; from flatter the box hides too much of itself.
const LEAST_FIRST_PITCH: u8 = 15;
/// The highest first eye in the overworld, a little under the clouds.
const HIGHEST_FIRST_EYE: f64 = CLOUD_BASE - 2.0;

/// The part of the image left free on each side of a framed box.
const MARGIN: f64 = 0.05;

/// The eye nearest to the middle of `bounds`, looking at it as `camera` does, from which all
/// corners are inside the image with [`MARGIN`] to spare.
fn framing_eye(camera: &Camera, bounds: SceneBox) -> [f64; 3] {
    let (min, max) = (bounds.min.map(f64::from), bounds.max.map(f64::from));
    let middle = [0, 1, 2].map(|k| (min[k] + max[k]) / 2.0);
    let (forward, right, up) = (camera.forward(), camera.right(), camera.up());
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    // How far sideways and up a point may be for each block of depth; the field is vertical.
    let tan_y = (camera.fov.to_radians() / 2.0).tan();
    let tan_x = tan_y * f64::from(camera.width) / f64::from(camera.height);
    let inside = 1.0 - 2.0 * MARGIN;
    let mut distance = 0.0_f64;
    for corner in 0..8 {
        let from_middle = [0, 1, 2].map(|k| {
            let end = if corner >> k & 1 == 0 { min } else { max };
            end[k] - middle[k]
        });
        // The corner's depth is `distance + dot(from_middle, forward)`.
        let depth = (dot(from_middle, right).abs() / (inside * tan_x))
            .max(dot(from_middle, up).abs() / (inside * tan_y));
        distance = distance.max(depth - dot(from_middle, forward));
    }
    [0, 1, 2].map(|k| middle[k] - forward[k] * distance)
}

/// An error about the file at `path`.
fn at(path: &Path, text: String) -> Error {
    Error::Other(format!("{}: {text}", path.display()))
}

/// Reads and checks the bytes of a scene file; the error does not name the file.
fn parse(bytes: &[u8]) -> Result<SceneFile, String> {
    // Some editors start a UTF-8 file with a byte order mark; it is not part of the JSON.
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    // The version comes first: a newer file must say so, not that a field of it is unknown.
    let value: Value =
        serde_json::from_slice(bytes).map_err(|e| format!("cannot read the JSON: {e}"))?;
    if value.get("format").and_then(Value::as_str) != Some(FORMAT) {
        return Err("not a Lumlith scene file".to_string());
    }
    let Some(version) = value.get("version") else {
        return Err("missing field `version`".to_string());
    };
    match version.as_u64() {
        Some(v) if (u64::from(VERSION)..=u64::from(NEWEST_VERSION)).contains(&v) => {}
        Some(v) if v > u64::from(NEWEST_VERSION) => {
            return Err(format!(
                "scene file version {v} is newer than version {NEWEST_VERSION}, the newest this program reads"
            ));
        }
        _ => {
            return Err(format!(
                "version must be {VERSION} or {NEWEST_VERSION}, not {version}"
            ));
        }
    }
    // Read again from the bytes, not from `value`, so that errors have a line and a column.
    let form: Form = serde_json::from_slice(bytes).map_err(|e| describe(bytes, &e))?;
    let scene = form.scene()?;
    scene.validate().map_err(|e| e.to_string())?;
    Ok(scene)
}

/// The text of a reading error, on one line and naming the field.
fn describe(bytes: &[u8], e: &serde_json::Error) -> String {
    let text: String = e
        .to_string()
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    // These already name their field.
    let named = ["missing field", "unknown field", "duplicate field"]
        .iter()
        .any(|start| text.starts_with(start));
    match field_before(bytes, e.line(), e.column()) {
        Some(field) if !named => format!("field \"{field}\": {text}"),
        _ => text,
    }
}

/// The last object key that starts before the given place (line and column count from 1).
fn field_before(bytes: &[u8], line: usize, column: usize) -> Option<String> {
    let before: usize = bytes
        .split_inclusive(|b| *b == b'\n')
        .take(line.saturating_sub(1))
        .map(<[u8]>::len)
        .sum();
    let end = (before + column).min(bytes.len());
    let mut key = None;
    let mut i = 0;
    while i < end {
        if bytes[i] != b'"' {
            i += 1;
            continue;
        }
        let start = i + 1;
        i = start;
        while i < bytes.len() && bytes[i] != b'"' {
            i += if bytes[i] == b'\\' { 2 } else { 1 };
        }
        let close = i.min(bytes.len());
        i += 1;
        // A string is a key when a colon follows it.
        let next = bytes.iter().skip(i).find(|b| !b.is_ascii_whitespace());
        if next == Some(&b':') {
            key = Some(String::from_utf8_lossy(&bytes[start..close]).into_owned());
        }
    }
    key
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A temporary folder, removed when dropped.
    struct Temp(PathBuf);

    impl Temp {
        fn new(tag: &str) -> Temp {
            let dir =
                std::env::temp_dir().join(format!("lumlith-scene-{tag}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Temp(dir)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_height_of_the_clouds_is_written_only_when_it_is_not_the_usual() {
        let bounds = SceneBox {
            min: [0; 3],
            max: [1; 3],
        };
        let mut scene = SceneFile::for_box("w".to_string(), Dimension::Overworld, bounds);
        let usual = scene.to_text().unwrap();
        assert!(!usual.contains("cloud_height"), "{usual}");
        assert_eq!(scene.path_settings().cloud_height, CLOUD_BASE);
        for (height, written) in [(-64.0, "-64.0"), (256.0, "256"), (2048.0, "2048")] {
            scene.render.cloud_height = height;
            let text = scene.to_text().unwrap();
            let line = format!("\"cloud_height\": {written},");
            assert!(text.contains(&line), "{text}");
            let read = SceneFile::from_text(&text).unwrap();
            assert_eq!(read, scene);
            assert_eq!(read.path_settings().cloud_height, height);
        }
        // "Above" is above the scene's own height.
        (scene.render.cloud_height, scene.camera.eye[1]) = (300.0, 250.0);
        assert!(scene.clouds_shown());
        scene.render.cloud_height = 200.0;
        assert!(!scene.clouds_shown());
        for height in [-64.5, 2048.5, f64::NAN, f64::INFINITY] {
            scene.render.cloud_height = height;
            let error = scene.to_text().unwrap_err().to_string();
            assert!(error.contains("cloud_height must be"), "{error}");
        }
        let text = usual.replace(
            "\"clouds\": true,",
            "\"clouds\": true, \"cloud_height\": 3000,",
        );
        assert!(SceneFile::from_text(&text).is_err());
    }

    #[test]
    fn sunbeams_are_written_only_when_there_are_some() {
        let mut scene = sample();
        let usual = scene.to_text().unwrap();
        assert!(!usual.contains("sunbeams"), "{usual}");
        scene.render.sunbeams = 0.5;
        let text = scene.to_text().unwrap();
        assert!(text.contains("\"sunbeams\": 0.5,"), "{text}");
        assert!(text.contains("\"version\": 2,"), "{text}");
        let read = SceneFile::from_text(&text).unwrap();
        assert_eq!(read.render.sunbeams, 0.5);
        assert_eq!(read.path_settings().sunbeams, 0.5);
        for wrong in [-0.1, 1.5, f32::NAN] {
            scene.render.sunbeams = wrong;
            assert!(scene.to_text().is_err(), "{wrong}");
        }
    }

    #[test]
    fn clouds_above_are_shown_only_when_asked_for() {
        let bounds = SceneBox {
            min: [0; 3],
            max: [1; 3],
        };
        let mut scene = SceneFile::for_box("w".to_string(), Dimension::Overworld, bounds);
        for (height, clouds, above, shown) in [
            (100.0, true, false, true),
            (192.0, true, false, true),
            (192.5, true, false, false),
            (250.0, true, true, true),
            (250.0, false, true, false),
            (100.0, false, true, false),
        ] {
            scene.camera.eye[1] = height;
            (scene.render.clouds, scene.render.clouds_above) = (clouds, above);
            assert_eq!(
                scene.path_settings().clouds,
                shown,
                "{height} {clouds} {above}"
            );
            // Written only where it says something, and read back.
            let text = scene.to_text().unwrap();
            let written = above && height > 192.0;
            assert_eq!(text.contains("clouds_above"), written, "{text}");
            let read = SceneFile::from_text(&text).unwrap();
            assert_eq!(read.path_settings().clouds, shown);
        }
        for height in [100.0, 250.0] {
            scene.camera.eye[1] = height;
            for on in [false, true] {
                scene.set_clouds_shown(on);
                assert_eq!(scene.clouds_shown(), on);
            }
        }
        // The End's glow does not ask for the height.
        let mut end = SceneFile::for_box("w".to_string(), Dimension::End, bounds);
        end.camera.eye[1] = 250.0;
        assert_eq!(end.path_settings().place, Place::End { glow: true });
    }

    #[test]
    fn a_scene_is_lit_as_its_dimension() {
        let bounds = SceneBox {
            min: [0; 3],
            max: [1; 3],
        };
        for (dimension, place) in [
            (Dimension::Overworld, Place::Overworld),
            (Dimension::Nether, Place::NETHER),
            (Dimension::End, Place::End { glow: true }),
        ] {
            let mut scene = SceneFile::for_box(String::new(), dimension, bounds);
            scene.render.clouds = true;
            assert_eq!(scene.path_settings().place, place);
        }
        // Without the clouds' switch the End has no glow.
        let mut end = SceneFile::for_box(String::new(), Dimension::End, bounds);
        end.render.clouds = false;
        assert_eq!(end.path_settings().place, Place::End { glow: false });
    }

    fn new_scene(dimension: Dimension, min: [i32; 3], max: [i32; 3]) -> SceneFile {
        SceneFile::for_box("w".to_string(), dimension, SceneBox { min, max })
    }

    /// The eye of the whole box seen from `pitch` degrees above.
    fn eye_at(scene: &SceneFile, pitch: f64) -> [f64; 3] {
        let mut scene = scene.clone();
        scene.camera.pitch = pitch;
        framing_eye(&scene.camera(), scene.bounds)
    }

    #[test]
    fn a_small_low_box_is_seen_from_35_degrees() {
        let scene = new_scene(Dimension::Overworld, [0, 60, 0], [16, 76, 16]);
        assert_eq!(scene.camera.pitch, 35.0);
        assert_eq!(scene.camera.eye, eye_at(&scene, 35.0));
    }

    #[test]
    fn a_new_box_is_seen_from_below_the_clouds() {
        let scene = new_scene(Dimension::Overworld, [0, 60, 0], [80, 150, 80]);
        let pitch = scene.camera.pitch;
        assert!((15.0..35.0).contains(&pitch) && pitch.fract() == 0.0);
        assert_eq!(scene.camera.eye, eye_at(&scene, pitch));
        assert!(scene.camera.eye[1] <= 190.0);
        assert!(eye_at(&scene, pitch + 1.0)[1] > 190.0, "not the steepest");
        // The whole box is in the image.
        let camera = scene.camera();
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let tan_y = (camera.fov.to_radians() / 2.0).tan();
        let tan_x = tan_y * f64::from(camera.width) / f64::from(camera.height);
        for corner in 0..8 {
            let p = [0, 1, 2].map(|k| {
                let b = scene.bounds;
                f64::from(if corner >> k & 1 == 0 {
                    b.min[k]
                } else {
                    b.max[k]
                })
            });
            let to = [0, 1, 2].map(|k| p[k] - camera.eye[k]);
            let depth = dot(to, camera.forward());
            assert!(depth > 0.0);
            assert!(dot(to, camera.right()).abs() < depth * tan_x);
            assert!(dot(to, camera.up()).abs() < depth * tan_y);
        }
    }

    #[test]
    fn where_no_angle_is_below_the_clouds_it_stays_35_degrees() {
        for (min, max) in [
            ([0, 60, 0], [1000, 150, 1000]),
            ([0, 250, 0], [16, 266, 16]),
        ] {
            let scene = new_scene(Dimension::Overworld, min, max);
            assert!(eye_at(&scene, 15.0)[1] > 190.0);
            assert_eq!(scene.camera.pitch, 35.0);
            assert_eq!(scene.camera.eye, eye_at(&scene, 35.0));
        }
    }

    #[test]
    fn the_other_dimensions_are_seen_from_35_degrees() {
        for dimension in [Dimension::Nether, Dimension::End] {
            let scene = new_scene(dimension, [0, 60, 0], [80, 150, 80]);
            assert_eq!(scene.camera.pitch, 35.0);
            assert_eq!(scene.camera.eye, eye_at(&scene, 35.0));
        }
    }

    #[test]
    fn blur_a_full_sphere_and_views_go_round() {
        let mut scene = sample();
        let plain = scene.to_text().unwrap();
        for word in ["blur", "sharp_at", "picture", "views", "\"version\": 2"] {
            assert!(!plain.contains(word), "{word}");
        }
        scene.version = 2;
        scene.camera.blur = 0.4;
        scene.camera.sharp_at = Some([1.0, 2.5, -3.0]);
        scene.camera.lens = Lens::Panorama;
        scene.image.height = 640;
        scene.views.push(SceneView {
            name: "Gate".to_string(),
            position: [4.0, 5.0, 6.0],
            yaw: 90.0,
            pitch: 10.0,
            field_of_view: 70.0,
            sharp_at: None,
        });
        let text = scene.to_text().unwrap();
        assert!(text.contains("\"picture\": \"360\"") && text.contains("\"version\": 2"));
        assert_eq!(SceneFile::from_text(&text).unwrap(), scene);
        let camera = scene.camera();
        assert!(camera.panorama && camera.blur == 0.4);
        let view = scene.view_scene(0).unwrap();
        assert_eq!(view.camera.eye, [4.0, 5.0, 6.0]);
        assert_eq!(
            (view.camera.lens, view.camera.sharp_at),
            (Lens::Panorama, None)
        );
        scene.camera.lens = Lens::Orthographic { height: 3.0 };
        let lens = scene.view_scene(0).unwrap().camera.lens;
        assert!(matches!(lens, Lens::Perspective { fov, .. } if fov == 70.0));
        assert!(scene.view_scene(1).is_none());
    }

    #[test]
    fn the_look_fancy_is_version_2_and_keeps_the_brightness_in_stops() {
        let mut scene = sample();
        scene.render.mode = SceneMode::Fancy;
        scene.render.exposure = 1.5;
        let text = scene.to_text().unwrap();
        assert!(text.contains("\"mode\": \"fancy\"") && text.contains("\"version\": 2"));
        let read = SceneFile::from_text(&text).unwrap();
        assert_eq!(read.render, scene.render);
        assert!(matches!(read.mode(), Mode::Fancy(_, brightness) if brightness == 0.75));
    }

    #[test]
    fn what_a_lens_and_a_view_cannot_be() {
        let refused = |change: fn(&mut SceneFile)| {
            let mut scene = sample();
            change(&mut scene);
            scene.validate().unwrap_err().to_string()
        };
        assert!(refused(|s| s.camera.blur = 1.5).contains("blur"));
        assert!(refused(|s| s.camera.lens = Lens::Panorama).contains("twice as wide"));
        fn view(name: &str) -> SceneView {
            SceneView {
                name: name.to_string(),
                position: [0.0; 3],
                yaw: 0.0,
                pitch: 0.0,
                field_of_view: 60.0,
                sharp_at: None,
            }
        }
        assert!(refused(|s| s.views = vec![view("a"); 101]).contains("100"));
        assert!(refused(|s| s.views = vec![view("")]).contains("name"));
        assert!(refused(|s| s.views = vec![view(&"a".repeat(61))]).contains("name"));
    }

    fn sample() -> SceneFile {
        SceneFile {
            version: 1,
            world: "big-town".to_string(),
            dimension: Dimension::Overworld,
            bounds: SceneBox {
                min: [-128, -64, -128],
                max: [240, -16, 352],
            },
            camera: SceneCamera {
                eye: [33.6, -55.98, 208.5],
                yaw: 179.5,
                pitch: 60.75,
                lens: Lens::Perspective {
                    fov: 104.0,
                    axis: Axis::Vertical,
                },
                blur: 0.0,
                sharp_at: None,
            },
            image: SceneImage {
                width: 1280,
                height: 618,
                bits: 8,
            },
            render: SceneRender {
                mode: SceneMode::Path,
                samples: 64,
                seed: 0,
                depth: 5,
                sun: Sun::Time(6000.0),
                exposure: 0.0,
                tone: Tone::Shoulder,
                aimed_rays: true,
                fog: 0.0,
                sunbeams: 0.0,
                clouds: true,
                clouds_above: false,
                cloud_height: CLOUD_BASE,
            },
            biome: None,
            views: Vec::new(),
        }
    }

    const SAMPLE_TEXT: &str = r#"{
  "format": "lumlith-scene",
  "version": 1,
  "world": "big-town",
  "dimension": "overworld",
  "box": {
    "min": [
      -128,
      -64,
      -128
    ],
    "max": [
      240,
      -16,
      352
    ]
  },
  "camera": {
    "position": [
      33.6,
      -55.98,
      208.5
    ],
    "yaw": 179.5,
    "pitch": 60.75,
    "field_of_view": 104.0
  },
  "time": 6000,
  "clouds": true,
  "brightness": 0.0,
  "fog": 0,
  "output": {
    "resolution": [
      1280,
      618
    ],
    "samples": 64
  }
}
"#;

    #[test]
    fn text_of_a_file() {
        assert_eq!(sample().to_text().unwrap(), SAMPLE_TEXT);
        assert_eq!(SceneFile::from_text(SAMPLE_TEXT).unwrap(), sample());
    }

    #[test]
    fn advanced_holds_only_what_differs() {
        let mut scene = sample();
        scene.render.seed = 3;
        scene.render.sun = Sun::Angles {
            azimuth: 315.0,
            altitude: 55.0,
        };
        scene.camera.lens = Lens::Orthographic { height: 40.0 };
        let text = scene.to_text().unwrap();
        let written: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            written["advanced"],
            serde_json::json!({
                "seed": 3,
                "sun": { "azimuth": 315.0, "altitude": 55.0 },
                "orthographic_height": 40.0
            })
        );
        assert!(written.get("time").is_none());
        assert!(written["camera"].get("field_of_view").is_none());
        assert_eq!(SceneFile::from_text(&text).unwrap(), scene);
    }

    #[test]
    fn numbers_without_a_fraction_may_be_written_either_way() {
        let text = SAMPLE_TEXT
            .replace("\"time\": 6000", "\"time\": 6000.0")
            .replace("\"fog\": 0", "\"fog\": 0.0")
            .replace("\"brightness\": 0.0", "\"brightness\": 0")
            .replace("104.0", "104");
        assert_eq!(SceneFile::from_text(&text).unwrap(), sample());
    }

    #[test]
    fn a_new_scene_has_no_fog() {
        let bounds = SceneBox {
            min: [0, 0, 0],
            max: [16, 16, 16],
        };
        for dimension in [Dimension::Overworld, Dimension::Nether, Dimension::End] {
            let scene = SceneFile::for_box("w".to_string(), dimension, bounds);
            assert_eq!(scene.render.fog, 0.0, "{dimension:?}");
        }
    }

    #[test]
    fn fog_is_kept_and_refused_below_zero() {
        let mut scene = sample();
        scene.render.fog = 300.0;
        let text = scene.to_text().unwrap();
        assert!(text.contains("\"fog\": 300,"), "{text}");
        assert_eq!(SceneFile::from_text(&text).unwrap(), scene);
        assert_eq!(scene.path_settings().fog, 300.0);
        scene.render.fog = -1.0;
        assert!(scene.to_text().is_err());
    }

    #[test]
    fn the_look_vibrant_is_version_2_and_path_traced() {
        let mut scene = sample();
        scene.render.mode = SceneMode::Vibrant;
        let text = scene.to_text().unwrap();
        assert!(text.contains("\"mode\": \"vibrant\"") && text.contains("\"version\": 2"));
        let read = SceneFile::from_text(&text).unwrap();
        assert_eq!(read.render, scene.render);
        assert!(matches!(read.mode(), Mode::Path(path) if path.vibrant));
        scene.render.mode = SceneMode::Path;
        assert!(!scene.path_settings().vibrant);
    }

    #[test]
    fn only_the_look_preview_needs_version_2() {
        let mut scene = sample();
        assert_eq!(scene.to_text().unwrap(), SAMPLE_TEXT);
        scene.render.mode = SceneMode::Preview;
        let text = scene.to_text().unwrap();
        assert!(text.contains("\"version\": 2,"), "{text}");
        assert!(text.contains("\"mode\": \"preview\""), "{text}");
        let mut read = SceneFile::from_text(&text).unwrap();
        assert_eq!(read.version, 2);
        assert!(matches!(read.mode(), Mode::Preview(_)));
        assert_eq!(read.to_text().unwrap(), text);
        // Back to the path look, it is the old file again.
        read.render.mode = SceneMode::Path;
        assert_eq!(read.to_text().unwrap(), SAMPLE_TEXT);
    }

    #[test]
    fn save_then_load_gives_an_equal_value() {
        let tmp = Temp::new("round");
        let mut awkward = sample();
        awkward.camera.eye = [0.1, 1.0 / 3.0, -55.980_000_000_000_03];
        awkward.camera.yaw = 179.500_000_000_000_03;
        awkward.camera.pitch = -0.0;
        awkward.render.seed = u64::MAX;
        awkward.render.sun = Sun::Time(5_999.999_999_999_999);
        awkward.render.exposure = 0.333_333_3;
        awkward.render.fog = 0.1;
        let mut zeros = sample();
        zeros.render.sun = Sun::Time(-0.0);
        (zeros.render.fog, zeros.render.exposure) = (-0.0, -0.0);
        let mut other = sample();
        other.dimension = Dimension::Nether;
        other.camera.lens = Lens::Orthographic { height: 120.0 };
        other.image.bits = 16;
        other.render.mode = SceneMode::Albedo;
        other.render.sun = Sun::Angles {
            azimuth: 315.0,
            altitude: 55.0,
        };
        other.render.tone = Tone::None;
        other.render.aimed_rays = false;
        other.render.clouds = false;
        other.biome = Some("swampland".to_string());
        let mut wide = sample();
        wide.dimension = Dimension::End;
        wide.camera.lens = Lens::Perspective {
            fov: 120.0,
            axis: Axis::Horizontal,
        };
        for (i, scene) in [sample(), awkward, zeros, other, wide].iter().enumerate() {
            let path = tmp.0.join("new").join(format!("{i}.json"));
            scene.save(&path).unwrap();
            let read = SceneFile::load(&path).unwrap();
            assert_eq!(&read, scene);
            // Equal bits, also of a zero's sign.
            assert_eq!(format!("{read:?}"), format!("{scene:?}"));
        }
    }

    /// The error of loading `text`, without the file path it must start with.
    fn load_error(tmp: &Temp, text: &str) -> String {
        let path = tmp.0.join("s.json");
        fs::write(&path, text).unwrap();
        let error = SceneFile::load(&path).unwrap_err().to_string();
        assert!(!error.contains('\n') && !error.contains("--"), "{error}");
        let start = format!("{}: ", path.display());
        error.strip_prefix(&start).expect(&error).to_string()
    }

    fn edited(from: &str, to: &str) -> String {
        assert!(SAMPLE_TEXT.contains(from), "{from}");
        SAMPLE_TEXT.replacen(from, to, 1)
    }

    #[test]
    fn file_that_cannot_be_read() {
        let path = Temp::new("nofile").0.join("no.json");
        let error = SceneFile::load(&path).unwrap_err().to_string();
        let start = format!("{}: cannot read the file: ", path.display());
        assert!(error.starts_with(&start), "{error}");
    }

    #[test]
    fn broken_json() {
        let tmp = Temp::new("cut");
        let error = load_error(&tmp, "{\n  \"format\": \"lumlith-scene\",\n");
        assert!(error.starts_with("cannot read the JSON: "), "{error}");
        assert!(error.contains("line 3"), "{error}");
    }

    #[test]
    fn no_format() {
        let tmp = Temp::new("noformat");
        for text in [
            edited("  \"format\": \"lumlith-scene\",\n", ""),
            edited("lumlith-scene", "other"),
            "[1]".to_string(),
        ] {
            assert_eq!(load_error(&tmp, &text), "not a Lumlith scene file");
        }
    }

    #[test]
    fn newer_or_odd_version() {
        let tmp = Temp::new("newer");
        let text = edited("\"version\": 1", "\"version\": 3, \"new\": 0");
        assert_eq!(
            load_error(&tmp, &text),
            "scene file version 3 is newer than version 2, the newest this program reads"
        );
        let text = edited("\"version\": 1", "\"version\": \"1\"");
        assert_eq!(load_error(&tmp, &text), "version must be 1 or 2, not \"1\"");
        let text = edited("  \"version\": 1,\n", "");
        assert_eq!(load_error(&tmp, &text), "missing field `version`");
    }

    #[test]
    fn wrong_or_missing_field() {
        let tmp = Temp::new("field");
        for (from, to, start) in [
            (
                "\"samples\": 64",
                "\"samples\": \"8\"",
                "field \"samples\": invalid type: string \"8\", expected u32 at line 37 column ",
            ),
            (
                "-55.98,",
                "\"a\",",
                "field \"position\": invalid type: string \"a\", expected f64 at line 21 column ",
            ),
            (
                "\"overworld\"",
                "\"moon\"",
                "field \"dimension\": unknown variant `moon`",
            ),
            (
                "  \"clouds\": true,\n",
                "",
                "missing field `clouds` at line ",
            ),
            (
                "\"yaw\"",
                "\"yawn\"",
                "unknown field `yawn`, expected one of ",
            ),
            (
                "\"samples\": 64\n  }",
                "\"samples\": 64\n  },\n  \"advanced\": { \"mode\": \"pathh\" }",
                "field \"mode\": unknown variant `pathh`",
            ),
        ] {
            let error = load_error(&tmp, &edited(from, to));
            assert!(error.starts_with(start), "{error}");
            assert!(error.contains(" column "), "{error}");
        }
        for (from, to, expected) in [
            ("  \"time\": 6000,\n", "", "missing field `time`"),
            (
                ",\n    \"field_of_view\": 104.0",
                "",
                "missing field `field_of_view`",
            ),
            (
                "\"samples\": 64\n  }",
                "\"samples\": 64\n  },\n  \"advanced\": { \"sun\": { \"azimuth\": 1, \"altitude\": 2 } }",
                "time and advanced.sun cannot both be given",
            ),
        ] {
            assert_eq!(load_error(&tmp, &edited(from, to)), expected);
        }
    }

    #[test]
    fn value_that_cannot_be() {
        let tmp = Temp::new("value");
        for (from, to, expected) in [
            (
                "\"samples\": 64",
                "\"samples\": 0",
                "output.samples must be at least 1",
            ),
            (
                "\"samples\": 64\n  }",
                "\"samples\": 64\n  },\n  \"advanced\": { \"bits\": 12 }",
                "advanced.bits must be 8 or 16, not 12",
            ),
            (
                "\"field_of_view\": 104.0",
                "\"field_of_view\": 190.0",
                "camera: the field of view must be between 0 and 180 degrees",
            ),
            (
                "\"brightness\": 0.0",
                "\"brightness\": 1e39",
                "field \"brightness\": number out of range at line 30 column 20",
            ),
        ] {
            assert_eq!(load_error(&tmp, &edited(from, to)), expected);
        }
        let error = load_error(&tmp, &edited("240,", "-200,"));
        assert!(error.starts_with("box: "), "{error}");
    }

    #[test]
    fn byte_order_mark_is_skipped() {
        let tmp = Temp::new("mark");
        let path = tmp.0.join("s.json");
        fs::write(&path, format!("\u{feff}{SAMPLE_TEXT}")).unwrap();
        assert_eq!(SceneFile::load(&path).unwrap(), sample());
        // Lines and columns are those of the text without the mark, as an editor shows them.
        for text in [
            "{\"format\": \"lumlith-scene\", \"version\": 1, \"x\": 0}".to_string(),
            edited("\"samples\": 64", "\"samples\": \"8\""),
        ] {
            assert_eq!(
                load_error(&tmp, &format!("\u{feff}{text}")),
                load_error(&tmp, &text)
            );
        }
    }

    #[test]
    fn a_box_is_framed_whole() {
        for (min, max) in [
            ([0, 0, 0], [16, 16, 16]),
            ([-1024, 63, -1024], [1024, 64, 1024]),
            ([0, -64, 0], [16, 320, 16]),
            ([29_000_000, 0, -29_000_000], [29_000_064, 128, -28_999_968]),
        ] {
            let bounds = SceneBox { min, max };
            let mut scene = SceneFile::for_box("w".to_string(), Dimension::Nether, bounds);
            assert_eq!(scene.render.samples, 1024);
            // The same for a tall image, framed anew.
            let [width, height] = [600, 1600];
            (scene.image.width, scene.image.height) = (width, height);
            scene.frame_box();
            scene.validate().unwrap();
            let text = scene.to_text().unwrap();
            assert_eq!(SceneFile::from_text(&text).unwrap(), scene);

            let camera = scene.camera();
            let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
            let tan_y = 25.0_f64.to_radians().tan();
            let tan_x = tan_y * f64::from(width) / f64::from(height);
            // The farthest from the middle of the image, 1 being its edge.
            let mut reach = 0.0_f64;
            for corner in 0..8 {
                let p = [0, 1, 2]
                    .map(|k| f64::from(if corner >> k & 1 == 0 { min[k] } else { max[k] }));
                let to = [0, 1, 2].map(|k| p[k] - camera.eye[k]);
                let depth = dot(to, camera.forward());
                assert!(depth > 0.0);
                let x = dot(to, camera.right()) / (depth * tan_x);
                let y = dot(to, camera.up()) / (depth * tan_y);
                reach = reach.max(x.abs()).max(y.abs());
                // The camera's ray through that pixel goes to the corner.
                let half = [width, height].map(|n| f64::from(n) / 2.0);
                let ray = camera.ray((x + 1.0) * half[0], (1.0 - y) * half[1]);
                let length = dot(to, to).sqrt();
                assert!((0..3).all(|k| (ray[k] - to[k] / length).abs() < 1e-6));
            }
            // A margin of 5% on each side leaves 90% of the image.
            assert!((reach - 0.9).abs() < 1e-6, "{min:?} {max:?}: {reach}");
        }
    }

    #[test]
    fn invalid_value_writes_no_file() {
        let tmp = Temp::new("nowrite");
        let path = tmp.0.join("s.json");
        let mut scene = sample();
        scene.render.sun = Sun::Time(f64::NAN);
        let error = scene.save(&path).unwrap_err().to_string();
        assert_eq!(
            error,
            format!("{}: time must be a finite number", path.display())
        );
        assert_eq!(fs::read_dir(&tmp.0).unwrap().count(), 0);
    }
}
