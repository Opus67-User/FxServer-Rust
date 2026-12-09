use super::{BOTH, CREATE, Node, UPDATE, field, group, script_group};

macro_rules! vehicle_tree {
    (doors: [$($creation:expr),*], state: [$($state:expr),*],
        health: [$($health:expr),*], controls: [$($controls:expr),*]) => {
        group(
            BOTH,
            0,
            &[
                group(CREATE, 0, &[field(CREATE, 0, false, 0), $($creation,)*]),
                group(
                    BOTH,
                    BOTH,
                    &[
                        group(
                            BOTH,
                            BOTH,
                            &[
                                group(
                                    BOTH,
                                    BOTH,
                                    &[
                                        field(BOTH, BOTH, false, 2),
                                        field(BOTH, BOTH, false, 3),
                                        field(BOTH, BOTH, false, 4),
                                        field(BOTH, BOTH, false, 5),
                                        $($state,)*
                                    ],
                                ),
                                SCRIPT_STATE,
                            ],
                        ),
                        field(BOTH, BOTH, false, 10),
                        field(BOTH, BOTH, false, 11),
                        field(BOTH, BOTH, false, 12),
                        field(BOTH, BOTH, false, 13),
                        field(BOTH, BOTH, false, 14),
                        field(BOTH, BOTH, false, 15),
                        $($health,)*
                    ],
                ),
                group(
                    BOTH,
                    UPDATE,
                    &[
                        field(BOTH, BOTH, false, 16),
                        field(BOTH, BOTH, false, 17),
                        field(BOTH, BOTH, false, 18),
                        field(BOTH, BOTH, false, 19),
                        field(BOTH, BOTH, false, 20),
                        group(
                            BOTH,
                            UPDATE,
                            &[
                                field(UPDATE, UPDATE, false, 21),
                                field(BOTH, BOTH, false, 22),
                                field(BOTH, BOTH, false, 23),
                                $($controls,)*
                            ],
                        ),
                    ],
                ),
            ],
        )
    };
}

const SCRIPT_STATE: Node = script_group(
    BOTH,
    BOTH,
    &[
        field(BOTH, BOTH, true, 6),
        field(BOTH, BOTH, true, 7),
        field(BOTH, BOTH, true, 8),
        field(BOTH, BOTH, true, 9),
    ],
);

const AUTOMOBILE_DOORS: Node = field(CREATE, 0, false, 1);
const VEHICLE_SUBTYPE_STATE: Node = field(BOTH, BOTH, false, 24);
const VEHICLE_SUBTYPE_HEALTH: Node = field(BOTH, BOTH, false, 25);
const VEHICLE_SUBTYPE_CONTROL: Node = field(UPDATE, UPDATE, false, 26);

pub(super) const AUTOMOBILE_TREE: Node = vehicle_tree!(
    doors: [AUTOMOBILE_DOORS], state: [], health: [], controls: []
);
pub(super) const BIKE_TREE: Node = vehicle_tree!(
    doors: [], state: [VEHICLE_SUBTYPE_STATE], health: [], controls: []
);
pub(super) const BOAT_TREE: Node = vehicle_tree!(
    doors: [], state: [VEHICLE_SUBTYPE_STATE], health: [], controls: []
);
pub(super) const HELICOPTER_TREE: Node = vehicle_tree!(
    doors: [AUTOMOBILE_DOORS], state: [], health: [VEHICLE_SUBTYPE_HEALTH],
    controls: [VEHICLE_SUBTYPE_CONTROL]
);
pub(super) const PLANE_TREE: Node = vehicle_tree!(
    doors: [], state: [], health: [VEHICLE_SUBTYPE_HEALTH],
    controls: [VEHICLE_SUBTYPE_CONTROL]
);
pub(super) const SUBMARINE_TREE: Node = vehicle_tree!(
    doors: [], state: [VEHICLE_SUBTYPE_STATE], health: [], controls: [VEHICLE_SUBTYPE_CONTROL]
);
pub(super) const TRAIN_TREE: Node = vehicle_tree!(
    doors: [], state: [VEHICLE_SUBTYPE_STATE], health: [], controls: []
);

pub(super) const DOOR_TREE: Node = group(
    BOTH,
    0,
    &[
        field(CREATE, 0, false, 0),
        group(
            BOTH,
            BOTH,
            &[
                field(BOTH, BOTH, false, 2),
                field(BOTH, BOTH, true, 9),
                field(BOTH, BOTH, true, 6),
            ],
        ),
        field(UPDATE, UPDATE, false, 22),
    ],
);

pub(super) const OBJECT_TREE: Node = group(
    BOTH,
    0,
    &[
        field(CREATE, 0, false, 0),
        group(
            BOTH,
            BOTH,
            &[
                group(
                    BOTH,
                    BOTH,
                    &[
                        group(
                            BOTH,
                            BOTH,
                            &[
                                field(BOTH, BOTH, false, 2),
                                field(BOTH, BOTH, false, 3),
                                field(BOTH, BOTH, false, 4),
                                field(BOTH, BOTH, false, 5),
                            ],
                        ),
                        SCRIPT_STATE,
                    ],
                ),
                field(BOTH, BOTH, false, 10),
                field(BOTH, BOTH, false, 14),
            ],
        ),
        group(
            BOTH,
            BOTH,
            &[
                field(BOTH, BOTH, false, 16),
                field(BOTH, BOTH, false, 17),
                field(BOTH, BOTH, false, 18),
                field(BOTH, BOTH, false, 19),
                field(BOTH, BOTH, false, 20),
            ],
        ),
    ],
);

pub(super) const PICKUP_TREE: Node = group(
    BOTH,
    0,
    &[
        field(CREATE, 0, false, 0),
        group(
            BOTH,
            BOTH,
            &[
                group(
                    BOTH,
                    BOTH,
                    &[field(BOTH, BOTH, false, 2), field(BOTH, BOTH, false, 3)],
                ),
                script_group(
                    BOTH,
                    BOTH,
                    &[
                        field(BOTH, BOTH, true, 5),
                        field(BOTH, BOTH, true, 4),
                        field(BOTH, BOTH, true, 6),
                        field(BOTH, BOTH, true, 7),
                        field(BOTH, BOTH, true, 9),
                        field(BOTH, BOTH, true, 14),
                    ],
                ),
                field(BOTH, BOTH, true, 15),
            ],
        ),
        group(
            BOTH,
            BOTH,
            &[
                field(BOTH, BOTH, false, 16),
                field(BOTH, BOTH, false, 17),
                field(BOTH, BOTH, false, 18),
                field(BOTH, BOTH, false, 19),
                field(BOTH, BOTH, false, 20),
            ],
        ),
    ],
);

pub(super) const PICKUP_PLACEMENT_TREE: Node = group(
    BOTH,
    0,
    &[
        field(CREATE, 0, false, 0),
        field(BOTH, BOTH, false, 2),
        field(BOTH, BOTH, false, 3),
    ],
);

pub(super) const PED_TREE: Node = group(
    BOTH,
    0,
    &[
        group(
            CREATE,
            0,
            &[field(CREATE, 0, false, 0), field(CREATE, 0, true, 1)],
        ),
        group(
            BOTH,
            BOTH,
            &[
                group(
                    BOTH,
                    BOTH,
                    &[
                        group(
                            BOTH,
                            BOTH,
                            &[
                                field(BOTH, BOTH, false, 2),
                                field(BOTH, BOTH, false, 3),
                                field(BOTH, BOTH, false, 4),
                                field(BOTH, BOTH, false, 5),
                                field(BOTH, BOTH, false, 6),
                            ],
                        ),
                        script_group(
                            BOTH,
                            BOTH,
                            &[
                                field(BOTH, BOTH, true, 7),
                                field(BOTH, BOTH, true, 8),
                                field(BOTH, BOTH, true, 9),
                                field(BOTH, BOTH, true, 10),
                            ],
                        ),
                    ],
                ),
                field(BOTH, BOTH, true, 11),
                field(BOTH, BOTH, false, 12),
                field(BOTH, BOTH, false, 13),
                field(BOTH, BOTH, true, 14),
                field(BOTH, BOTH, false, 15),
            ],
        ),
        group(
            BOTH,
            BOTH,
            &[
                field(BOTH, BOTH, false, 16),
                field(BOTH, BOTH, false, 17),
                group(
                    BOTH,
                    BOTH,
                    &[
                        field(BOTH, BOTH, false, 18),
                        field(BOTH, BOTH, false, 19),
                        field(BOTH, BOTH, false, 20),
                        field(BOTH, BOTH, false, 21),
                        field(BOTH, BOTH, false, 22),
                        field(BOTH, BOTH, false, 23),
                        field(BOTH, BOTH, false, 24),
                        field(BOTH, BOTH, false, 25),
                        field(BOTH, BOTH, false, 26),
                    ],
                ),
                field(BOTH, BOTH, false, 27),
                field(BOTH, BOTH, false, 28),
                field(BOTH, BOTH, false, 29),
            ],
        ),
        group(BOTH, 0, &[field(BOTH, 0, false, 30)]),
    ],
);
