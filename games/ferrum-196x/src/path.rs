//! Waypoint graph for the city: town, street, Kiosk stairs, roof, nest row.
//!
//! The engine has no navmesh, so bots walk a hand-placed node graph instead of
//! steering straight at targets. Straight steering works on open ground but
//! jams on walls and stairs; the graph gives multi-tier routes (street → stairs
//! → roof) and a south street to the nest row that the physics capsule can
//! actually follow.
//!
//! Nodes are in centimetres, matching the level RON.

use ferrum_core::Vec3;

/// Every walkable node. Phase 3 layout: north command, mid plant, south
/// canal mouth, west/east district hubs, east stairs and roof, mid ring.
pub const NODES: [(f32, f32, f32); 22] = [
    (0.0, 24000.0, 100.0),    // 0  base square (north command)
    (-2500.0, 23500.0, 100.0), // 1  west town
    (0.0, -16000.0, 100.0),   // 2  canal mouth (south)
    (16000.0, 4000.0, 100.0), // 3  east hub
    (-2500.0, 20000.0, 100.0), // 4  base road west
    (18500.0, 800.0, 100.0),  // 5  stair foot (east)
    (20500.0, 800.0, 100.0),  // 6  street east (kiosk)
    (18880.0, 800.0, 170.0),  // 7  stairs 1
    (19300.0, 800.0, 310.0),  // 8  stairs 2
    (19700.0, 800.0, 450.0),  // 9  stairs 3
    (20100.0, 800.0, 590.0),  // 10 stairs 4
    (20600.0, 800.0, 650.0),  // 11 stairs head
    (21200.0, 800.0, 700.0),  // 12 roof east
    (20000.0, 800.0, 700.0),  // 13 roof west
    (-2000.0, 16000.0, 100.0), // 14 base road south end
    (0.0, 10000.0, 100.0),    // 15 mid road
    (0.0, 5000.0, 100.0),     // 16 junction
    (-13000.0, 2500.0, 100.0), // 17 west nest approach
    (13000.0, -2500.0, 100.0), // 18 east nest approach
    (4000.0, 0.0, 100.0),     // 19 mid ring
    (0.0, 0.0, 100.0),        // 20 plant
    (-200.0, 400.0, 100.0),   // 21 corridor gap (y 200..600)
];

/// Link radius for the runtime adjacency: the district layout moved nodes
/// apart, so a hand-kept table goes stale and straight 40k links make bots
/// zigzag. Link anything walkable-close instead.
pub const LINK_R: f32 = 22000.0;

/// Neighbours per node, linked by distance on first use.
pub fn adj(i: usize) -> &'static [usize] {
    static CACHE: std::sync::OnceLock<Vec<Vec<usize>>> = std::sync::OnceLock::new();
    let all = CACHE.get_or_init(|| {
        (0..NODES.len())
            .map(|i| {
                let a = NODES[i];
                NODES
                    .iter()
                    .enumerate()
                    .filter(|(j, _)| *j != i)
                    .filter(|(_, n)| {
                        Vec3::new(n.0, n.1, n.2).distance(Vec3::new(a.0, a.1, a.2)) <= LINK_R
                    })
                    .map(|(j, _)| j)
                    .collect()
            })
            .collect()
    });
    &all[i]
}

/// The Scout patrol cycle over node indices: town → street → stairs → roof.
pub const LOOP: [usize; 16] = [0, 4, 5, 7, 8, 9, 10, 11, 12, 13, 10, 9, 8, 7, 5, 4];

/// Distance at which a bot counts as having reached its node.
pub const ARRIVE: f32 = 300.0;

/// World position of a patrol-cycle slot.
pub fn node(slot: usize) -> Vec3 {
    let n = NODES[LOOP[slot % LOOP.len()]];
    Vec3::new(n.0, n.1, n.2)
}

/// The next patrol-cycle slot after `slot`.
pub fn next(slot: usize) -> usize {
    (slot + 1) % LOOP.len()
}

/// Nearest graph node to a world position.
fn nearest(p: Vec3) -> usize {
    let mut best = 0usize;
    let mut bd = f32::MAX;
    for (i, n) in NODES.iter().enumerate() {
        let d = Vec3::new(n.0, n.1, n.2).distance(p);
        if d < bd {
            bd = d;
            best = i;
        }
    }
    best
}

/// BFS over the graph: the next node to step toward from `pos` on the way to
/// `target`. None when both share a node or the graph cannot reach it.
pub fn hop(pos: Vec3, target: Vec3) -> Option<Vec3> {
    let from = nearest(pos);
    let goal = nearest(target);
    if from == goal {
        return None;
    }
    let mut parent = [usize::MAX; 22];
    let mut seen = [false; 22];
    let mut queue = vec![from];
    seen[from] = true;
    let mut found = false;
    while let Some(cur) = queue.first().copied() {
        queue.remove(0);
        if cur == goal {
            found = true;
            break;
        }
        for &nb in adj(cur) {
            if !seen[nb] {
                seen[nb] = true;
                parent[nb] = cur;
                queue.push(nb);
            }
        }
    }
    if !found {
        return None;
    }
    // Walk the parent chain back from the goal to the first step off `from`.
    let mut cur = goal;
    while parent[cur] != from && parent[cur] != usize::MAX {
        cur = parent[cur];
    }
    let n = NODES[cur];
    Some(Vec3::new(n.0, n.1, n.2))
}