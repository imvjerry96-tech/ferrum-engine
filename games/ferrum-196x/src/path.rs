//! Waypoint graph for the city: the street, the Kiosk stairs, the roof.
//!
//! The engine has no navmesh, so bots walk a hand-placed node graph instead of
//! steering straight at targets. Straight steering works on open ground but
//! jams on walls and stairs; the graph gives multi-tier routes (street → stairs
//! → roof) that step-up and the physics capsule can actually follow.
//!
//! Nodes are in centimetres, matching the level RON.

use ferrum_core::Vec3;

/// The patrol cycle: town square → street → up the Kiosk stairs → roof → back.
/// Every consecutive pair is an edge the capsule can walk between.
pub const LOOP: [(f32, f32, f32); 16] = [
    (0.0, 0.0, 100.0),
    (0.0, 800.0, 100.0),
    (1760.0, 800.0, 100.0),
    (2000.0, 800.0, 170.0),
    (2500.0, 800.0, 310.0),
    (3000.0, 800.0, 450.0),
    (3500.0, 800.0, 590.0),
    (3800.0, 800.0, 650.0),
    (4200.0, 800.0, 700.0),
    (3400.0, 800.0, 700.0),
    (3000.0, 800.0, 450.0),
    (2500.0, 800.0, 310.0),
    (2000.0, 800.0, 170.0),
    (1760.0, 800.0, 100.0),
    (0.0, 800.0, 100.0),
    (0.0, 0.0, 100.0),
];

/// Distance at which a bot counts as having reached its node.
pub const ARRIVE: f32 = 300.0;

pub fn node(i: usize) -> Vec3 {
    let n = LOOP[i % LOOP.len()];
    Vec3::new(n.0, n.1, n.2)
}

/// The node the cycle sits on next after `from`.
pub fn next(from: usize) -> usize {
    (from + 1) % LOOP.len()
}