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
}
