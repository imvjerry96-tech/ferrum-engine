//! Holding one end of a limb at a fixed point while the rest of the body
//! moves: the foot that stays on the ground while the hips travel, the hand
//! that stays on the rail while the torso leans.

use ferrum_core::Vec3;

use crate::skeleton::{Pose, Skeleton, mix};

/// Where one limb end is pinned, and how hard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pin {
    /// [root, middle, end] of the limb, outermost last.
    pub chain: [usize; 3],
    /// The world point the end is held at.
    pub anchor: Vec3,
    /// 0 leaves the pose alone, 1 holds the anchor exactly.
    pub weight: f32,
}

impl Skeleton {
    /// The limb ending at `end`: its parent chain up to the grandparent.
    pub fn chain_to(&self, end: usize) -> Option<[usize; 3]> {
        let middle = self.joints.get(end)?.parent?;
        let root = self.joints.get(middle)?.parent?;
        Some([root, middle, end])
    }

    /// Bends the limb so its end lands on the anchor, then moves the limb the
    /// given fraction of the way there. Out of reach, the limb bends as far
    /// as it can, which is what a foot that slides past the leg's reach does.
    pub fn pin(&self, pose: &mut Pose, pin: &Pin) {
        let weight = pin.weight.clamp(0.0, 1.0);
        if weight <= 0.0 {
            return;
        }
        let mut solved = pose.clone();
        self.reach(&mut solved, pin.chain, pin.anchor);
        for joint in pin.chain {
            pose.0[joint] = mix(&pose.0[joint], &solved.0[joint], weight);
        }
    }
}

/// The plant runs of one foot: (first sample, last sample, anchor) over a list
/// of per-sample world positions. A run is at least `min_run` consecutive
/// samples under `z_max`; the anchor is where the foot landed.
pub fn plant_runs(positions: &[Vec3], z_max: f32, min_run: usize) -> Vec<(usize, usize, Vec3)> {
    let mut runs = Vec::new();
    let mut start: Option<(usize, Vec3)> = None;
    for (i, at) in positions.iter().enumerate() {
        if at.z < z_max {
            if start.is_none() {
                start = Some((i, *at));
            }
        } else if let Some((first, anchor)) = start.take() {
            if i - first >= min_run {
                runs.push((first, i - 1, anchor));
            }
        }
    }
    if let Some((first, anchor)) = start {
        if positions.len() - first >= min_run {
            runs.push((first, positions.len() - 1, anchor));
        }
    }
    runs
}

/// The anchor holding sample `i`, and how hard: full inside a run, ramping
/// over the two samples at either edge so the pin neither pops nor lags. A
/// run that reaches the end of the clip never ramps out — there is no
/// lift-off to soften into, and ramping would let the foot slide at the
/// very frames the clip holds it down.
pub fn anchor_at(runs: &[(usize, usize, Vec3)], i: usize, total: usize) -> Option<(Vec3, f32)> {
    for (first, last, anchor) in runs {
        if *first <= i && i <= *last {
            let into = ((i - first) as f32 / 2.0).clamp(0.0, 1.0);
            let out_of = if *last + 1 >= total {
                1.0
            } else {
                ((*last - i) as f32 / 2.0).clamp(0.0, 1.0)
            };
            let weight = into.min(out_of).max(0.34);
            return Some((*anchor, weight));
        }
    }
    None
}


/// World-space FABRIK over a parent chain of any length: the end joint walks
/// to the target (or as close as the chain allows) by alternating a backward
/// pass that lays the chain out from the target and a forward pass that lays
/// it out from the root, keeping every bone length. The solved positions go
/// back into the chain as local translations; rotations stay as they were.
/// Returns false when the chain is not a parent chain or nothing moved.
pub fn fabrik(skeleton: &Skeleton, pose: &mut Pose, chain: &[usize], target: Vec3, iterations: usize) -> bool {
    if chain.len() < 2 {
        return false;
    }
    for pair in chain.windows(2) {
        if skeleton.joints[pair[1]].parent != Some(pair[0]) {
            return false;
        }
    }
    let global = skeleton.global(pose);
    let at = |joint: usize| global[joint].w_axis.truncate();
    let lengths: Vec<f32> = chain.windows(2).map(|w| at(w[0]).distance(at(w[1]))).collect();
    let total: f32 = lengths.iter().sum();
    let root = at(chain[0]);
    let anchored = root.distance(target) <= total + 1e-4;
    let mut points: Vec<Vec3> = chain.iter().map(|&j| at(j)).collect();
    let mut end = *points.last().unwrap();
    for _ in 0..iterations.max(1) {
        // Backward: lay the chain out from the target.
        end = if anchored {
            target
        } else {
            let dir = (target - root).normalize_or(Vec3::Z);
            root + dir * total
        };
        points[chain.len() - 1] = end;
        for i in (0..chain.len() - 1).rev() {
            let dir = (points[i] - points[i + 1]).normalize_or(Vec3::Y);
            points[i] = points[i + 1] + dir * lengths[i];
        }
        // Forward: lay it out from the root again.
        points[0] = root;
        for i in 0..chain.len() - 1 {
            let dir = (points[i + 1] - points[i]).normalize_or(Vec3::Y);
            points[i + 1] = points[i] + dir * lengths[i];
        }
    }
    // Write the solution back: a joint's local translation is the step from
    // its parent's world position, turned into the parent's frame.
    for (k, &joint) in chain.iter().enumerate() {
        let parent = skeleton.joints[joint].parent;
        let from = if k == 0 {
            parent.map_or(Vec3::ZERO, |p| at(p))
        } else {
            points[k - 1]
        };
        let frame = skeleton.global_rotation(pose, parent.unwrap_or(joint));
        pose.0[joint].translation = frame.inverse() * (points[k] - from);
    }
    end.distance(target) < 0.5 || (!anchored && end.distance(target) < at(chain[chain.len() - 1]).distance(target))
}

/// Pin a chain of any length to an anchor: FABRIK solves it on a copy of the
/// pose, then the chain moves the given fraction of the way to the solution.
pub fn pin_chain(skeleton: &Skeleton, pose: &mut Pose, chain: &[usize], anchor: Vec3, weight: f32) -> bool {
    let w = weight.clamp(0.0, 1.0);
    if w <= 0.0 {
        return true;
    }
    let mut solved = pose.clone();
    let reached = fabrik(skeleton, &mut solved, chain, anchor, 24);
    for &joint in chain {
        pose.0[joint] = mix(&pose.0[joint], &solved.0[joint], w);
    }
    reached
}

/// The joint and every parent above it, outermost first: the chain FABRIK
/// and the spot lock walk over.
pub fn parent_chain(skeleton: &Skeleton, joint: usize) -> Vec<usize> {
    let mut chain = vec![joint];
    let mut above = skeleton.joints[joint].parent;
    while let Some(parent) = above {
        chain.push(parent);
        above = skeleton.joints[parent].parent;
    }
    chain.reverse();
    chain
}

#[cfg(test)]
mod tests {
    use ferrum_core::{Transform, Vec3};

    use super::*;
    use crate::skeleton::Skeleton;

    /// A straight leg hanging down: hip, knee, ankle.
    fn leg() -> Skeleton {
        Skeleton::new(vec![
            ("hip".into(), None, Transform::at(Vec3::new(0.0, 0.0, 100.0))),
            ("knee".into(), Some(0), Transform::at(Vec3::new(0.0, 0.0, -50.0))),
            ("ankle".into(), Some(1), Transform::at(Vec3::new(10.0, 0.0, -40.0))),
        ])
    }

    #[test]
    fn a_pin_holds_the_anchor_and_lets_go_at_zero() {
        let sk = leg();
        let pose = sk.rest_pose();
        let ankle = sk.global(&pose)[2].w_axis.truncate();
        let target = ankle + Vec3::new(2.0, 1.0, 0.0);
        let chain = sk.chain_to(2).expect("a three joint leg");

        let mut held = pose.clone();
        sk.pin(&mut held, &Pin { chain, anchor: target, weight: 1.0 });
        let now = sk.global(&held)[2].w_axis.truncate();
        assert!((now - target).length() < 0.01, "{now:?} vs {target:?}");

        let mut loose = pose.clone();
        sk.pin(&mut loose, &Pin { chain, anchor: target, weight: 0.0 });
        assert_eq!(loose, pose, "weight 0 must not move anything");
    }

    #[test]
    fn a_pin_out_of_reach_bends_as_far_as_it_can() {
        let sk = leg();
        let pose = sk.rest_pose();
        let chain = sk.chain_to(2).expect("a three joint leg");
        let far = Vec3::new(400.0, 0.0, 100.0);
        let mut pulled = pose.clone();
        sk.pin(&mut pulled, &Pin { chain, anchor: far, weight: 1.0 });
        let now = sk.global(&pulled)[2].w_axis.truncate();
        // The leg is 95 long; it cannot reach 400 away, but it must get closer.
        let rest = sk.global(&pose)[2].w_axis.truncate();
        assert!(now.distance(far) < rest.distance(far), "{now:?}");
    }

    #[test]
    fn plant_runs_mark_landing_and_release() {
        let floor = Vec3::new(0.0, 0.0, 0.5);
        let air = Vec3::new(0.0, 0.0, 40.0);
        let positions = vec![
            air, floor, floor + Vec3::new(1.0, 0.0, 0.0), floor + Vec3::new(2.0, 0.0, 0.0), air, floor, air,
        ];
        let runs = plant_runs(&positions, 1.0, 3);
        assert_eq!(runs.len(), 1, "{runs:?}");
        assert_eq!(runs[0].0, 1);
        assert_eq!(runs[0].1, 3);
        assert_eq!(runs[0].2, floor);
    }

    #[test]
    fn the_anchor_ramps_in_and_out_of_a_run() {
        let floor = Vec3::new(0.0, 0.0, 0.5);
        let runs = vec![(2, 6, floor)];
        assert!(anchor_at(&runs, 1, 10).is_none());
        assert!(anchor_at(&runs, 7, 10).is_none());
        let (_, edge) = anchor_at(&runs, 2, 10).expect("the first sample is in the run");
        assert!(edge < 1.0, "the first sample ramps in, got {edge}");
        let (_, middle) = anchor_at(&runs, 4, 10).expect("the middle is in the run");
        assert!((middle - 1.0).abs() < 1e-6, "{middle}");
        let (_, tail) = anchor_at(&runs, 6, 10).expect("the last sample is in the run");
        assert!(tail < 1.0, "a run that lifts off ramps out, got {tail}");
        let whole = vec![(0, 9, floor)];
        let (_, end) = anchor_at(&whole, 9, 10).expect("a run to the clip end holds");
        assert!((end - 1.0).abs() < 1e-6, "no lift-off, no ramp out, got {end}");
    }

    /// A four-joint arm: shoulder, upper, forearm, hand.
    fn arm() -> Skeleton {
        Skeleton::new(vec![
            ("shoulder".into(), None, Transform::at(Vec3::new(0.0, 0.0, 80.0))),
            ("upper".into(), Some(0), Transform::at(Vec3::new(0.0, 0.0, -30.0))),
            ("fore".into(), Some(1), Transform::at(Vec3::new(0.0, 0.0, -30.0))),
            ("hand".into(), Some(2), Transform::at(Vec3::new(0.0, 0.0, -20.0))),
        ])
    }

    #[test]
    fn fabrik_walks_a_four_joint_chain_to_a_reachable_target() {
        let sk = arm();
        let mut pose = sk.rest_pose();
        let chain = [0, 1, 2, 3];
        let target = Vec3::new(40.0, 0.0, 40.0);
        let ok = fabrik(&sk, &mut pose, &chain, target, 24);
        let end = sk.global(&pose)[3].w_axis.truncate();
        assert!(ok);
        assert!((end - target).length() < 0.5, "{end:?} vs {target:?}");
    }

    #[test]
    fn fabrik_gets_as_close_as_the_chain_allows() {
        let sk = arm();
        let pose = sk.rest_pose();
        let mut pose = pose.clone();
        let rest = sk.global(&pose)[3].w_axis.truncate();
        let far = Vec3::new(200.0, 0.0, 80.0);
        let mut pulled = pose.clone();
        fabrik(&sk, &mut pulled, &[0, 1, 2, 3], far, 24);
        let now = sk.global(&pulled)[3].w_axis.truncate();
        assert!(now.distance(far) < rest.distance(far), "{now:?} stayed at {rest:?}");
    }

    #[test]
    fn fabrik_refuses_a_chain_that_is_not_a_parent_chain() {
        let sk = arm();
        let pose = sk.rest_pose();
        let mut broken = pose.clone();
        let before = broken.clone();
        assert!(!fabrik(&sk, &mut broken, &[0, 1, 3], Vec3::new(40.0, 0.0, 40.0), 8));
        assert_eq!(broken, before, "a refused solve must not move anything");
    }

    #[test]
    fn pin_chain_moves_the_chain_part_of_the_way() {
        let sk = arm();
        let plain = sk.rest_pose();
        let mut held = plain.clone();
        let target = Vec3::new(40.0, 0.0, 40.0);
        pin_chain(&sk, &mut held, &[0, 1, 2, 3], target, 0.5);
        let end = sk.global(&held)[3].w_axis.truncate();
        let rest = sk.global(&plain)[3].w_axis.truncate();
        let full = { let mut s = plain.clone(); pin_chain(&sk, &mut s, &[0, 1, 2, 3], target, 1.0); s };
        let full_end = sk.global(&full)[3].w_axis.truncate();
        let halfway = (rest + full_end) * 0.5;
        assert!((end - halfway).length() < 1.0, "{end:?} vs {halfway:?}");
    }
}
