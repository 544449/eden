//! The physics overlay's segments, cap and projection.

use eden_client::props::physics::{
    CollisionWall, ObstacleCircle, PathOutline, PropCylinder, PropPhysics,
};

use super::{
    CIRCLE_SEGMENTS, COLLISION_COLOUR, CYLINDER_COLOUR, PORTAL_WALL_COLOUR, PhysicsOverlay,
    WALL_COLOUR, project, segments_of,
};

fn prop() -> PropPhysics {
    PropPhysics {
        cylinders: vec![PropCylinder {
            kind: 0,
            centre: [0.0, 0.0],
            z_top: -100.0,
            z_bottom: 0.0,
            radius: 10.0,
        }],
        collision_edges: vec![[[0.0; 3], [1.0, 0.0, 0.0]]; 3],
        collision_walls: vec![
            CollisionWall {
                from: [0.0; 3],
                to: [2.0, 0.0, 0.0],
                portal: false,
            },
            CollisionWall {
                from: [2.0, 0.0, 0.0],
                to: [2.0, 2.0, 0.0],
                portal: true,
            },
        ],
        prop_planes: vec![PathOutline {
            plane: 2,
            points: vec![[0.0; 3], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0]],
        }],
        obstacles: vec![ObstacleCircle {
            centre: [0.0; 3],
            radius: 5.0,
        }],
        ..PropPhysics::default()
    }
}

/// Fails on a switched-off kind drawn anyway, a cylinder missing its top ring
/// or its uprights, an outline left open, the cap overrun.
#[test]
fn each_kind_draws_only_when_on_and_the_cap_holds() {
    let mut out = Vec::new();
    segments_of(&prop(), PhysicsOverlay::default(), &mut out, usize::MAX);
    assert!(out.is_empty(), "every layer off draws nothing");

    let cylinders = PhysicsOverlay {
        cylinders: true,
        ..PhysicsOverlay::default()
    };
    segments_of(&prop(), cylinders, &mut out, usize::MAX);
    assert_eq!(out.len(), 2 * CIRCLE_SEGMENTS + 4);
    assert!(out.iter().all(|s| s.2 == CYLINDER_COLOUR));

    out.clear();
    let collision = PhysicsOverlay {
        collision: true,
        ..PhysicsOverlay::default()
    };
    segments_of(&prop(), collision, &mut out, usize::MAX);
    assert_eq!(out.len(), 5, "three geoset edges and two 0xB walls");
    assert!(out[..3].iter().all(|s| s.2 == COLLISION_COLOUR));
    assert_eq!(out[3].2, WALL_COLOUR);
    assert_eq!(out[4].2, PORTAL_WALL_COLOUR);

    out.clear();
    let pathing = PhysicsOverlay {
        pathing: true,
        ..PhysicsOverlay::default()
    };
    segments_of(&prop(), pathing, &mut out, usize::MAX);
    assert_eq!(
        out.len(),
        3 + CIRCLE_SEGMENTS,
        "a closed triangle and a circle"
    );

    out.clear();
    let all = PhysicsOverlay {
        cylinders: true,
        collision: true,
        pathing: true,
        all_props: false,
    };
    segments_of(&prop(), all, &mut out, 10);
    assert_eq!(out.len(), 10);
    assert!(all.any());
    assert!(
        !PhysicsOverlay {
            all_props: true,
            ..PhysicsOverlay::default()
        }
        .any()
    );
}

/// Fails on a point behind the eye projected (mirrored onto the screen), the
/// window's y or x halved wrong.
#[test]
fn a_point_projects_into_the_window_and_one_behind_the_eye_does_not() {
    let mut identity = [0.0_f32; 16];
    for k in 0..4 {
        identity[k * 5] = 1.0;
    }
    let size = egui::vec2(200.0, 100.0);
    assert_eq!(
        project(&identity, [0.0, 0.0, 0.0], size),
        Some(egui::pos2(100.0, 50.0))
    );
    assert_eq!(
        project(&identity, [1.0, -1.0, 0.0], size),
        Some(egui::pos2(200.0, 0.0))
    );
    let mut behind = identity;
    behind[15] = -1.0;
    assert_eq!(project(&behind, [0.0, 0.0, 0.0], size), None);
}
