//! Drawing: the next tile's quick picture, step of refining or batch of samples, and far tiles from
//! their parts.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use map::{TILE_PIXELS, TileKey};
use world::RegionPos;

use super::{
    CLEAN_AGAIN, FIRST_SAMPLES, GIVEN_BACK, IsoTiles, Need, ROUNDS, SUM_BYTES, State, iso_tile_seed,
};
use crate::Error;

/// The scene id of the cover of hidden bricks, as `IsoLibrary` makes them.
pub(super) const COVER: u16 = 1;
/// The least time between two drafts of one tile.
const DRAFT_AGAIN: Duration = Duration::from_millis(150);

/// The side of the sampled picture of a tile with `margin` pixels around it.
fn session_side(margin: u32) -> u32 {
    TILE_PIXELS as u32 + 2 * margin
}

/// The first picture of a tile, one ray per pixel.
fn draw_quick(
    image: &mut gpu::ViewImage,
    scene: &gpu::RegionScene,
    camera: &gpu::CameraParams,
    light: &trace::PathSettings,
    flat: bool,
    painter: Option<&gpu::FancyPainter>,
) -> Result<(), String> {
    if flat {
        image.draw_flat(scene, camera)?;
    } else if let Some(painter) = painter {
        image.draw_fancy(scene, painter, camera, light, &IsoTiles::look())?;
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
            // A picture with all its rays waits for the levels that are still to come.
            .filter(|(_, n)| {
                let entry = self.entries.get(&n.key);
                entry.is_none_or(|e| !e.waits || e.lit != self.lit_of(n))
            })
            .filter(|(_, n)| n.all.iter().all(|&r| self.scene.holds(r)))
            .min_by_key(|(i, n)| (phase_now(n), *i))
            .map(|(i, _)| i)
    }

    /// The regions of the tile whose light levels are on the card; 0 in other light.
    fn lit_of(&self, need: &Need) -> usize {
        let lit = need.all.iter().filter(|&&r| self.scene.lit(r));
        if self.fancy() { lit.count() } else { 0 }
    }

    /// True when the sums of one more tile may be started: within the tiles' share of the
    /// budget, and in any case when none are there.
    pub(super) fn room_for_sums(&self) -> bool {
        self.tile_bytes() + SUM_BYTES <= self.scene.limits.tiles
            || self.entries.values().all(|e| e.session.is_none())
    }

    /// Lets rays meet the regions of `shown` only and gives the camera of the tile of `need`.
    /// For a draft, `missing` has the regions the rays are told are not there yet.
    fn aim(
        &mut self,
        need: &Need,
        shown: &[RegionPos],
        missing: Option<&[RegionPos]>,
        margin: u32,
    ) -> Result<gpu::CameraParams, Error> {
        // Rays see the tile's regions only, counted from a corner of their own, and start at
        // their highest block: the tile is the same whatever else is loaded.
        let origin = [
            need.all.iter().map(|r| r.x).min().unwrap_or(0),
            need.all.iter().map(|r| r.z).min().unwrap_or(0),
        ];
        let places = |of: &[RegionPos]| of.iter().map(|r| [r.x, r.z]).collect::<Vec<_>>();
        match missing {
            Some(missing) => {
                let missing = places(missing);
                self.scene
                    .scene
                    .show_draft(origin, &places(shown), &missing);
            }
            None => self.scene.scene.show(origin, &places(shown)),
        }
        let top = need
            .view
            .iter()
            .filter(|r| !missing.is_some_and(|m| m.contains(r)))
            .filter_map(|r| self.scene.known.get(r))
            .map(|k| k.top)
            .max()
            .unwrap_or(self.heights.0)
            .min(self.roof());
        let ceiling = self.ceiling.map(|c| (c, COVER));
        self.scene.scene.set_ceiling(ceiling);
        let camera = self.plane.padded_camera(need.key, f64::from(top), margin);
        gpu::CameraParams::on_plane(&camera, self.scene.scene.corner(), top).map_err(Error::Other)
    }

    /// Draws the waiting tiles of `needs` that have more of the regions that show in them than
    /// at their last draft, most urgent first, until `deadline`; true when one was drawn.
    pub(super) fn draft(&mut self, needs: &[Need], deadline: Instant) -> Result<bool, Error> {
        let mut drawn = false;
        // Under a ceiling a tile is taken only when it is whole.
        if self.ceiling.is_some() {
            return Ok(drawn);
        }
        for need in needs {
            if Instant::now() >= deadline {
                break;
            }
            let Some(e) = self.entries.get(&need.key) else {
                continue;
            };
            if e.quiet
                || e.state != State::Waiting
                || e.drafted_at.is_some_and(|t| t.elapsed() < DRAFT_AGAIN)
            {
                continue;
            }
            let (held, lacking): (Vec<RegionPos>, Vec<RegionPos>) =
                need.all.iter().partition(|&&r| self.scene.holds(r));
            // With all of them it gets its picture instead. Only regions that show are worth
            // another draft: the others change no more than a shadow.
            let showing = need.view.iter().filter(|r| held.contains(r)).count();
            if lacking.is_empty() || showing <= e.drafted {
                continue;
            }
            let missing: Vec<RegionPos> = lacking
                .into_iter()
                .filter(|r| need.view.contains(r))
                .collect();
            let camera = self.aim(need, &held, Some(&missing), 0)?;
            let (light, flat) = (self.light(), self.flat);
            let painter = self.painter()?;
            let scene = &self.scene.scene;
            let Some(e) = self.entries.get_mut(&need.key) else {
                continue;
            };
            let image = match &mut e.image {
                Some(image) => image,
                none => {
                    let side = TILE_PIXELS as u32;
                    none.insert(gpu::ViewImage::new(scene, [side; 2]).map_err(Error::Other)?)
                }
            };
            draw_quick(image, scene, &camera, &light, flat, painter.as_ref())
                .map_err(Error::Other)?;
            e.drafts += 1;
            e.drafted = showing;
            e.drafted_at = Some(Instant::now());
            e.changed = true;
            drawn = true;
        }
        self.account();
        Ok(drawn)
    }

    /// The first picture of a tile, one step of refining it, or one batch of its samples.
    pub(super) fn draw(&mut self, need: &Need, stale: &mut HashSet<TileKey>) -> Result<(), Error> {
        let key = need.key;
        let (light, samples, rays) = (self.light(), self.samples(), self.rays());
        let flat = self.flat;
        let waiting = |e: &super::Entry| e.state == State::Waiting;
        // Samples to be filtered are taken with a margin around the tile.
        let sampling = samples > 0 && self.entries.get(&key).is_some_and(|e| !waiting(e));
        let filtered = sampling && self.clean;
        let margin = if filtered { self.margin() } else { 0 };
        let mut camera = self.aim(need, &need.all, None, margin)?;
        let mut seed = iso_tile_seed(key);
        if filtered {
            // The noise follows the place on the plane, and is the same in a neighbour's margin.
            let at = |k: i32| {
                k.wrapping_mul(TILE_PIXELS as i32)
                    .wrapping_sub(margin as i32)
            };
            camera = camera.placed_at([at(key.x), at(key.z)]);
            seed = iso_tile_seed(TileKey { x: 0, z: 0, ..key });
        }
        let lit = self.lit_of(need);
        let whole = !self.fancy() || lit == need.all.len();
        let painter = self.painter()?;
        let painter = painter.as_ref();
        // Under a ceiling and with samples the last picture does not stay as it is, and the
        // game's own light has no shadows.
        let rough = samples == 0
            && !flat
            && painter.is_none()
            && self.ceiling.is_none()
            && need.all.iter().any(|&r| !self.scene.complete_at(r));
        let scene = &self.scene.scene;
        let Some(e) = self.entries.get_mut(&key) else {
            return Ok(());
        };
        e.rough |= rough;
        if e.state == State::Waiting {
            // The picture takes the draft's texture, if there was one.
            let mut image = match e.image.take() {
                Some(image) => image,
                None => {
                    let side = TILE_PIXELS as u32;
                    gpu::ViewImage::new(scene, [side; 2]).map_err(Error::Other)?
                }
            };
            draw_quick(&mut image, scene, &camera, &light, flat, painter).map_err(Error::Other)?;
            e.image = Some(image);
            (e.lit, e.waits) = (lit, false);
            e.state = if samples == 0 && rays <= 1 && whole {
                State::Finished
            } else {
                State::Shown
            };
            e.changed = true;
            self.stats.quick += 1;
        } else if samples == 0 {
            let image = match &mut e.image {
                Some(image) => {
                    // Levels came since: the sum starts anew, the picture stays meanwhile.
                    if e.lit != lit {
                        image.restart_refine();
                        // What was drawn for the old levels is not what a finished tile takes.
                        e.spent = Duration::ZERO;
                    }
                    image
                }
                // A part of a far tile gave its image up: it needs a picture again at once.
                none => {
                    let side = TILE_PIXELS as u32;
                    let mut image = gpu::ViewImage::new(scene, [side; 2]).map_err(Error::Other)?;
                    draw_quick(&mut image, scene, &camera, &light, flat, painter)
                        .map_err(Error::Other)?;
                    none.insert(image)
                }
            };
            e.lit = lit;
            let step = if flat {
                image.refine_flat(scene, &camera, rays)
            } else if let Some(painter) = painter {
                let look = IsoTiles::look();
                image.refine_fancy(scene, painter, &camera, &light, &look, rays)
            } else {
                image.refine_quick(scene, &camera, &light, rays)
            };
            let step = step.map_err(Error::Other)?;
            e.waits = step.rays >= rays && !whole;
            if step.rays >= rays && whole {
                image.release_quick();
                e.state = State::Finished;
            }
            e.changed |= step.shown;
        } else {
            let session = match &mut e.session {
                Some(session) => session,
                none => {
                    let session = gpu::PathSession::new(scene, &camera, &light, seed)
                        .map_err(Error::Other)?;
                    none.insert(session)
                }
            };
            // Regions that came since, or the lamp lists of `show`, may have moved the buffers.
            session.rebind(scene).map_err(Error::Other)?;
            let until = if e.samples < FIRST_SAMPLES {
                FIRST_SAMPLES.min(samples)
            } else {
                samples
            };
            session
                .add_timed(gpu::WINDOW_TARGET_SECONDS, until)
                .map_err(Error::Other)?;
            e.samples = session.samples();
            self.stats.batches += 1;
            if !filtered {
                stale.insert(key);
            } else {
                // Between passes only, and not for every one: the picture changes when the
                // samples have doubled.
                let full = e.samples >= samples;
                let due = session.next_row() == 0
                    && e.samples >= FIRST_SAMPLES.min(samples)
                    && (full || e.samples >= e.cleaned.saturating_mul(CLEAN_AGAIN));
                // A part of a far tile that gave up its image gets one for its last picture.
                if due && (full || e.image.is_some()) {
                    let cleaner = match &mut self.cleaner {
                        Some(cleaner) => cleaner,
                        none => {
                            let side = session_side(margin);
                            let mut cleaner =
                                gpu::Cleaner::new(scene, [side; 2]).map_err(Error::Other)?;
                            cleaner.set_rounds(ROUNDS);
                            cleaner.limit_given_back(GIVEN_BACK);
                            none.insert(cleaner)
                        }
                    };
                    cleaner.run(scene, session).map_err(Error::Other)?;
                    let image = match &mut e.image {
                        Some(image) => image,
                        none => {
                            let side = TILE_PIXELS as u32;
                            none.insert(
                                gpu::ViewImage::new(scene, [side; 2]).map_err(Error::Other)?,
                            )
                        }
                    };
                    image
                        .draw_cleaned_part(session, cleaner, margin)
                        .map_err(Error::Other)?;
                    e.cleaned = e.samples;
                    e.changed = true;
                    if full {
                        e.state = State::Finished;
                        e.session = None;
                    }
                }
            }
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
        let mut drafts = e.part_drafts;
        let mut rough = e.rough;
        let mut read = Vec::new();
        for (i, &child) in children.iter().enumerate() {
            let Some(c) = self.entries.get(&child) else {
                continue;
            };
            if c.state == State::TooLarge {
                self.mark(key, State::TooLarge);
                return Ok(());
            }
            // Until a part has a picture, its drafts stand in for it.
            if c.state == State::Waiting && seen[i] == 0 && c.drafts > drafts[i] {
                drafts[i] = c.drafts;
                if let Some(image) = &c.image {
                    read.push((i, image.read().map_err(Error::Other)?));
                }
            }
            // A part is taken when it first has a picture, and when it is final.
            if c.state.level() <= seen[i] {
                continue;
            }
            seen[i] = c.state.level();
            rough |= c.rough;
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
        if seen == e.seen && drafts == e.part_drafts {
            return Ok(());
        }
        (e.seen, e.part_empty, e.part_samples) = (seen, empty, samples);
        e.rough = rough;
        e.part_drafts = drafts;
        e.rgba.resize(TILE_PIXELS * TILE_PIXELS * 4, 0);
        for (at, child) in read {
            crate::iso_far::shrink_into(&mut e.rgba, at, &child);
        }
        // Parts are missing: what there is of them makes a draft, once one of them has land.
        let waiting = seen.contains(&0);
        if waiting && drafts == [0; 4] && empty == seen.map(|s| s > 0) {
            return Ok(());
        }
        e.changed = true;
        if empty == [true; 4] {
            e.image = None;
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
        if waiting {
            e.drafts += 1;
            return Ok(());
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
