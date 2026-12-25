//! Getting past others who walk as well, without running into them: van den
//! Berg, Guy, Lin and Manocha, "Reciprocal n-Body Collision Avoidance" (2011).
//!
//! For each of the others some velocities would lead to a collision within the
//! next moments. If everybody changes theirs by a share of what is missing,
//! nobody collides. That leaves a half of all velocities for each of them, and
//! what is taken is the one closest to where one wants to go.

use ferrum_core::Vec2;

/// So many seconds are looked ahead.
const HORIZON: f32 = 0.7;
/// Within so many seconds two who are too close have to get apart.
const HASTE: f32 = 0.15;

/// How far to the right one turns if others are in the way, in radians.
const ASIDE: f32 = 0.4;

/// Somebody else, as seen by the one who walks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Neighbour {
    /// Where it is, seen from here.
    pub offset: Vec2,
    pub velocity: Vec2,
    /// How close the middles of both may come.
    pub room: f32,
    /// How much of getting out of each other's way is up to the one who walks:
    /// 1 if the other one does nothing.
    pub share: f32,
}

/// The velocities on one side of a line.
#[derive(Clone, Copy)]
struct Half {
    point: Vec2,
    normal: Vec2,
}

impl Half {
    fn new(velocity: Vec2, other: &Neighbour) -> Self {
        let Neighbour { offset, room, .. } = *other;
        let relative = velocity - other.velocity;
        let distance = offset.length();
        // Velocities that lead to a collision lie in a cone. Its tip is cut off
        // by a circle, because what happens later does not matter.
        let circle = |time: f32| {
            let from_middle = relative - offset / time;
            let normal = from_middle.normalize_or(-offset.normalize_or(Vec2::X));
            (normal, normal * (room / time - from_middle.length()))
        };
        let (normal, change) = if distance <= room {
            circle(HASTE)
        } else {
            let from_middle = relative - offset / HORIZON;
            let along = from_middle.dot(offset);
            if along < 0.0 && along * along > room * room * from_middle.length_squared() {
                circle(HORIZON)
            } else {
                // The nearer side of the cone. Straight ahead it is the right one.
                let side = if offset.perp_dot(from_middle) < 0.0 { -1.0 } else { 1.0 };
                let sin = room / distance * side;
                let edge = Vec2::new((1.0 - sin * sin).max(0.0).sqrt(), sin).rotate(offset / distance);
                let normal = edge.perp() * side;
                (normal, normal * -relative.dot(normal))
            }
        };
        Self { point: velocity + change * other.share, normal }
    }

    fn is_right(&self, velocity: Vec2) -> bool {
        (velocity - self.point).dot(self.normal) >= 0.0
    }
}

/// The best velocity for somebody who wants to go in some direction, but not
/// through others.
pub fn avoid(velocity: Vec2, wanted: Vec2, max_speed: f32, others: &[Neighbour]) -> Vec2 {
    let wanted = wanted.clamp_length_max(max_speed);
    let halves: Vec<_> = others.iter().map(|other| Half::new(velocity, other)).collect();
    if halves.iter().all(|half| half.is_right(wanted)) {
        return wanted;
    }
    // All pass on the same side, or else some would wait for each other forever.
    let wanted = Vec2::from_angle(ASIDE).rotate(wanted);
    if let Some(best) = nearest(wanted, max_speed, &halves, 0.0) {
        return best;
    }
    // In a dense crowd nothing is right. Then all of them are wrong by the same
    // amount, which is as small as possible.
    let mut best = Vec2::ZERO;
    let missing = |half: &Half| (half.point - best).dot(half.normal);
    let (mut low, mut high) = (0.0, halves.iter().map(missing).fold(0.0, f32::max));
    for _ in 0..12 {
        let middle = (low + high) * 0.5;
        match nearest(wanted, max_speed, &halves, middle) {
            Some(found) => (best, high) = (found, middle),
            None => low = middle,
        }
    }
    best
}

/// The velocity closest to the wanted one that is on the right side of all
/// lines, or at least not farther than `slack` on the wrong one. Seidel's way
/// to solve a linear program, with one line after another.
fn nearest(wanted: Vec2, max_speed: f32, halves: &[Half], slack: f32) -> Option<Vec2> {
    let mut best = wanted;
    for (index, half) in halves.iter().enumerate() {
        let point = half.point - half.normal * slack;
        if (best - point).dot(half.normal) >= -1.0e-3 {
            continue;
        }
        // It has to be on this very line then.
        let along = half.normal.perp();
        let middle = -point.dot(along);
        let inside = max_speed * max_speed - (point + along * middle).length_squared();
        if inside < 0.0 {
            return None;
        }
        let (mut low, mut high) = (middle - inside.sqrt(), middle + inside.sqrt());
        for other in &halves[..index] {
            let rise = along.dot(other.normal);
            let missing = (other.point - other.normal * slack - point).dot(other.normal);
            match () {
                () if rise.abs() < 1.0e-5 && missing > 1.0e-3 => return None,
                () if rise.abs() < 1.0e-5 => {}
                () if rise > 0.0 => low = low.max(missing / rise),
                () => high = high.min(missing / rise),
            }
        }
        if low > high {
            return None;
        }
        best = point + along * (wanted - point).dot(along).clamp(low, high);
    }
    Some(best)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Someone {
        place: Vec2,
        velocity: Vec2,
        goal: Vec2,
    }

    const RADIUS: f32 = 42.0;
    const SPEED: f32 = 600.0;

    /// Goes on until everybody is there, and returns how close two came.
    fn walk(all: &mut [Someone], seconds: f32) -> f32 {
        let mut closest = f32::MAX;
        for _ in 0..(seconds * 60.0) as usize {
            let next: Vec<_> = all
                .iter()
                .map(|one| {
                    let is_near =
                        |other: &&Someone| !std::ptr::eq(one, *other) && other.place.distance(one.place) < 500.0;
                    let others = all.iter().filter(is_near);
                    let others = others.map(|other| Neighbour {
                        offset: other.place - one.place,
                        velocity: other.velocity,
                        room: RADIUS * 2.0 + 4.0,
                        share: 0.5,
                    });
                    let wanted = ((one.goal - one.place) * 4.0).clamp_length_max(SPEED);
                    avoid(one.velocity, wanted, SPEED, &others.collect::<Vec<_>>())
                })
                .collect();
            for (one, velocity) in all.iter_mut().zip(next) {
                one.velocity = velocity;
                one.place += velocity / 60.0;
            }
            for (index, one) in all.iter().enumerate() {
                let distances = all[index + 1..].iter().map(|other| other.place.distance(one.place));
                closest = distances.fold(closest, f32::min);
            }
        }
        closest
    }

    #[test]
    fn nobody_in_the_way_changes_nothing() {
        let wanted = Vec2::new(300.0, 100.0);
        assert_eq!(avoid(Vec2::ZERO, wanted, SPEED, &[]), wanted);
        let away = Neighbour { offset: Vec2::new(-200.0, 0.0), velocity: Vec2::ZERO, room: 88.0, share: 1.0 };
        assert_eq!(avoid(wanted, wanted, SPEED, &[away]), wanted);
        // Nobody can be faster than that.
        assert_eq!(avoid(Vec2::ZERO, Vec2::X * 900.0, SPEED, &[away]), Vec2::X * SPEED);
    }

    #[test]
    fn who_stands_in_the_way_is_passed() {
        let still = Neighbour { offset: Vec2::new(200.0, 5.0), velocity: Vec2::ZERO, room: 88.0, share: 1.0 };
        let velocity = avoid(Vec2::X * SPEED, Vec2::X * SPEED, SPEED, &[still]);
        assert!(velocity.x > 100.0 && velocity.y.abs() > 50.0, "{velocity}");
        // If two are too close they get apart again.
        let near = Neighbour { offset: Vec2::new(60.0, 0.0), ..still };
        assert!(avoid(Vec2::ZERO, Vec2::X * SPEED, SPEED, &[near]).x < -100.0);
    }

    #[test]
    fn many_change_places_without_running_into_each_other() {
        for count in [2, 3, 8, 20] {
            let place = |index: usize| Vec2::from_angle(index as f32 / count as f32 * std::f32::consts::TAU) * 800.0;
            let someone = |index| Someone { place: place(index), velocity: Vec2::ZERO, goal: -place(index) };
            let mut all: Vec<_> = (0..count).map(someone).collect();
            let closest = walk(&mut all, 8.0);
            assert!(closest > RADIUS * 2.0 - 2.0, "{count}: they came within {closest} cm");
            let farthest = all.iter().map(|one| one.place.distance(one.goal)).fold(0.0, f32::max);
            assert!(farthest < 20.0, "{count}: one is still {farthest} cm away");
        }
    }
}
