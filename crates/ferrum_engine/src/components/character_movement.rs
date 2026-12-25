use ferrum_core::{Reader, Rotator, Vec3, Writer, math::turn_towards};
use ferrum_navigation::Walker;
use ferrum_object::{Object, Pack};
use ferrum_physics::{BodyId, DEFAULT_GRAVITY_Z, Except, Hit, PhysicsScene, Shape};

use crate::{ActorId, Component, ComponentId, Ctx, TickGroup, components::Capsule, errands::Gait};

/// Distance kept from every surface, so that the next sweep never starts inside it.
const SKIN: f32 = 0.1;
/// Height at which a walking capsule hovers. Keeps seams in the floor from
/// catching it.
const FLOOR_GAP: f32 = 2.0;
/// Longer frames are simulated in several steps.
const MAX_STEP_TIME: f32 = 1.0 / 30.0;
/// How many surfaces one move can bounce off.
const MAX_BOUNCES: usize = 4;
const TERMINAL_SPEED: f32 = 4000.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MovementMode {
    Walking,
    #[default]
    Falling,
}

/// What the character is doing right now, as opposed to how it is set up.
/// Opaque; use the methods of [`CharacterMovement`].
#[derive(Default)]
pub struct MovementState {
    velocity: Vec3,
    mode: MovementMode,
    input: Vec3,
    /// How fast it wants to be, from 0 to 1.
    effort: f32,
    acceleration: Vec3,
    wants_jump: bool,
    /// To whom it turns, after it has got there.
    face: Option<ActorId>,
    /// Steps aside for others who are on their way somewhere, instead of
    /// running into them.
    yielding: bool,
    floor: Option<Floor>,
}

impl Pack for MovementState {
    fn pack(&self, out: &mut Writer) {
        out.flag(self.mode == MovementMode::Walking);
        self.velocity.pack(out);
    }

    fn unpack(&mut self, input: &mut Reader) -> Option<()> {
        self.mode = if input.flag()? { MovementMode::Walking } else { MovementMode::Falling };
        self.floor = None;
        self.velocity.unpack(input)
    }

    fn is_near(a: &[u8], b: &[u8]) -> bool {
        let read = |bytes| {
            let mut state = Self::default();
            state.unpack(&mut Reader::new(bytes)).map(|()| state)
        };
        match (read(a), read(b)) {
            (Some(a), Some(b)) => a.mode == b.mode && a.velocity.distance(b.velocity) < 1.0,
            _ => a == b,
        }
    }
}

/// Walks, jumps, climbs steps and slides along walls. Moves the owner's
/// [`Capsule`], which must be the root component.
///
/// The defaults are those of Unreal's `CharacterMovementComponent`.
#[derive(Object)]
pub struct CharacterMovement {
    #[property(category = "Walking", min = 0.0)]
    pub max_walk_speed: f32,
    #[property(category = "General", min = 0.0)]
    pub max_acceleration: f32,
    /// How firmly the feet grip: higher turns and stops faster.
    #[property(category = "Walking", min = 0.0)]
    pub ground_friction: f32,
    #[property(category = "Walking", min = 0.0)]
    pub braking_friction_factor: f32,
    #[property(category = "Walking", min = 0.0)]
    pub braking_deceleration: f32,
    #[property(category = "Walking", min = 0.0)]
    pub max_step_height: f32,
    /// Steepest slope in degrees that can be walked on.
    #[property(category = "Walking", min = 0.0, max = 90.0)]
    pub walkable_floor_angle: f32,
    /// How deep it jumps down on its way somewhere, if that is shorter.
    #[property(category = "Walking", min = 0.0)]
    pub max_drop: f32,
    /// Upward speed at the start of a jump.
    #[property(category = "Jumping", min = 0.0)]
    pub jump_z_velocity: f32,
    /// Fraction of the acceleration available in the air.
    #[property(category = "Jumping", min = 0.0, max = 1.0)]
    pub air_control: f32,
    #[property(category = "General")]
    pub gravity_scale: f32,
    /// Turn towards the direction of the input.
    #[property(category = "Rotation")]
    pub orient_rotation_to_movement: bool,
    /// Turning speed in degrees per second.
    #[property(category = "Rotation", min = 0.0)]
    pub rotation_rate: f32,
    /// False while a ragdoll takes over the body.
    #[property(category = "Physics")]
    pub enabled: bool,
    /// Strongest push against physics objects, in kg·cm/s².
    #[property(category = "Physics", min = 0.0)]
    pub push_force: f32,
    #[doc(hidden)]
    #[state]
    pub state: MovementState,
}

impl Default for CharacterMovement {
    fn default() -> Self {
        Self {
            max_walk_speed: 600.0,
            max_acceleration: 2048.0,
            ground_friction: 8.0,
            braking_friction_factor: 2.0,
            braking_deceleration: 2048.0,
            max_step_height: 45.0,
            walkable_floor_angle: 44.765,
            max_drop: 200.0,
            jump_z_velocity: 420.0,
            air_control: 0.05,
            gravity_scale: 1.0,
            orient_rotation_to_movement: false,
            rotation_rate: 360.0,
            push_force: 300_000.0,
            enabled: true,
            state: MovementState::default(),
        }
    }
}

impl CharacterMovement {
    /// Asks to move in a world direction this frame. Requests add up and their
    /// combined length is capped at 1.
    pub fn add_input(&mut self, direction: Vec3) {
        self.state.input += direction;
    }

    /// Jumps this frame if standing on something.
    pub fn jump(&mut self) {
        self.state.wants_jump = true;
    }

    /// Throws the character, for example off a jump pad.
    pub fn launch(&mut self, velocity: Vec3) {
        self.state.velocity = velocity;
        self.state.mode = MovementMode::Falling;
    }

    /// What it can do, for finding ways.
    pub(crate) fn walker(&self, radius: f32, half_height: f32) -> Walker {
        Walker {
            radius,
            half_height: half_height.max(radius),
            step_height: self.max_step_height,
            slope: self.walkable_floor_angle,
            drop: self.max_drop,
        }
    }

    pub fn velocity(&self) -> Vec3 {
        self.state.velocity
    }

    /// Where it would go now if nothing was in the way.
    pub(crate) fn wanted_velocity(&self) -> Vec3 {
        self.state.acceleration.normalize_or_zero() * self.max_walk_speed * self.state.effort
    }

    pub fn mode(&self) -> MovementMode {
        self.state.mode
    }

    pub fn is_falling(&self) -> bool {
        self.state.mode == MovementMode::Falling
    }

    /// What carries the character along, if it stands on something that game
    /// code moves: the body and the actor that has it.
    pub(crate) fn carrier(&self) -> Option<(BodyId, u64)> {
        let floor = self.state.floor.as_ref()?;
        (self.state.mode == MovementMode::Walking && !floor.is_dynamic).then_some((floor.body, floor.owner))
    }

    fn walk(&mut self, body: &mut Body, dt: f32) {
        self.state.velocity.z = 0.0;
        self.state.velocity = self.ground_velocity(dt);

        let mut carried = Vec3::ZERO;
        let mut floor_normal = Vec3::Z;
        if let Some(floor) = self.state.floor {
            floor_normal = floor.normal;
            if !floor.is_dynamic && body.is_carried {
                carried = body.physics.velocity_at(floor.body, body.position - Vec3::Z * body.half_height);
                body.advance(carried * dt);
            }
        }

        let start = body.position;
        let mut delta = self.state.velocity * dt;
        let mut previous_wall = None;
        for _ in 0..MAX_BOUNCES {
            if delta.length_squared() < 1e-6 {
                break;
            }
            // Follow the slope while keeping the horizontal speed.
            let climb = -(floor_normal.x * delta.x + floor_normal.y * delta.y) / floor_normal.z;
            let Some((hit, unused)) = body.advance(delta.with_z(climb)) else { break };
            delta = unused.with_z(0.0);
            self.push(body.physics, &hit, dt);
            if hit.normal.z >= body.walkable_z {
                floor_normal = hit.normal;
                continue;
            }
            if body.step_up(delta, self.max_step_height) {
                break;
            }
            let wall = hit.normal.with_z(0.0).normalize_or_zero();
            delta = slide(delta, wall, previous_wall);
            previous_wall = Some(wall);
        }
        // Whatever was blocked is lost, so walking into a wall stops the character.
        self.state.velocity = (body.position - start).with_z(0.0) / dt;

        self.state.floor = body.find_floor(self.max_step_height + FLOOR_GAP);
        match self.state.floor {
            Some(floor) => body.settle(&floor),
            None => {
                self.state.mode = MovementMode::Falling;
                self.state.velocity += carried;
            }
        }
    }

    fn fall(&mut self, body: &mut Body, dt: f32) {
        let before = self.state.velocity;
        let mut lateral = before.with_z(0.0);
        let limit = self.max_walk_speed.max(lateral.length());
        lateral = (lateral + self.state.acceleration * self.air_control * dt).clamp_length_max(limit);
        let vertical = before.z + DEFAULT_GRAVITY_Z * self.gravity_scale * dt;
        self.state.velocity = lateral.with_z(vertical.max(-TERMINAL_SPEED));

        // The average of both velocities is exact for constant gravity, so the
        // height of a jump does not depend on the frame rate.
        let mut delta = (before + self.state.velocity) * 0.5 * dt;
        let mut previous = None;
        for _ in 0..MAX_BOUNCES {
            let Some((hit, unused)) = body.advance(delta) else { return };
            let feet = body.position.z - (body.half_height - body.radius);
            if delta.z <= 0.0 && hit.point.z < feet && body.surface_normal(&hit).z >= body.walkable_z {
                self.state.mode = MovementMode::Walking;
                self.state.velocity.z = 0.0;
                self.state.floor = body.find_floor(FLOOR_GAP * 2.0);
                if let Some(floor) = self.state.floor {
                    body.settle(&floor);
                }
                return;
            }
            self.push(body.physics, &hit, dt);
            delta = slide(unused, hit.normal, previous);
            self.state.velocity = slide(self.state.velocity, hit.normal, previous);
            previous = Some(hit.normal);
        }
    }

    /// Velocity on the ground after accelerating, turning or braking for `dt`.
    fn ground_velocity(&self, dt: f32) -> Vec3 {
        let mut velocity = self.state.velocity;
        let speed = velocity.length();
        let idle = self.state.acceleration == Vec3::ZERO;
        // Whoever only touches the stick wants to go slowly.
        let wanted_speed = self.max_walk_speed * self.state.effort;
        let too_fast = speed > wanted_speed * 1.01;
        if idle || too_fast {
            // Exact solution of v' = -friction * v - braking, so that stopping
            // distances do not depend on the frame rate either.
            let friction = self.ground_friction * self.braking_friction_factor;
            let braking = self.braking_deceleration;
            let mut slower = if friction > 0.0 {
                (speed + braking / friction) * (-friction * dt).exp() - braking / friction
            } else {
                speed - braking * dt
            };
            if !idle {
                slower = slower.max(wanted_speed);
            }
            velocity = velocity.normalize_or_zero() * slower.max(0.0);
        }
        if idle {
            return velocity;
        }
        let limit = wanted_speed.max(velocity.length());
        let wanted = self.state.acceleration.normalize_or_zero() * velocity.length();
        velocity += (wanted - velocity) * (1.0 - (-self.ground_friction * dt).exp());
        (velocity + self.state.acceleration * dt).clamp_length_max(limit)
    }

    /// Shoves a physics object until it moves as fast as the character does.
    fn push(&self, physics: &mut PhysicsScene, hit: &Hit, dt: f32) {
        let forward = -hit.normal.with_z(0.0).normalize_or_zero();
        let closing = (self.state.velocity - physics.velocity_at(hit.body, hit.point)).dot(forward);
        if !hit.is_dynamic || closing <= 0.0 {
            return;
        }
        let impulse = (closing * physics.mass(hit.body)).min(self.push_force * dt);
        // Push at the object's own height, so it slides rather than tips over.
        let height = physics.pose(hit.body).map_or(hit.point.z, |(position, _)| position.z);
        physics.add_impulse_at(hit.body, forward * impulse, hit.point.with_z(height));
    }
}

impl Component for CharacterMovement {
    fn tick_group(&self) -> Option<TickGroup> {
        Some(TickGroup::PrePhysics)
    }

    fn tick(&mut self, ctx: &mut Ctx, _this: ComponentId, dt: f32) {
        if !self.enabled {
            return;
        }
        let Some(capsule) = ctx.world.component::<Capsule>(ctx.world.root_component(ctx.actor).cast()) else {
            return;
        };
        let (radius, half_height) = (capsule.radius, capsule.half_height.max(capsule.radius));
        let mut transform = ctx.transform();
        let mut input = std::mem::take(&mut self.state.input).with_z(0.0).clamp_length_max(1.0);
        let mut yielding = false;
        if input == Vec3::ZERO {
            // Nobody leads it, but it may be on its way somewhere.
            let walker = self.walker(radius, half_height);
            let gait = Gait { walker, max_speed: self.max_walk_speed, velocity: self.state.velocity, dt };
            let step = ctx.world.next_step(ctx.actor, &gait);
            input = step.way;
            self.state.face = step.face.or(self.state.face);
            yielding = ctx.world.is_walking(ctx.actor);
        }
        if yielding || self.state.yielding {
            self.state.yielding = yielding;
            ctx.world.set_yielding(ctx.actor, yielding);
        }
        self.state.effort = input.length();
        self.state.acceleration = input * self.max_acceleration;

        if std::mem::take(&mut self.state.wants_jump) && self.state.mode == MovementMode::Walking {
            self.state.velocity.z = self.jump_z_velocity;
            self.state.mode = MovementMode::Falling;
        }

        let is_carried = !ctx.world.is_replaying();
        let mut body = Body {
            physics: &mut ctx.world.physics,
            except: Except { owner: Some(ctx.actor.to_bits()), yielding },
            radius,
            half_height,
            walkable_z: self.walkable_floor_angle.to_radians().cos(),
            position: transform.translation,
            is_carried,
        };
        body.escape();
        if self.state.mode == MovementMode::Walking && self.state.floor.is_none() {
            // Another computer has told where it walks, but not on what.
            self.state.floor = body.find_floor(self.max_step_height + FLOOR_GAP);
        }
        let mut left = dt;
        while left > 1e-5 {
            let step = left.min(MAX_STEP_TIME);
            left -= step;
            match self.state.mode {
                MovementMode::Walking => self.walk(&mut body, step),
                MovementMode::Falling => self.fall(&mut body, step),
            }
        }
        transform.translation = body.position;

        let mut ahead = input;
        if input != Vec3::ZERO {
            self.state.face = None;
        } else if let Some(other) = self.state.face {
            ahead = (ctx.world.actor_transform(other).translation - transform.translation).with_z(0.0);
        }
        if self.orient_rotation_to_movement && ahead != Vec3::ZERO {
            let wanted = Rotator::from_direction(ahead).yaw;
            let yaw = turn_towards(transform.rotator().yaw, wanted, self.rotation_rate * dt);
            transform.rotation = Rotator::from_yaw(yaw).to_quat();
            if (yaw - wanted).abs() < 0.1 {
                self.state.face = None;
            }
        }
        ctx.set_transform(transform);
    }

    fn teleported(&mut self) {
        self.state = MovementState { yielding: self.state.yielding, ..MovementState::default() };
    }
}

/// What the character stands on.
#[derive(Clone, Copy, Debug)]
struct Floor {
    /// Normal of the walkable face, even when standing on its edge.
    normal: Vec3,
    gap: f32,
    /// Height of the contact point.
    height: f32,
    body: BodyId,
    /// The actor that the body belongs to.
    owner: u64,
    is_dynamic: bool,
}

/// The capsule while it is being moved around.
struct Body<'a> {
    physics: &'a mut PhysicsScene,
    /// The character itself, and others that get out of its way.
    except: Except,
    radius: f32,
    half_height: f32,
    walkable_z: f32,
    position: Vec3,
    /// What it stands on takes it along. While the past is done over, that
    /// stays where it is.
    is_carried: bool,
}

impl Body<'_> {
    fn shape(&self) -> Shape {
        Shape::Capsule { radius: self.radius, half_height: self.half_height }
    }

    /// Moves until something is in the way. Returns what was hit and the part
    /// of `delta` that is left.
    fn advance(&mut self, delta: Vec3) -> Option<(Hit, Vec3)> {
        let length = delta.length();
        if length < 1e-4 {
            return None;
        }
        let Some(hit) = self.physics.sweep(self.shape(), self.position, delta, self.except) else {
            self.position += delta;
            return None;
        };
        let direction = delta / length;
        // Stop early enough to stay SKIN away from the surface itself.
        let closing = -direction.dot(hit.normal);
        let travel = (hit.distance - SKIN / closing.max(0.1)).clamp(0.0, length);
        self.position += direction * travel;
        // From right at the surface even a sweep along it gets nowhere.
        let gap = hit.distance * closing;
        if gap < SKIN * 0.5 {
            let away = self.position + hit.normal * (SKIN - gap);
            if self.physics.push_out(self.shape(), away, self.except).is_none() {
                self.position = away;
            }
        }
        Some((hit, delta * (1.0 - travel / length)))
    }

    /// Leaves whatever moved into the capsule since the last frame.
    fn escape(&mut self) {
        for _ in 0..MAX_BOUNCES {
            let Some(push) = self.physics.push_out(self.shape(), self.position, self.except) else { return };
            self.position += push + push.normalize_or_zero() * SKIN;
        }
    }

    /// The normal of the face that was hit. A capsule touches the edge of a
    /// step at a slant, but what matters for walking is the face on top of it.
    fn surface_normal(&self, hit: &Hit) -> Vec3 {
        if hit.normal.z >= self.walkable_z {
            return hit.normal;
        }
        let inward = -hit.normal.with_z(0.0).normalize_or_zero();
        let above = hit.point + inward * 0.5 + Vec3::Z * 2.0;
        match self.physics.line_trace(above, above - Vec3::Z * 4.0, self.except.owner) {
            Some(face) if !face.started_inside => face.normal,
            _ => hit.normal,
        }
    }

    fn find_floor(&self, reach: f32) -> Option<Floor> {
        // A little thinner than the capsule, so that a wall it touches does not
        // count as something to stand on.
        let probe = Shape::Capsule { radius: self.radius * 0.95, half_height: self.half_height };
        let hit = self.physics.sweep(probe, self.position, -Vec3::Z * reach, self.except)?;
        let normal = self.surface_normal(&hit);
        (normal.z >= self.walkable_z).then_some(Floor {
            normal,
            gap: hit.distance,
            height: hit.point.z,
            body: hit.body,
            owner: hit.owner,
            is_dynamic: hit.is_dynamic,
        })
    }

    /// Hovers at the usual height above the floor.
    fn settle(&mut self, floor: &Floor) {
        let correction = FLOOR_GAP - floor.gap;
        if correction.abs() > 0.05 {
            self.advance(Vec3::Z * correction);
        }
    }

    /// Tries to get past an obstacle by going up, forward and down again.
    /// Leaves the capsule where it was if that does not work out.
    fn step_up(&mut self, forward: Vec3, max_height: f32) -> bool {
        if max_height <= 0.0 || forward.length_squared() < 1e-6 {
            return false;
        }
        let start = self.position;
        self.advance(Vec3::Z * max_height);
        self.advance(forward);
        let progress = (self.position - start).with_z(0.0).length();
        self.advance(-Vec3::Z * (self.position.z - start.z + FLOOR_GAP));

        // Measured from the ground to the contact point. Measuring how far the
        // capsule rose instead would let it creep up tall ledges bit by bit.
        let ground = start.z - self.half_height - FLOOR_GAP;
        let climbed = self.position.z - start.z;
        let landed = self.find_floor(FLOOR_GAP * 2.0).is_some_and(|floor| floor.height - ground <= max_height);
        let useful = progress > forward.length() * 0.5 || climbed > 1.0;
        if !(landed && useful) {
            self.position = start;
        }
        landed && useful
    }
}

/// Removes the part of `delta` that goes into a surface. In a corner between
/// two surfaces, only movement along their common edge is left.
fn slide(delta: Vec3, normal: Vec3, previous: Option<Vec3>) -> Vec3 {
    let along = delta - normal * delta.dot(normal).min(0.0);
    match previous {
        Some(other) if along.dot(other) < -1e-4 => {
            let edge = normal.cross(other).normalize_or_zero();
            edge * delta.dot(edge)
        }
        _ => along,
    }
}
