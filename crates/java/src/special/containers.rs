//! The boxes of chests, shulker boxes and decorated pots.

use super::unwrap::{Layer, cube};

/// The boxes of chests, shulker boxes and decorated pots.
pub(super) const CONTAINERS: &[Layer] = &[
    Layer {
        name: "chest",
        picture: [64.0, 64.0],
        cubes: &[
            cube("bottom", [1.0, 0.0, 1.0], [14.0, 10.0, 14.0], [0.0, 19.0]),
            cube("lid", [1.0, 0.0, 0.0], [14.0, 5.0, 14.0], [0.0, 0.0]).moved([0.0, 9.0, 1.0]),
            cube("lock", [7.0, -2.0, 14.0], [2.0, 4.0, 1.0], [0.0, 0.0]).moved([0.0, 9.0, 1.0]),
        ],
    },
    Layer {
        name: "double_chest_left",
        picture: [64.0, 64.0],
        cubes: &[
            cube("bottom", [0.0, 0.0, 1.0], [15.0, 10.0, 14.0], [0.0, 19.0]).without(0b000100),
            cube("lid", [0.0, 0.0, 0.0], [15.0, 5.0, 14.0], [0.0, 0.0])
                .moved([0.0, 9.0, 1.0])
                .without(0b000100),
            cube("lock", [0.0, -2.0, 14.0], [1.0, 4.0, 1.0], [0.0, 0.0])
                .moved([0.0, 9.0, 1.0])
                .without(0b000100),
        ],
    },
    Layer {
        name: "double_chest_right",
        picture: [64.0, 64.0],
        cubes: &[
            cube("bottom", [1.0, 0.0, 1.0], [15.0, 10.0, 14.0], [0.0, 19.0]).without(0b010000),
            cube("lid", [1.0, 0.0, 0.0], [15.0, 5.0, 14.0], [0.0, 0.0])
                .moved([0.0, 9.0, 1.0])
                .without(0b010000),
            cube("lock", [15.0, -2.0, 14.0], [1.0, 4.0, 1.0], [0.0, 0.0])
                .moved([0.0, 9.0, 1.0])
                .without(0b010000),
        ],
    },
    Layer {
        name: "shulker_box",
        picture: [64.0, 64.0],
        cubes: &[
            cube("lid", [-8.0, -16.0, -8.0], [16.0, 12.0, 16.0], [0.0, 0.0])
                .moved([0.0, 24.0, 0.0]),
            cube("base", [-8.0, -8.0, -8.0], [16.0, 8.0, 16.0], [0.0, 28.0])
                .moved([0.0, 24.0, 0.0]),
        ],
    },
    Layer {
        name: "decorated_pot_base",
        picture: [32.0, 32.0],
        cubes: &[
            cube("top", [0.0, 0.0, 0.0], [14.0, 0.0, 14.0], [-14.0, 13.0]).moved([1.0, 16.0, 1.0]),
            cube("bottom", [0.0, 0.0, 0.0], [14.0, 0.0, 14.0], [-14.0, 13.0])
                .moved([1.0, 0.0, 1.0]),
            cube("neck", [4.0, 17.0, 4.0], [8.0, 3.0, 8.0], [0.0, 0.0])
                .moved([0.0, 37.0, 16.0])
                .turned([-180.0, 0.0, 0.0])
                .grown(-0.1),
            cube("neck", [5.0, 20.0, 5.0], [6.0, 1.0, 6.0], [0.0, 5.0])
                .moved([0.0, 37.0, 16.0])
                .turned([-180.0, 0.0, 0.0])
                .grown(0.2),
        ],
    },
    Layer {
        name: "decorated_pot_sides",
        picture: [16.0, 16.0],
        cubes: &[
            cube("left", [0.0, 0.0, 0.0], [14.0, 16.0, 0.0], [1.0, 0.0])
                .moved([1.0, 16.0, 1.0])
                .turned([180.0, -90.0, 0.0])
                .without(0b110111),
            cube("back", [0.0, 0.0, 0.0], [14.0, 16.0, 0.0], [1.0, 0.0])
                .moved([15.0, 16.0, 1.0])
                .turned([0.0, 0.0, 180.0])
                .without(0b110111),
            cube("right", [0.0, 0.0, 0.0], [14.0, 16.0, 0.0], [1.0, 0.0])
                .moved([15.0, 16.0, 15.0])
                .turned([180.0, 90.0, 0.0])
                .without(0b110111),
            cube("front", [0.0, 0.0, 0.0], [14.0, 16.0, 0.0], [1.0, 0.0])
                .moved([1.0, 16.0, 15.0])
                .turned([180.0, 0.0, 0.0])
                .without(0b110111),
        ],
    },
];
