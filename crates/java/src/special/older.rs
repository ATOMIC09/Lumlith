//! The boxes of the beds and signs of versions without boxes in their files.

use super::unwrap::{Layer, cube};

/// The boxes of the beds and signs of versions without boxes in their files.
pub(super) const OLDER: &[Layer] = &[
    Layer {
        name: "bed_head",
        picture: [64.0, 64.0],
        cubes: &[
            cube("left_leg", [0.0, 6.0, 0.0], [3.0, 3.0, 3.0], [50.0, 6.0])
                .turned([90.0, 0.0, 90.0])
                .without(0b000001),
            cube(
                "right_leg",
                [-16.0, 6.0, 0.0],
                [3.0, 3.0, 3.0],
                [50.0, 18.0],
            )
            .turned([90.0, 0.0, 180.0])
            .without(0b000001),
            cube("main", [0.0, 0.0, 0.0], [16.0, 16.0, 6.0], [0.0, 0.0]).without(0b000010),
        ],
    },
    Layer {
        name: "bed_foot",
        picture: [64.0, 64.0],
        cubes: &[
            cube("left_leg", [0.0, 6.0, -16.0], [3.0, 3.0, 3.0], [50.0, 0.0])
                .turned([90.0, 0.0, 0.0])
                .without(0b000001),
            cube(
                "right_leg",
                [-16.0, 6.0, -16.0],
                [3.0, 3.0, 3.0],
                [50.0, 12.0],
            )
            .turned([90.0, 0.0, -90.0])
            .without(0b000001),
            cube("main", [0.0, 0.0, 0.0], [16.0, 16.0, 6.0], [0.0, 22.0]).without(0b000001),
        ],
    },
    Layer {
        name: "sign/standing",
        picture: [64.0, 32.0],
        cubes: &[
            cube("sign", [-12.0, -14.0, -1.0], [24.0, 12.0, 2.0], [0.0, 0.0]),
            cube("stick", [-1.0, -2.0, -1.0], [2.0, 14.0, 2.0], [0.0, 14.0]),
        ],
    },
    Layer {
        name: "sign/wall",
        picture: [64.0, 32.0],
        cubes: &[cube(
            "sign",
            [-12.0, -14.0, -1.0],
            [24.0, 12.0, 2.0],
            [0.0, 0.0],
        )],
    },
    Layer {
        name: "hanging_sign/wall",
        picture: [64.0, 32.0],
        cubes: &[
            cube("chainR2", [-1.5, 0.0, 0.0], [3.0, 6.0, 0.0], [6.0, 6.0])
                .moved([5.0, -6.0, 0.0])
                .turned([0.0, 45.0, 0.0]),
            cube("chainR1", [-1.5, 0.0, 0.0], [3.0, 6.0, 0.0], [0.0, 6.0])
                .moved([5.0, -6.0, 0.0])
                .turned([0.0, -45.0, 0.0]),
            cube("chainL2", [-1.5, 0.0, 0.0], [3.0, 6.0, 0.0], [6.0, 6.0])
                .moved([-5.0, -6.0, 0.0])
                .turned([0.0, 45.0, 0.0]),
            cube("chainL1", [-1.5, 0.0, 0.0], [3.0, 6.0, 0.0], [0.0, 6.0])
                .moved([-5.0, -6.0, 0.0])
                .turned([0.0, -45.0, 0.0]),
            cube("board", [-7.0, 0.0, -1.0], [14.0, 10.0, 2.0], [0.0, 12.0]),
            cube("plank", [-8.0, -6.0, -2.0], [16.0, 2.0, 4.0], [0.0, 0.0]),
        ],
    },
    Layer {
        name: "hanging_sign/ceiling",
        picture: [64.0, 32.0],
        cubes: &[
            cube("chainR2", [-1.5, 0.0, 0.0], [3.0, 6.0, 0.0], [6.0, 6.0])
                .moved([5.0, -6.0, 0.0])
                .turned([0.0, 45.0, 0.0]),
            cube("chainR1", [-1.5, 0.0, 0.0], [3.0, 6.0, 0.0], [0.0, 6.0])
                .moved([5.0, -6.0, 0.0])
                .turned([0.0, -45.0, 0.0]),
            cube("chainL2", [-1.5, 0.0, 0.0], [3.0, 6.0, 0.0], [6.0, 6.0])
                .moved([-5.0, -6.0, 0.0])
                .turned([0.0, 45.0, 0.0]),
            cube("chainL1", [-1.5, 0.0, 0.0], [3.0, 6.0, 0.0], [0.0, 6.0])
                .moved([-5.0, -6.0, 0.0])
                .turned([0.0, -45.0, 0.0]),
            cube("board", [-7.0, 0.0, -1.0], [14.0, 10.0, 2.0], [0.0, 12.0]),
        ],
    },
    Layer {
        name: "hanging_sign/ceiling_middle",
        picture: [64.0, 32.0],
        cubes: &[
            cube("vChains", [-6.0, -6.0, 0.0], [12.0, 6.0, 0.0], [14.0, 6.0]),
            cube("board", [-7.0, 0.0, -1.0], [14.0, 10.0, 2.0], [0.0, 12.0]),
        ],
    },
];
