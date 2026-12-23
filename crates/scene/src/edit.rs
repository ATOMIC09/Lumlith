//! Making scenes from given cells, and covering bricks of a scene.

use blocks::ModelId;

use crate::{BRICK, BRICK_CELLS, Brick, RenderBox, Scene, SceneError, UNIFORM_BIT};

impl Scene {
    /// A scene of `bbox` whose cell at (x, y, z) has scene id `cell(x, y, z)`: 0 is air and `i`
    /// the model `models[i - 1]`.
    pub fn from_cells(
        bbox: RenderBox,
        models: Vec<ModelId>,
        cell: impl Fn(i32, i32, i32) -> u16,
    ) -> Result<Scene, SceneError> {
        Scene::from_bricks(bbox, models, |bx, by, bz, ids| {
            for (i, id) in ids.iter_mut().enumerate() {
                let p = [
                    bx * BRICK + (i & 7),
                    by * BRICK + (i >> 6),
                    bz * BRICK + ((i >> 3) & 7),
                ];
                let [x, y, z] = std::array::from_fn(|a| bbox.min[a] + p[a] as i32);
                *id = if bbox.contains(x, y, z) {
                    cell(x, y, z)
                } else {
                    0
                };
            }
        })
    }

    /// A scene of `bbox` made brick by brick: `brick(bx, by, bz, ids)` writes the 512 scene ids of
    /// a brick in the cell order of [`Brick::Stored`], with 0 for the cells outside the box.
    pub fn from_bricks(
        bbox: RenderBox,
        models: Vec<ModelId>,
        mut brick: impl FnMut(usize, usize, usize, &mut [u16; BRICK_CELLS]),
    ) -> Result<Scene, SceneError> {
        bbox.validate()?;
        let size = bbox.size();
        let grid: [usize; 3] = std::array::from_fn(|a| size[a].div_ceil(BRICK));
        let mut top = Vec::new();
        let mut pool = Vec::new();
        let mut ids = [0u16; BRICK_CELLS];
        for by in 0..grid[1] {
            for bz in 0..grid[2] {
                for bx in 0..grid[0] {
                    brick(bx, by, bz, &mut ids);
                    if ids.iter().all(|&v| v == ids[0]) {
                        top.push(match ids[0] {
                            0 => 0,
                            v => UNIFORM_BIT | u32::from(v),
                        });
                    } else {
                        pool.extend_from_slice(&ids);
                        top.push((pool.len() / BRICK_CELLS) as u32);
                    }
                }
            }
        }
        Ok(Scene {
            bbox,
            grid,
            top,
            pool,
            models,
        })
    }

    /// This scene with `added` models after its own, its cells written again by `brick` (as for
    /// [`Scene::from_bricks`]). Bricks that are uniform afterwards are stored as such.
    pub fn with_cells(
        &self,
        added: &[ModelId],
        brick: impl FnMut(usize, usize, usize, &mut [u16; BRICK_CELLS]),
    ) -> Result<Scene, SceneError> {
        let mut models = self.models.clone();
        models.extend_from_slice(added);
        if models.len() > usize::from(u16::MAX) {
            return Err(SceneError::TooManyModels(models.len()));
        }
        Scene::from_bricks(self.bbox, models, brick)
    }

    /// This scene with every brick for which `covered(bx, by, bz)` is true made uniformly of
    /// `cover`, which is added to the scene's models.
    pub fn with_bricks_covered(
        &self,
        covered: impl Fn(usize, usize, usize) -> bool,
        cover: ModelId,
    ) -> Result<Scene, SceneError> {
        let mut models = self.models.clone();
        if models.len() >= usize::from(u16::MAX) {
            return Err(SceneError::TooManyModels(models.len() + 1));
        }
        models.push(cover);
        let cover_entry = UNIFORM_BIT | models.len() as u32;
        let mut top = Vec::with_capacity(self.top.len());
        let mut pool = Vec::new();
        let [gx, gy, gz] = self.grid;
        for by in 0..gy {
            for bz in 0..gz {
                for bx in 0..gx {
                    let entry = self.top[top.len()];
                    if covered(bx, by, bz) {
                        top.push(cover_entry);
                    } else if let Brick::Stored(ids) = self.brick(bx, by, bz) {
                        pool.extend_from_slice(ids);
                        top.push((pool.len() / BRICK_CELLS) as u32);
                    } else {
                        top.push(entry);
                    }
                }
            }
        }
        Ok(Scene {
            bbox: self.bbox,
            grid: self.grid,
            top,
            pool,
            models,
        })
    }
}
