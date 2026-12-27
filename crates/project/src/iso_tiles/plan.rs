//! What one step needs: the tiles wanted, their regions, and which regions to load and keep.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use map::{TILE_PIXELS, TileKey};
use world::RegionPos;

use super::{FIRST_SAMPLES, IsoTiles, KEPT, Need, State};
use crate::Error;
use crate::iso_plane::{IsoPlane, shadow_reach};
use crate::iso_scene::{NOT_NEEDED, Rank};

/// The blocks beyond a tile whose light a surface in it can take.
const TOUCH: f64 = 2.0;

/// Puts the regions that show first, the nearest first: `shows` gives how far one is, or `None`
/// for a region that does not show. Those keep their order.
pub(super) fn view_first(wanted: &mut [RegionPos], shows: impl Fn(RegionPos) -> Option<u64>) {
    wanted.sort_by_key(|&r| shows(r).map_or((true, 0), |away| (false, away)));
}

/// Blocks on the plane from the middle of the tile to the region.
fn distance(plane: IsoPlane, region: RegionPos, key: TileKey) -> u64 {
    let side = f64::from(key.level.tile_blocks());
    let [u, v] = plane.region_centre(region);
    (u - (f64::from(key.x) + 0.5) * side).hypot(v - (f64::from(key.z) + 0.5) * side) as u64
}

/// How urgent the region `r` is.
fn rank(
    plane: IsoPlane,
    needs: &[Need],
    ranks: &HashMap<RegionPos, (u8, usize)>,
    r: RegionPos,
) -> Rank {
    let (phase, index) = ranks.get(&r).copied().unwrap_or((NOT_NEEDED, 0));
    let distance = needs.iter().map(|n| distance(plane, r, n.key)).min();
    (phase, index, distance.unwrap_or(0))
}

impl IsoTiles {
    pub(super) fn is_open(&self, key: TileKey) -> bool {
        self.entries.get(&key).is_some_and(|e| e.state.is_open())
    }

    /// Makes the entries of `wanted` and of the parts of far tiles, and drops others. Gives the
    /// tiles to draw, most urgent first, and the far tiles, parts before wholes.
    pub(super) fn want(&mut self, wanted: &[TileKey]) -> (Vec<TileKey>, Vec<TileKey>) {
        self.clock += 1;
        // A part of a far tile that is wanted itself now has no picture: it starts again.
        for key in wanted {
            if let Some(e) = self.entries.get_mut(key)
                && e.state == State::Shown
                && e.image.is_none()
            {
                *e = super::Entry {
                    quiet: e.quiet,
                    ..Default::default()
                };
            }
        }
        let (mut leaves, mut fars) = (Vec::new(), Vec::new());
        let mut seen = HashSet::new();
        for &key in wanted {
            self.expand(key, &mut seen, &mut leaves, &mut fars);
        }
        // Unfinished tiles nobody wants lose their sums and pictures at once.
        let clock = self.clock;
        self.entries
            .retain(|_, e| e.used == clock || e.state.level() == 2);
        let mut kept: Vec<(u64, TileKey)> = self
            .entries
            .iter()
            .filter(|(_, e)| e.used != clock)
            .map(|(&k, e)| (e.used, k))
            .collect();
        if kept.len() > KEPT {
            kept.sort_unstable_by_key(|k| k.0);
            for (_, key) in &kept[..kept.len() - KEPT] {
                self.entries.remove(key);
            }
        }
        (leaves, fars)
    }

    fn expand(
        &mut self,
        key: TileKey,
        seen: &mut HashSet<TileKey>,
        leaves: &mut Vec<TileKey>,
        fars: &mut Vec<TileKey>,
    ) {
        if !seen.insert(key) {
            return;
        }
        let e = self.entries.entry(key).or_default();
        e.used = self.clock;
        let (state, parts, quiet) = (e.state, e.seen, e.quiet);
        match crate::iso_far::children(key) {
            None => leaves.push(key),
            Some(children) => {
                if state.is_open() {
                    for (child, part) in children.into_iter().zip(parts) {
                        if part < 2 {
                            self.expand(child, seen, leaves, fars);
                            // Its parts are as little to be seen as it is.
                            if quiet && let Some(part) = self.entries.get_mut(&child) {
                                part.quiet |= part.state.is_open();
                            }
                        }
                    }
                    fars.push(key);
                }
            }
        }
    }

    /// The regions of the unfinished tiles of `leaves`; a tile without any is finished at once,
    /// and one whose regions cannot fit is marked so.
    pub(super) fn plan(&mut self, leaves: &[TileKey]) -> Vec<Need> {
        let (min_y, max_y) = self.heights;
        let roof = self.roof();
        // Shadows are thrown by what stands in the sky: the sun, at night the moon.
        let light = self.light();
        let length = light.sun.iter().map(|c| c * c).sum::<f64>().sqrt();
        let sky = light.place.sky_light(light.sun.map(|c| c / length));
        let towards = match sky.lamp {
            trace::Lamp::None => [0.0; 3],
            _ => sky.towards,
        };
        let shadow = shadow_reach(towards, roof);
        let mut needs = Vec::new();
        let room = self.room_for_sums();
        let margin = f64::from(self.margin()) / TILE_PIXELS as f64;
        for &key in leaves {
            let Some(e) = self.entries.get(&key) else {
                continue;
            };
            if !e.state.is_open() {
                continue;
            }
            let phase = match e.state {
                State::Waiting => 0,
                // It cannot start yet, so its regions can wait.
                State::Shown if self.samples() > 0 && e.session.is_none() && !room => 3,
                _ if e.samples < FIRST_SAMPLES => 1,
                _ => 2,
            };
            let top = |r: &RegionPos| {
                let known = self.scene.known.get(r);
                known.map_or(max_y, |k| k.top).min(roof)
            };
            // The filter's margin shows blocks of the tiles around.
            let pad = margin * f64::from(key.level.tile_blocks());
            let view: Vec<RegionPos> = self
                .existing
                .iter()
                .filter(|&&r| self.plane.shows(key, pad, r, min_y, top(&r)))
                .copied()
                .collect();
            let high = view.iter().map(top).max().unwrap_or(min_y);
            let mut all: Vec<RegionPos> = self
                .existing
                .iter()
                .filter(|&&r| {
                    !view.is_empty()
                        && (view.contains(&r)
                            || if self.fancy() {
                                // The light of a surface at a border is partly the neighbour's.
                                self.plane.shows(key, pad + TOUCH, r, min_y, high)
                            } else {
                                // Flat light has no shadows, lamps or bounced light.
                                !self.flat && self.plane.lights(key, pad, r, (min_y, high), shadow)
                            })
                })
                .copied()
                .collect();
            all.sort_by_key(|&r| (distance(self.plane, r, key), r));
            let limits = self.scene.limits;
            let (bricks, words) = all
                .iter()
                .filter_map(|r| self.scene.known.get(r))
                .fold((0, 0), |s, k| (s.0 + k.bricks, s.1 + k.words));
            let levels: u64 = all
                .iter()
                .filter(|_| self.fancy())
                .filter_map(|r| self.scene.known.get(r))
                .map(|k| k.levels)
                .sum();
            let state = if view.is_empty() {
                Some(State::Empty)
            } else if bricks > limits.bricks || words > limits.words || levels > limits.levels {
                Some(State::TooLarge)
            } else {
                None
            };
            #[cfg(test)]
            let state = if self.dense.contains(&key.level) {
                Some(State::TooLarge)
            } else {
                state
            };
            match state {
                Some(state) => self.mark(key, state),
                None => needs.push(Need {
                    key,
                    phase,
                    view,
                    all,
                }),
            }
        }
        needs
    }

    pub(super) fn mark(&mut self, key: TileKey, state: State) {
        if let Some(e) = self.entries.get_mut(&key) {
            // A draft is no picture of a tile that ends without one.
            if e.state == State::Waiting {
                e.image = None;
            }
            e.state = state;
            e.changed = true;
            e.session = None;
        }
    }

    /// How urgent each region held or needed is.
    pub(super) fn ranks(&self, needs: &[Need]) -> HashMap<RegionPos, (u8, usize)> {
        let mut ranks = HashMap::new();
        for (i, need) in needs.iter().enumerate() {
            for &r in &need.all {
                let rank = ranks.entry(r).or_insert((need.phase, i));
                *rank = (need.phase, i).min(*rank);
            }
        }
        ranks
    }

    /// Takes one prepared region, waiting at most `wait`; false when none came.
    pub(super) fn receive(
        &mut self,
        wait: Duration,
        needs: &[Need],
        ranks: &HashMap<RegionPos, (u8, usize)>,
    ) -> Result<bool, Error> {
        let Some(prepared) = self.loader.receive(wait).map_err(Error::Other)? else {
            return self.receive_levels(needs, ranks);
        };
        let total = self.budget.saturating_sub(self.tile_bytes());
        let [x, z] = prepared.region.pos();
        let pos = RegionPos { x, z };
        if let Some(tops) = &self.tops {
            tops.put((self.dim, self.cut), pos, &prepared.tops);
        }
        let plane = self.plane;
        let rank = |r: RegionPos| rank(plane, needs, ranks, r);
        self.missing.extend(prepared.missing.iter().cloned());
        let added = self
            .scene
            .add(&prepared, total, &rank)
            .map_err(Error::Other)?;
        self.too_large_unless(added, pos, needs);
        self.account();
        Ok(true)
    }

    /// Takes the light levels of one region onto the card; false when none came.
    fn receive_levels(
        &mut self,
        needs: &[Need],
        ranks: &HashMap<RegionPos, (u8, usize)>,
    ) -> Result<bool, Error> {
        let Some(prepared) = self.loader.receive_levels().map_err(Error::Other)? else {
            return Ok(false);
        };
        let total = self.budget.saturating_sub(self.tile_bytes());
        let plane = self.plane;
        let rank = |r: RegionPos| rank(plane, needs, ranks, r);
        let added = self
            .scene
            .add_levels(&prepared, total, &rank)
            .map_err(Error::Other)?;
        let [x, z] = prepared.pos();
        self.too_large_unless(added, RegionPos { x, z }, needs);
        self.account();
        Ok(true)
    }

    /// When the most urgent tile cannot be given its region, it never can.
    fn too_large_unless(&mut self, added: bool, pos: RegionPos, needs: &[Need]) {
        let first = needs.iter().enumerate().min_by_key(|(i, n)| (n.phase, *i));
        if let Some((_, need)) = first
            && !added
            && need.all.contains(&pos)
        {
            self.mark(need.key, State::TooLarge);
        }
    }

    /// The regions to load: those the tiles lack, as long as the tiles' regions fit together.
    /// First those that show in a tile, the nearest to the middle of the view first, then those
    /// that only shade or light one.
    /// The second list has those whose light levels are lacking, in the same order.
    pub(super) fn requests(&self, needs: &[Need]) -> (Vec<RegionPos>, Vec<RegionPos>) {
        let mut order: Vec<(u8, usize)> = needs
            .iter()
            .enumerate()
            .filter(|(_, n)| self.is_open(n.key))
            .map(|(i, n)| (n.phase, i))
            .collect();
        order.sort_unstable();
        let mean = self.scene.mean_size();
        let limits = self.scene.limits;
        let (mut bricks, mut words, mut levels) = (0, 0, 0);
        let mean_levels = self.scene.mean_levels();
        let fancy = self.fancy();
        let mut counted = HashSet::new();
        let mut wanted = Vec::new();
        let mut lit = Vec::new();
        'tiles: for (n, &(_, i)) in order.iter().enumerate() {
            for &r in &needs[i].all {
                if !counted.insert(r) {
                    continue;
                }
                let size = self.scene.known.get(&r);
                let size = size.map_or(mean, |k| (k.bricks, k.words));
                bricks += size.0;
                words += size.1;
                if fancy {
                    let known = self.scene.known.get(&r).map_or(0, |k| k.levels);
                    levels += if known > 0 { known } else { mean_levels };
                }
                // The first tile is asked for as a whole, whatever the estimate says.
                let full = bricks > limits.bricks
                    || words > limits.words
                    || levels > limits.levels
                    || fancy && bricks + words + levels > self.budget;
                if n > 0 && full {
                    break 'tiles;
                }
                if !self.scene.holds(r) {
                    wanted.push(r);
                }
                if fancy && !self.scene.lit(r) {
                    lit.push(r);
                }
            }
        }
        let views: HashSet<RegionPos> = order
            .iter()
            .flat_map(|&(_, i)| needs[i].view.iter().copied())
            .collect();
        // The middle of the tiles is as near to that of the view as is needed here.
        let mut middle = [0.0; 2];
        for &(_, i) in &order {
            let side = f64::from(needs[i].key.level.tile_blocks()) / order.len() as f64;
            middle[0] += (f64::from(needs[i].key.x) + 0.5) * side;
            middle[1] += (f64::from(needs[i].key.z) + 0.5) * side;
        }
        let shows = |r| {
            let [u, v] = self.plane.region_centre(r);
            let away = (u - middle[0]).hypot(v - middle[1]) as u64;
            views.contains(&r).then_some(away)
        };
        view_first(&mut wanted, shows);
        view_first(&mut lit, shows);
        (wanted, lit)
    }
}
