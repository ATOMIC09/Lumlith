//! The boxes of banners, the bell, the book and the conduit.

use super::unwrap::{Layer, cube};

/// The boxes of banners, the bell, the book and the conduit.
pub(super) const STANDING: &[Layer] = &[
    Layer {
        name: "standing_banner",
        picture: [64.0, 64.0],
        cubes: &[
            cube("bar", [-10.0, -44.0, -1.0], [20.0, 2.0, 2.0], [0.0, 42.0]),
            cube("pole", [-1.0, -42.0, -1.0], [2.0, 42.0, 2.0], [44.0, 0.0]),
        ],
    },
    Layer {
        name: "wall_banner",
        picture: [64.0, 64.0],
        cubes: &[cube(
            "bar",
            [-10.0, -20.5, 9.5],
            [20.0, 2.0, 2.0],
            [0.0, 42.0],
        )],
    },
    Layer {
        name: "standing_banner#flag",
        picture: [64.0, 64.0],
        cubes: &[
            cube("flag", [-10.0, 0.0, -2.0], [20.0, 40.0, 1.0], [0.0, 0.0])
                .moved([0.0, -44.0, 0.0]),
        ],
    },
    Layer {
        name: "wall_banner#flag",
        picture: [64.0, 64.0],
        cubes: &[
            cube("flag", [-10.0, 0.0, -2.0], [20.0, 40.0, 1.0], [0.0, 0.0])
                .moved([0.0, -20.5, 10.5]),
        ],
    },
    Layer {
        name: "bell",
        picture: [32.0, 32.0],
        cubes: &[
            cube("bell_body", [-3.0, -6.0, -3.0], [6.0, 7.0, 6.0], [0.0, 0.0])
                .moved([8.0, 12.0, 8.0]),
            cube("bell_base", [4.0, 4.0, 4.0], [8.0, 2.0, 8.0], [0.0, 13.0]),
        ],
    },
    Layer {
        name: "book",
        picture: [64.0, 32.0],
        cubes: &[
            cube(
                "right_pages",
                [0.0, -4.0, -0.01],
                [5.0, 8.0, 1.0],
                [12.0, 10.0],
            ),
            cube(
                "left_pages",
                [0.0, -4.0, -0.99],
                [5.0, 8.0, 1.0],
                [0.0, 10.0],
            ),
            cube(
                "right_lid",
                [0.0, -5.0, -0.005],
                [6.0, 10.0, 0.005],
                [16.0, 0.0],
            )
            .moved([0.0, 0.0, 1.0]),
            cube(
                "flip_page2",
                [0.0, -4.0, 0.0],
                [5.0, 8.0, 0.005],
                [24.0, 10.0],
            ),
            cube("seam", [-1.0, -5.0, 0.0], [2.0, 10.0, 0.005], [12.0, 0.0])
                .turned([0.0, 90.0, 0.0]),
            cube(
                "flip_page1",
                [0.0, -4.0, 0.0],
                [5.0, 8.0, 0.005],
                [24.0, 10.0],
            ),
            cube(
                "left_lid",
                [-6.0, -5.0, -0.005],
                [6.0, 10.0, 0.005],
                [0.0, 0.0],
            )
            .moved([0.0, 0.0, -1.0]),
        ],
    },
    Layer {
        name: "conduit#shell",
        picture: [32.0, 16.0],
        cubes: &[cube(
            "shell",
            [-3.0, -3.0, -3.0],
            [6.0, 6.0, 6.0],
            [0.0, 0.0],
        )],
    },
];
