//! Drawing: the next tile's quick picture, step of refining or batch of samples, and far tiles from
//! their parts.

use std::collections::HashSet;

use map::{TILE_PIXELS, TileKey};

use super::{FIRST_SAMPLES, IsoTiles, Need, SUM_BYTES, State, iso_tile_seed};
use crate::Error;

/// The first picture of a tile, one ray per pixel.
fn draw_quick(
    image: &mut gpu::ViewImage,
    scene: &gpu::RegionScene,
    camera: &gpu::CameraParams,
    light: &trace::PathSettings,
    flat: bool,
) -> Result<(), String> {
    if flat {
        image.draw_flat(scene, camera)?;
    } else {
        image.draw_quick(scene, camera, light)?;
    }
    // Many tiles keep their images; their memory is counted without these.
    image.release_quick();
    Ok(())
}

impl IsoTiles {
    /// The tile to draw next: the first of the earliest phase that has all its regions. No tile
    /// is sampled or refined while another one lacks its first picture.
    pub(super) fn pick(&self, needs: &[Need]) -> Option<usize> {
        let open = |n: &Need| self.is_open(n.key);
        let phase_now = |n: &Need| match self.entries.get(&n.key) {
            Some(e) if e.state == State::Waiting => 0,
            Some(e) if e.samples < FIRST_SAMPLES.min(self.samples()) => 1,
            _ => 2,
        };
        let waiting = needs.iter().any(|n| open(n) && phase_now(n) == 0);
        let room = self.room_for_sums();
        needs
            .iter()
            .enumerate()
            .filter(|(_, n)| open(n) && (phase_now(n) == 0) == waiting)
            .filter(|(_, n)| {
                let started = self
                    .entries
                    .get(&n.key)
                    .is_some_and(|e| e.session.is_some());
                waiting || started || room || self.samples() == 0
            })
            .filter(|(_, n)| n.all.iter().all(|&r| self.scene.holds(r)))
            .min_by_key(|(i, n)| (phase_now(n), *i))
            .map(|(i, _)| i)
    }

    /// True when the sums of one more tile may be started: within the tiles' share of the
    /// budget, and in any case when none are there.
    pub(super) fn room_for_sums(&self) -> bool {
        self.tile_bytes() + SUM_BYTES <= self.scene.limits.tiles
            || self.entries.values().all(|e| e.session.is_none())
    }

    /// The first picture of a tile, one step of refining it, or one batch of its samples.
    pub(super) fn draw(&mut self, need: &Need, stale: &mut HashSet<TileKey>) -> Result<(), Error> {
        let key = need.key;
        // Rays see the tile's regions only, counted from a corner of their own, and start at
        // their highest block: the tile is the same whatever else is loaded.
        let origin = [
            need.all.iter().map(|r| r.x).min().unwrap_or(0),
            need.all.iter().map(|r| r.z).min().unwrap_or(0),
        ];
        let shown: Vec<[i32; 2]> = need.all.iter().map(|r| [r.x, r.z]).collect();
        self.scene.scene.show(origin, &shown);
        let top = need
            .view
            .iter()
            .filter_map(|r| self.scene.known.get(r))
            .map(|k| k.top)
            .max()
            .unwrap_or(self.heights.0);
        let camera = self.plane.tile_camera(key, f64::from(top));
        let camera = gpu::CameraParams::on_plane(&camera, self.scene.scene.corner(), top)
            .map_err(Error::Other)?;
        let (light, samples, rays) = (self.light(), self.samples(), self.rays);
        let flat = self.flat;
        let scene = &self.scene.scene;
        let Some(e) = self.entries.get_mut(&key) else {
            return Ok(());
        };
        if e.state == State::Waiting {
            let side = TILE_PIXELS as u32;
            let mut image = gpu::ViewImage::new(scene, [side; 2]).map_err(Error::Other)?;
            draw_quick(&mut image, scene, &camera, &light, flat).map_err(Error::Other)?;
            e.image = Some(image);
            e.state = if samples == 0 && rays <= 1 {
                State::Finished
            } else {
                State::Shown
            };
            e.changed = true;
            self.stats.quick += 1;
        } else if samples == 0 {
            let image = match &mut e.image {
                Some(image) => image,
                // A part of a far tile gave its image up: it needs a picture again at once.
                none => {
                    let side = TILE_PIXELS as u32;
                    let mut image = gpu::ViewImage::new(scene, [side; 2]).map_err(Error::Other)?;
                    draw_quick(&mut image, scene, &camera, &light, flat).map_err(Error::Other)?;
                    none.insert(image)
                }
            };
            let step = if flat {
                image.refine_flat(scene, &camera, rays)
            } else {
                image.refine_quick(scene, &camera, &light, rays)
            };
            let step = step.map_err(Error::Other)?;
            if step.rays >= rays {
                image.release_quick();
                e.state = State::Finished;
            }
            e.changed |= step.shown;
        } else {
            let session = match &mut e.session {
                Some(session) => session,
                none => {
                    let session = gpu::PathSession::new(scene, &camera, &light, iso_tile_seed(key))
                        .map_err(Error::Other)?;
                    none.insert(session)
                }
            };
            // Regions that came since, or the lamp lists of `show`, may have moved the buffers.
            session.rebind(scene);
            let until = if e.samples < FIRST_SAMPLES {
                FIRST_SAMPLES.min(samples)
            } else {
                samples
            };
            session
                .add_timed(gpu::WINDOW_TARGET_SECONDS, until)
                .map_err(Error::Other)?;
            e.samples = session.samples();
            stale.insert(key);
            self.stats.batches += 1;
        }
        self.account();
        Ok(())
    }

    /// Draws the sums of a sampled tile into its image, and ends them when they are full. A
    /// part of a far tile that gave up its image gets one again only for its last picture.
    pub(super) fn show_samples(&mut self, key: TileKey) -> Result<(), Error> {
        let samples = self.samples();
        let scene = &self.scene.scene;
        let Some(e) = self.entries.get_mut(&key) else {
            return Ok(());
        };
        let Some(session) = &e.session else {
            return Ok(());
        };
        let full = session.samples() >= samples;
        if e.image.is_none() && full {
            let side = TILE_PIXELS as u32;
            e.image = Some(gpu::ViewImage::new(scene, [side; 2]).map_err(Error::Other)?);
        }
        if let Some(image) = &mut e.image {
            image.draw_path(session).map_err(Error::Other)?;
            e.changed = true;
        }
        if full {
            e.state = State::Finished;
            e.session = None;
        }
        Ok(())
    }

    /// Takes what the parts of a far tile have new into its picture.
    pub(super) fn compose(&mut self, key: TileKey, wanted: &[TileKey]) -> Result<(), Error> {
        let Some(children) = crate::iso_far::children(key) else {
            return Ok(());
        };
        let Some(e) = self.entries.get(&key) else {
            return Ok(());
        };
        if !e.state.is_open() {
            return Ok(());
        }
        let (mut seen, mut empty, mut samples) = (e.seen, e.part_empty, e.part_samples);
        let mut read = Vec::new();
        for (i, &child) in children.iter().enumerate() {
            let Some(c) = self.entries.get(&child) else {
                continue;
            };
            if c.state == State::TooLarge {
                self.mark(key, State::TooLarge);
                return Ok(());
            }
            // A part is taken when it first has a picture, and when it is final.
            if c.state.level() <= seen[i] {
                continue;
            }
            seen[i] = c.state.level();
            empty[i] = c.state == State::Empty;
            samples[i] = c.samples;
            if let Some(image) = &c.image {
                read.push((i, image.read().map_err(Error::Other)?));
            }
            // A part nobody else wants has done its work, for now or for good.
            if !wanted.contains(&child) {
                if seen[i] == 2 {
                    self.entries.remove(&child);
                } else if let Some(c) = self.entries.get_mut(&child) {
                    c.image = None;
                }
            }
        }
        let sky = self.sky();
        let scene = &self.scene.scene;
        let Some(e) = self.entries.get_mut(&key) else {
            return Ok(());
        };
        if seen == e.seen {
            return Ok(());
        }
        (e.seen, e.part_empty, e.part_samples) = (seen, empty, samples);
        e.rgba.resize(TILE_PIXELS * TILE_PIXELS * 4, 0);
        for (at, child) in read {
            crate::iso_far::shrink_into(&mut e.rgba, at, &child);
        }
        if seen.contains(&0) {
            return Ok(());
        }
        e.changed = true;
        if empty == [true; 4] {
            e.state = State::Empty;
            return Ok(());
        }
        for (at, _) in empty.iter().enumerate().filter(|p| *p.1) {
            crate::iso_far::fill_quarter(&mut e.rgba, at, sky);
        }
        if e.image.is_none() {
            let side = TILE_PIXELS as u32;
            e.image = Some(gpu::ViewImage::new(scene, [side; 2]).map_err(Error::Other)?);
        }
        if let Some(image) = &mut e.image {
            image.write(&e.rgba).map_err(Error::Other)?;
        }
        e.samples = samples.into_iter().min().unwrap_or(0);
        e.state = State::Shown;
        if seen == [2; 4] {
            e.state = State::Finished;
            e.rgba = Vec::new();
        }
        Ok(())
    }
}
