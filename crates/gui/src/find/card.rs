//! What the panel under the field says of a chosen hit: the number, the place and the buttons.

use std::sync::Arc;

use eframe::egui::{
    self, Align, CursorIcon, Galley, Painter, Pos2, Rect, Sense, Stroke, pos2, vec2,
};
use world::{ChunkPos, Section};

use super::draw::{BUTTON, SIDE, Under};
use super::walk::Counts;
use super::{Ask, Chosen, Env, Finder, is_air};
use crate::box_view::text_button;
use crate::focus::{self, Region};
use crate::fonts::regular;
use crate::text;
use crate::theme;
use crate::world_info::commas;

/// The height of a line of text in the card.
const LINE: f32 = 28.0;
const HIDE: &str = "Hide blocks above it";

/// What is said of a chosen hit, from the top.
#[derive(Default)]
pub(super) struct Card {
    /// The blocks, the group and the block in it, the last two with buttons back and on.
    counts: Option<Counts>,
    /// A sign's text or the chunks of a biome.
    pub(super) words: Option<String>,
    /// X, Y and Z, those that are known.
    place: Vec<(&'static str, i32)>,
    /// The height "Hide blocks above it" hides above.
    hide: Option<i32>,
}

impl Card {
    pub(super) fn height(&self, words: f32) -> f32 {
        let counts = self
            .counts
            .as_ref()
            .map_or(0.0, |c| LINE + c.rows.len() as f32 * (BUTTON + 4.0));
        let words = self.words.as_ref().map_or(0.0, |_| words + 4.0);
        let place = if self.place.is_empty() { 0.0 } else { LINE };
        let hide = self.hide.map_or(0.0, |_| BUTTON + 8.0);
        16.0 + counts + words + place + hide
    }
}

impl Finder {
    /// Whether a higher block lies over the block at `at`.
    fn covered(&mut self, env: &Env<'_>, at: [i32; 3]) -> bool {
        if let Some((_, yes)) = self.covered.filter(|c| c.0 == at) {
            return yes;
        }
        let chunk = ChunkPos {
            x: at[0].div_euclid(16),
            z: at[2].div_euclid(16),
        };
        let read = env.world.open.source().read_chunk(env.dim, chunk);
        let yes = read
            .ok()
            .flatten()
            .is_some_and(|c| lies_over(&c.sections, at));
        self.covered = Some((at, yes));
        yes
    }

    pub(super) fn card(&mut self, env: &Env<'_>) -> Under {
        let xyz = |[x, y, z]: [i32; 3]| vec![("X", x), ("Y", y), ("Z", z)];
        let mut card = Card::default();
        let mut hide_at = None;
        match &self.chosen {
            Some(Chosen::Block { spots, walk, .. }) => match spots.get() {
                Some(Ok(spots)) => {
                    let (Some(counts), Some(place)) = (walk.counts(spots), walk.block(spots))
                    else {
                        return Under::Words("Nothing found".to_string());
                    };
                    card.counts = Some(counts);
                    card.place = xyz(place);
                    hide_at = Some(place);
                }
                Some(Err(e)) => return Under::Words(e.clone()),
                None if spots.slow() => return Under::Words(spots.words()),
                None => return Under::Nothing,
            },
            Some(Chosen::Biome { id, .. }) => {
                let Some(biome) = self.biomes.get(&(env.dim, id.clone())) else {
                    return Under::Nothing;
                };
                match biome.spots.get() {
                    Some(Ok(spots)) => {
                        let n = spots.chunks.len() as u64;
                        let unit = if n == 1 { "chunk" } else { "chunks" };
                        card.words = Some(format!("{} {unit}", commas(n)));
                        if let Some(&[x, _, z]) = spots.nearest.first() {
                            card.place = vec![("X", x), ("Z", z)];
                        }
                    }
                    Some(Err(e)) => return Under::Words(e.clone()),
                    None if biome.spots.slow() => return Under::Words(biome.spots.words()),
                    None => return Under::Nothing,
                }
            }
            Some(Chosen::Sign(sign)) => {
                card.words = Some(sign.text.clone());
                card.place = xyz(sign.pos);
                hide_at = Some(sign.pos);
            }
            Some(Chosen::Place(p)) => {
                card.place = vec![("X", p.x), ("Z", p.z)];
                if let Some(y) = p.y {
                    card.place.insert(1, ("Y", y));
                }
            }
            Some(Chosen::Pin(pin)) => {
                card.words = Some(pin.name.clone());
                card.place = vec![("X", pin.x), ("Z", pin.z)];
                if let Some(y) = pin.y {
                    card.place.insert(1, ("Y", y));
                    hide_at = Some(pin.block());
                }
            }
            None => return Under::Nothing,
        }
        card.hide = hide_at
            .filter(|&at| at[1] < env.highest && env.cut != Some(at[1]))
            .filter(|&at| self.covered(env, at))
            .map(|at| at[1]);
        Under::Card(card)
    }

    pub(super) fn draw_card(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        card: Card,
        asks: &mut Vec<Ask>,
        drawn: &mut Vec<String>,
    ) {
        let (left, right) = (rect.left() + SIDE, rect.right() - SIDE);
        let mut top = rect.top() + 8.0;
        if let Some(counts) = card.counts {
            let mut say = |ui: &egui::Ui, y: f32, words: String| {
                let at = pos2(left, y);
                text::line(
                    ui.painter(),
                    at,
                    Align::Min,
                    &words,
                    regular(14.0),
                    theme::TEXT,
                );
                drawn.push(words);
            };
            say(ui, top + LINE / 2.0, counts.total);
            top += LINE;
            for (row, (words, usable)) in counts.rows.into_iter().enumerate() {
                say(ui, top + BUTTON / 2.0, words);
                for (on, x) in [(false, right - 2.0 * BUTTON - 6.0), (true, right - BUTTON)] {
                    let shape = Rect::from_min_size(pos2(x, top), vec2(BUTTON, BUTTON));
                    if arrow(ui, shape, (row, on), usable) {
                        if row == 0 {
                            self.walk_groups(on, asks);
                        } else {
                            self.walk_blocks(on, asks);
                        }
                        ui.ctx().request_repaint();
                    }
                }
                top += BUTTON + 4.0;
            }
        }
        if let Some(words) = card.words {
            let galley = wrapped(ui.painter(), &words, rect.width() - 2.0 * SIDE);
            let high = galley.size().y;
            ui.painter().galley(pos2(left, top), galley, theme::TEXT);
            drawn.push(words);
            top += high + 4.0;
        }
        if !card.place.is_empty() {
            let mut x = left;
            let y = top + LINE / 2.0;
            let mut said = Vec::new();
            for (axis, value) in card.place {
                for (words, colour, after) in [
                    (axis.to_string(), theme::QUIET, 6.0),
                    (value.to_string(), theme::TEXT, 12.0),
                ] {
                    let shape = text::line(
                        ui.painter(),
                        pos2(x, y),
                        Align::Min,
                        &words,
                        regular(14.0),
                        colour,
                    );
                    x = shape.right() + after;
                    said.push(words);
                }
            }
            drawn.push(said.join(" "));
            top += LINE;
        }
        if let Some(y) = card.hide {
            let wide = ui
                .painter()
                .layout_no_wrap(HIDE.to_string(), regular(14.0), theme::TEXT)
                .size()
                .x
                .ceil()
                + 24.0;
            let at = pos2(left + wide, top + 4.0 + BUTTON / 2.0);
            if text_button(ui, at, BUTTON, HIDE, "find hide", Region::Find, drawn).1 {
                asks.push(Ask::HideAbove(y));
                ui.ctx().request_repaint();
            }
        }
    }
}

/// The whole of `words`, wrapped.
pub(super) fn wrapped(painter: &Painter, words: &str, width: f32) -> Arc<Galley> {
    let shown = text::shown(words).into_owned();
    painter.layout(shown, regular(14.0), theme::TEXT, width)
}

/// The button back or on of a row; true when it is clicked and `usable`.
fn arrow(ui: &mut egui::Ui, rect: Rect, (row, on): (usize, bool), usable: bool) -> bool {
    let id = egui::Id::unique(("find arrow", row, on));
    let sense = if usable {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(rect, id, sense);
    if usable {
        focus::stop(ui.ctx(), Region::Find, id, rect);
    }
    if usable && response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    ui.painter().rect_filled(rect, 3.0, theme::BUTTON);
    let colour = if usable { theme::TEXT } else { theme::BORDER };
    let way = if on { 1.0 } else { -1.0 };
    let c: Pos2 = rect.center();
    let tip = c + vec2(2.5 * way, 0.0);
    for y in [-4.0, 4.0] {
        let from = c + vec2(-1.5 * way, y);
        ui.painter()
            .line_segment([from, tip], Stroke::new(1.6, colour));
    }
    usable && response.clicked()
}

/// Whether a block of these sections lies above `at` in its column.
fn lies_over(sections: &[Section], [x, y, z]: [i32; 3]) -> bool {
    let column = (z.rem_euclid(16) * 16 + x.rem_euclid(16)) as usize;
    sections.iter().any(|section| {
        let bottom = i32::from(section.y) * 16;
        let Some(layer) = section.layers.first() else {
            return false;
        };
        (bottom.max(y.saturating_add(1))..bottom + 16).any(|above| {
            let cell = (above - bottom) as usize * 256 + column;
            let entry = layer.indices.get(cell).copied().unwrap_or(0);
            let state = layer.palette.get(usize::from(entry));
            state.is_some_and(|s| !is_air(&s.name))
        })
    })
}

#[cfg(test)]
mod tests {
    use world::{BlockState, SectionLayer};

    use super::*;

    #[test]
    fn a_card_is_as_high_as_what_it_holds() {
        let mut card = Card {
            counts: Some(Counts {
                total: "103 blocks".to_string(),
                rows: [("Group 1 of 3", true), ("Block 1 of 91", true)]
                    .map(|(words, usable)| (words.to_string(), usable)),
            }),
            place: vec![("X", 1)],
            hide: Some(75),
            ..Card::default()
        };
        assert_eq!(card.height(0.0), 184.0);
        card.hide = None;
        assert_eq!(card.height(0.0), 144.0);
    }

    #[test]
    fn a_block_is_covered_only_by_one_higher_up() {
        let mut indices = vec![0; 4096];
        indices[3 * 256 + 2 * 16 + 1] = 1;
        indices[9 * 256 + 2 * 16 + 1] = 1;
        let sections = [Section {
            y: -1,
            layers: vec![SectionLayer {
                palette: vec![
                    BlockState::new(world::AIR, Vec::new()),
                    BlockState::new("minecraft:stone", Vec::new()),
                ],
                indices,
            }],
        }];
        assert!(lies_over(&sections, [1, -13, -14]));
        assert!(!lies_over(&sections, [1, -7, -14]));
        assert!(!lies_over(&sections, [2, -13, -14]));
    }
}
