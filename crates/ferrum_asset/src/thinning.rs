//! Levels of detail for leaves, needles and blades of grass.
//!
//! Moving the corners of thousands of loose leaves together would leave holes
//! in some places and lumps in others. Instead every level keeps a random half
//! of the leaves, which grow until together they cover as much as before. See
//! Cook, Halstead, Planck and Ryu, "Stochastic Simplification of Aggregate
//! Detail" (2007).

use ferrum_core::Vec3;
use meshopt::{ClodBounds, ClodGroup};

use crate::{
    clusters::Piece,
    formula::hash,
    mesh::{CLUSTER_TRIANGLES, Skin, Vertex, enclose},
};

/// Larger pieces than this, in triangles, are not leaves.
const LARGEST: usize = 8;
/// Corners within a cluster are numbered with one byte.
const CLUSTER_POINTS: usize = 255;
/// Clusters that are thinned out together.
const GROUP: usize = 8;

pub(crate) struct Leaf {
    /// Of its triangles, three each.
    corners: Vec<u32>,
    points: usize,
    center: Vec3,
    /// Its longer and its shorter side: which way, and how long.
    long: Vec3,
    short: Vec3,
    length: f32,
    width: f32,
    /// How much larger its area is than it was at first.
    growth: f32,
    /// Random. Those with the highest stay the longest.
    rank: u32,
}

/// Takes triangles apart where they do not share points. Nothing if the pieces
/// are too large to be leaves.
pub(crate) fn leaves(vertices: &[Vertex], indices: &[u32]) -> Option<Vec<Leaf>> {
    let mut leader: Vec<u32> = (0..vertices.len() as u32).collect();
    fn find(leader: &mut [u32], mut i: u32) -> u32 {
        while leader[i as usize] != i {
            leader[i as usize] = leader[leader[i as usize] as usize];
            i = leader[i as usize];
        }
        i
    }
    let triangles = indices.as_chunks::<3>().0;
    for triangle in triangles {
        let [a, b, c] = triangle.map(|i| find(&mut leader, i));
        let first = a.min(b).min(c);
        [a, b, c].into_iter().for_each(|i| leader[i as usize] = first);
    }
    let mut pieces: Vec<Vec<u32>> = Vec::new();
    let mut number = vec![u32::MAX; vertices.len()];
    for triangle in triangles {
        let slot = &mut number[find(&mut leader, triangle[0]) as usize];
        if *slot == u32::MAX {
            *slot = pieces.len() as u32;
            pieces.push(Vec::new());
        }
        pieces[*slot as usize].extend(triangle);
    }
    if triangles.len() > pieces.len() * LARGEST || pieces.iter().any(|p| p.len() > CLUSTER_TRIANGLES * 3 / 2) {
        return None;
    }
    let leaf = |(i, corners): (usize, Vec<u32>)| {
        let mut unique = corners.clone();
        unique.sort_unstable();
        unique.dedup();
        let at = |i: u32| vertices[i as usize].position;
        let center = unique.iter().map(|i| at(*i)).sum::<Vec3>() / unique.len() as f32;
        // From end to end, and from there to the point that is furthest away.
        let far =
            |from: Vec3| unique.iter().map(|i| at(*i)).max_by(|a, b| a.distance(from).total_cmp(&b.distance(from)));
        let end = far(center).unwrap_or(center);
        let long = (far(end).unwrap_or(end) - end).normalize_or(Vec3::Z);
        let aside = |i: &u32| (at(*i) - end).reject_from_normalized(long);
        let short = unique.iter().map(aside).max_by(|a, b| a.length().total_cmp(&b.length())).unwrap_or(Vec3::X);
        let short = short.normalize_or(long.any_orthonormal_vector());
        let extent = |axis: Vec3| {
            let along = unique.iter().map(|i| at(*i).dot(axis));
            along.clone().fold(f32::MIN, f32::max) - along.fold(f32::MAX, f32::min)
        };
        Leaf {
            points: unique.len(),
            center,
            length: extent(long).max(1e-4),
            width: extent(short).max(1e-4),
            long,
            short,
            growth: 1.0,
            rank: hash(i as i32, 29, 7),
            corners,
        }
    };
    Some(pieces.into_iter().enumerate().map(leaf).collect())
}

impl Leaf {
    fn area(&self) -> f32 {
        self.length * self.width * self.growth
    }

    /// Length and width by now. It grows wider first, so that grass does not
    /// get taller, until both sides are the same.
    fn size(&self) -> (f32, f32) {
        let width = (self.width * self.growth).min(self.area().sqrt()).max(self.width);
        (self.area() / width, width)
    }

    /// Adds its points as large as they are by now, and returns its triangles.
    fn place(&self, vertices: &mut Vec<Vertex>, skin: &mut Vec<Skin>) -> Vec<u32> {
        if self.growth <= 1.0 {
            return self.corners.clone();
        }
        let (length, width) = self.size();
        let (longer, wider) = (length / self.length - 1.0, width / self.width - 1.0);
        let mut moved: Vec<(u32, u32)> = Vec::with_capacity(self.points);
        let corner = |old: &u32| {
            if let Some((_, new)) = moved.iter().find(|(known, _)| known == old) {
                return *new;
            }
            let vertex = vertices[*old as usize];
            let from = vertex.position - self.center;
            let grown = self.long * from.dot(self.long) * longer + self.short * from.dot(self.short) * wider;
            vertices.push(Vertex { position: vertex.position + grown, ..vertex });
            if let Some(joints) = skin.get(*old as usize).copied() {
                skin.push(joints);
            }
            moved.push((*old, vertices.len() as u32 - 1));
            vertices.len() as u32 - 1
        };
        self.corners.iter().map(corner).collect()
    }
}

/// Divides leaves among clusters, each in one place.
fn divide(leaves: &mut [usize], all: &[Leaf], out: &mut Vec<Vec<usize>>) {
    let triangles: usize = leaves.iter().map(|i| all[*i].corners.len() / 3).sum();
    let points: usize = leaves.iter().map(|i| all[*i].points).sum();
    let clusters = triangles.div_ceil(CLUSTER_TRIANGLES).max(points.div_ceil(CLUSTER_POINTS));
    if clusters <= 1 {
        out.push(leaves.to_vec());
        return;
    }
    let centers = || leaves.iter().map(|i| all[*i].center);
    let size = centers().fold(Vec3::MIN, Vec3::max) - centers().fold(Vec3::MAX, Vec3::min);
    let axis = size.max_position();
    let half = (leaves.len() * (clusters / 2) / clusters).clamp(1, leaves.len() - 1);
    leaves.select_nth_unstable_by(half, |a, b| all[*a].center[axis].total_cmp(&all[*b].center[axis]));
    let (left, right) = leaves.split_at_mut(half);
    divide(left, all, out);
    divide(right, all, out);
}

/// Makes clusters of all levels. Coarser ones get points of their own.
pub(crate) fn build(
    mut all: Vec<Leaf>,
    vertices: &mut Vec<Vertex>,
    skin: &mut Vec<Skin>,
) -> (Vec<ClodGroup>, Vec<Piece>) {
    struct Cluster {
        leaves: Vec<usize>,
        refined: i32,
        /// Around it and everything finer that it stands for.
        sphere: (Vec3, f32),
        error: f32,
    }
    let mut divided = Vec::new();
    divide(&mut (0..all.len()).collect::<Vec<_>>(), &all, &mut divided);
    let around = |leaves: &[usize], all: &[Leaf]| {
        enclose(leaves.iter().map(|i| (all[*i].center, (all[*i].size().0 + all[*i].size().1) * 0.5)))
    };
    let mut level: Vec<Cluster> = divided
        .into_iter()
        .map(|leaves| Cluster { sphere: around(&leaves, &all), leaves, refined: -1, error: 0.0 })
        .collect();
    let (mut groups, mut pieces) = (Vec::new(), Vec::new());
    for depth in 0.. {
        let last = level.len() <= 1;
        let mut next = Vec::new();
        for clusters in level.chunks(GROUP) {
            let id = groups.len();
            for cluster in clusters {
                let indices = cluster.leaves.iter().flat_map(|i| all[*i].place(vertices, skin)).collect();
                pieces.push(Piece { group: id, refined: cluster.refined, indices });
            }
            let mut left: Vec<usize> = clusters.iter().flat_map(|c| c.leaves.iter().copied()).collect();
            let area: f32 = left.iter().map(|i| all[*i].area()).sum();
            left.sort_unstable_by_key(|i| std::cmp::Reverse(all[*i].rank));
            left.truncate(left.len().div_ceil(2));
            let growth = area / left.iter().map(|i| all[*i].area()).sum::<f32>();
            left.iter().for_each(|i| all[*i].growth *= growth);
            // Nobody misses leaves that are narrower than a pixel or two.
            let width = left.iter().map(|i| all[*i].size().1).sum::<f32>() / left.len() as f32;
            let finer = clusters.iter().map(|c| c.error).fold(0.0, f32::max);
            let error = if last { f32::MAX } else { (width * 0.4).max(finer * 1.05) };
            let (center, radius) = enclose(clusters.iter().map(|c| c.sphere).chain([around(&left, &all)]));
            groups.push(ClodGroup { depth, simplified: ClodBounds { center: center.to_array(), radius, error } });
            if !last {
                let mut divided = Vec::new();
                divide(&mut left, &all, &mut divided);
                let coarser = |leaves| Cluster { leaves, refined: id as i32, sphere: (center, radius), error };
                next.extend(divided.into_iter().map(coarser));
            }
        }
        if last {
            break;
        }
        level = next;
    }
    (groups, pieces)
}
