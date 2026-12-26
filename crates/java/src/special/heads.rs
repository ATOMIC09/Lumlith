//! The boxes of the heads and skulls.

use super::unwrap::{Layer, cube};

/// The boxes of the heads and skulls.
pub(super) const HEADS: &[Layer] = &[
    Layer {
        name: "skeleton_skull",
        picture: [64.0, 32.0],
        cubes: &[cube(
            "head",
            [-4.0, -8.0, -4.0],
            [8.0, 8.0, 8.0],
            [0.0, 0.0],
        )],
    },
    Layer {
        name: "wither_skeleton_skull",
        picture: [64.0, 32.0],
        cubes: &[cube(
            "head",
            [-4.0, -8.0, -4.0],
            [8.0, 8.0, 8.0],
            [0.0, 0.0],
        )],
    },
    Layer {
        name: "zombie_head",
        picture: [64.0, 64.0],
        cubes: &[
            cube("head", [-4.0, -8.0, -4.0], [8.0, 8.0, 8.0], [0.0, 0.0]),
            cube("hat", [-4.0, -8.0, -4.0], [8.0, 8.0, 8.0], [32.0, 0.0]).grown(0.25),
        ],
    },
    Layer {
        name: "creeper_head",
        picture: [64.0, 32.0],
        cubes: &[cube(
            "head",
            [-4.0, -8.0, -4.0],
            [8.0, 8.0, 8.0],
            [0.0, 0.0],
        )],
    },
    Layer {
        name: "piglin_head",
        picture: [64.0, 64.0],
        cubes: &[
            cube("head", [-5.0, -8.0, -4.0], [10.0, 8.0, 8.0], [0.0, 0.0]),
            cube("head", [-2.0, -4.0, -5.0], [4.0, 4.0, 1.0], [31.0, 1.0]),
            cube("head", [2.0, -2.0, -5.0], [1.0, 2.0, 1.0], [2.0, 4.0]),
            cube("head", [-3.0, -2.0, -5.0], [1.0, 2.0, 1.0], [2.0, 0.0]),
            cube("right_ear", [-1.0, 0.0, -2.0], [1.0, 5.0, 4.0], [39.0, 6.0])
                .moved([-4.5, -6.0, 0.0])
                .turned([0.0, 0.0, 30.001]),
            cube("left_ear", [0.0, 0.0, -2.0], [1.0, 5.0, 4.0], [51.0, 6.0])
                .moved([4.5, -6.0, 0.0])
                .turned([0.0, 0.0, -30.001]),
        ],
    },
    Layer {
        name: "dragon_skull",
        picture: [256.0, 256.0],
        cubes: &[
            cube(
                "head",
                [-6.0, -1.0, -24.0],
                [12.0, 5.0, 16.0],
                [176.0, 44.0],
            )
            .moved([0.0, -5.99, 0.0])
            .scaled(0.75),
            cube(
                "head",
                [-8.0, -8.0, -10.0],
                [16.0, 16.0, 16.0],
                [112.0, 30.0],
            )
            .moved([0.0, -5.99, 0.0])
            .scaled(0.75),
            cube("head", [-5.0, -12.0, -4.0], [2.0, 4.0, 6.0], [0.0, 0.0])
                .moved([0.0, -5.99, 0.0])
                .scaled(0.75)
                .mirrored(),
            cube("head", [-5.0, -3.0, -22.0], [2.0, 2.0, 4.0], [112.0, 0.0])
                .moved([0.0, -5.99, 0.0])
                .scaled(0.75)
                .mirrored(),
            cube("head", [3.0, -12.0, -4.0], [2.0, 4.0, 6.0], [0.0, 0.0])
                .moved([0.0, -5.99, 0.0])
                .scaled(0.75),
            cube("head", [3.0, -3.0, -22.0], [2.0, 2.0, 4.0], [112.0, 0.0])
                .moved([0.0, -5.99, 0.0])
                .scaled(0.75),
            cube("jaw", [-6.0, 0.0, -16.0], [12.0, 4.0, 16.0], [176.0, 65.0])
                .moved([0.0, -2.99, -6.0])
                .scaled(0.75),
        ],
    },
    Layer {
        name: "player_head",
        picture: [64.0, 64.0],
        cubes: &[
            cube("head", [-4.0, -8.0, -4.0], [8.0, 8.0, 8.0], [0.0, 0.0]),
            cube("hat", [-4.0, -8.0, -4.0], [8.0, 8.0, 8.0], [32.0, 0.0]).grown(0.25),
        ],
    },
];
