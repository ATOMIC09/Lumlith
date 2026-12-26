//! A box with a picture unwrapped on it, and the pose that puts it in its shape's frame.

/// One box of a layer: its sizes in its own frame, where its picture starts and its pose.
///
/// The picture is unwrapped round the box `w x h x d` from the texel `tex`, as seen with the
/// y axis pointing down: the two caps side by side above the four sides.
#[derive(Debug, Clone, Copy)]
pub(super) struct Cube {
    pub(super) part: &'static str,
    at: [f32; 3],
    pub(super) size: [f32; 3],
    tex: [f32; 2],
    shift: [f32; 3],
    /// Degrees about x, then y, then z.
    turn: [f32; 3],
    scale: f32,
    /// How far every side stands out from the box whose size the picture follows.
    grow: f32,
    mirror: bool,
    /// Bit `i` set: the side `i` of [`Cube::sides`] is not there.
    skip: u8,
}

/// The boxes that share one picture size.
pub(super) struct Layer {
    pub(super) name: &'static str,
    pub(super) picture: [f32; 2],
    pub(super) cubes: &'static [Cube],
}

/// A box at `at` of `size`, its picture from `tex`, unposed.
pub(super) const fn cube(part: &'static str, at: [f32; 3], size: [f32; 3], tex: [f32; 2]) -> Cube {
    Cube {
        part,
        at,
        size,
        tex,
        shift: [0.0; 3],
        turn: [0.0; 3],
        scale: 1.0,
        grow: 0.0,
        mirror: false,
        skip: 0,
    }
}

/// One side of a posed box: corners going round so that the front is outside, and the picture
/// point of each as a fraction of the picture.
pub(super) struct Side {
    pub(super) corners: [[f32; 3]; 4],
    pub(super) uvs: [[f32; 2]; 4],
}

impl Cube {
    pub(super) const fn moved(mut self, shift: [f32; 3]) -> Cube {
        self.shift = shift;
        self
    }

    pub(super) const fn turned(mut self, turn: [f32; 3]) -> Cube {
        self.turn = turn;
        self
    }

    pub(super) const fn scaled(mut self, scale: f32) -> Cube {
        self.scale = scale;
        self
    }

    pub(super) const fn grown(mut self, grow: f32) -> Cube {
        self.grow = grow;
        self
    }

    pub(super) const fn mirrored(mut self) -> Cube {
        self.mirror = true;
        self
    }

    pub(super) const fn without(mut self, skip: u8) -> Cube {
        self.skip = skip;
        self
    }

    fn posed(&self, p: [f32; 3]) -> [f32; 3] {
        let mut p: [f32; 3] = std::array::from_fn(|k| {
            let middle = self.at[k] + self.size[k] / 2.0;
            let stretch = if self.grow == 0.0 {
                1.0
            } else {
                1.0 + 2.0 * self.grow / self.size[k]
            };
            (middle + (p[k] - middle) * stretch) * self.scale
        });
        for (axis, degrees) in self.turn.into_iter().enumerate() {
            p = super::place::about(p, axis, degrees);
        }
        std::array::from_fn(|k| p[k] + self.shift[k])
    }

    /// The sides that are there, with their number: the caps at the low and high y, then low x,
    /// low z, high x and high z. A side without area is listed too.
    pub(super) fn sides(&self, picture: [f32; 2]) -> impl Iterator<Item = (usize, Side)> + '_ {
        let [mut a, b, c] = self.at;
        let [w, h, d] = self.size;
        let [mut x, y, z] = [a + w, b + h, c + d];
        // A mirrored box shows its picture flipped along x.
        if self.mirror {
            std::mem::swap(&mut a, &mut x);
        }
        let corners = [
            [[x, b, z], [a, b, z], [a, b, c], [x, b, c]],
            [[x, y, c], [a, y, c], [a, y, z], [x, y, z]],
            [[a, b, c], [a, b, z], [a, y, z], [a, y, c]],
            [[x, b, c], [a, b, c], [a, y, c], [x, y, c]],
            [[x, b, z], [x, b, c], [x, y, c], [x, y, z]],
            [[a, b, z], [x, b, z], [x, y, z], [a, y, z]],
        ];
        let [u, v] = self.tex;
        // Left, top, right and bottom of the picture of each side; the first corner of a side
        // shows the point (right, top), the third (left, bottom).
        let side =
            |left: f32, top: f32, width: f32, height: f32| [left, top, left + width, top + height];
        let mut rects = [
            side(u + d, v, w, d),
            side(u + d + w, v, w, d),
            side(u, v + d, d, h),
            side(u + d, v + d, w, h),
            side(u + d + w, v + d, d, h),
            side(u + 2.0 * d + w, v + d, w, h),
        ];
        // The high cap is laid the other way up.
        let [left, top, right, bottom] = rects[1];
        rects[1] = [left, bottom, right, top];
        (0..6).filter(|i| self.skip >> i & 1 == 0).map(move |i| {
            let [left, top, right, bottom] = rects[i];
            let uvs = [[right, top], [left, top], [left, bottom], [right, bottom]]
                .map(|[u, v]| [u / picture[0], v / picture[1]]);
            let mut side = Side {
                corners: corners[i].map(|p| self.posed(p)),
                uvs,
            };
            // As listed, the front is inside; mirroring has turned it out already.
            if !self.mirror {
                side.corners.reverse();
                side.uvs.reverse();
            }
            (i, side)
        })
    }
}
