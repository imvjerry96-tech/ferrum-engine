//! The first Hunter: a capsule that walks, jumps and sprints, with the
//! camera on a spring arm behind it. Placeholder body until Phase 8 art.

use ferrum_engine::{
    Actor, Ctx, Handle, Object, Rotator, Transform, Vec3,
    components::{Camera, Capsule, CharacterMovement, SpringArm, StaticMesh},
};

/// A jump pressed slightly too early still counts on landing.
const JUMP_MEMORY: f32 = 0.12;

/// Half the collision capsule's cylinder, and its radius.
const HALF_HEIGHT: f32 = 80.0;
const RADIUS: f32 = 34.0;

/// One of the six Hunters on the board.
#[derive(Object)]
pub struct Hunter {
    #[property(category = "Movement", min = 0.0)]
    walk_speed: f32,
    #[property(category = "Movement", min = 0.0)]
    sprint_speed: f32,
    /// Degrees per unit of mouse movement.
    #[property(category = "Input", min = 0.0)]
    look_sensitivity: f32,

    movement: Handle<CharacterMovement>,
    capsule: Handle<Capsule>,
    #[state]
    jump_pressed: f32,
}

impl Default for Hunter {
    fn default() -> Self {
        Self {
            walk_speed: 480.0,
            sprint_speed: 760.0,
            look_sensitivity: 0.1,
            movement: Handle::default(),
            capsule: Handle::default(),
            jump_pressed: 0.0,
        }
    }
}

impl Actor for Hunter {
    fn construct(&mut self, ctx: &mut Ctx) {
        let capsule = ctx.add(
            "Capsule",
            Capsule { radius: RADIUS, half_height: HALF_HEIGHT, collides: true },
        );
        self.capsule = capsule;
        let root = capsule.cast();
        self.movement = ctx.add(
            "Movement",
            CharacterMovement {
                max_walk_speed: self.walk_speed,
                jump_z_velocity: 660.0,
                air_control: 0.4,
                orient_rotation_to_movement: true,
                rotation_rate: 720.0,
                ..Default::default()
            },
        );
        let arm = SpringArm {
            target_arm_length: 420.0,
            use_pawn_control_rotation: true,
            lag_speed: 14.0,
            ..Default::default()
        };
        let arm = ctx.attach("Arm", arm, root, Transform::at(Vec3::Z * 55.0)).cast();
        ctx.attach("Camera", Camera { field_of_view: 80.0 }, arm, Transform::IDENTITY);
        // The placeholder body: one capsule mesh, exactly the size of the
        // collision, until the Hunter class art lands in Phase 8.
        let body = StaticMesh { mesh: "models/hunter.ron".into(), ..Default::default() };
        ctx.attach("Body", body, root, Transform::IDENTITY);
    }

    fn player_input(&mut self, ctx: &mut Ctx, dt: f32) {
        let (steer, look, sprint, jump) = {
            let input = &ctx.world.input;
            (
                input.action("Move").value,
                input.action("Look").value,
                input.action("Sprint").active,
                input.action("Jump").started,
            )
        };
        self.jump_pressed = if jump { JUMP_MEMORY } else { self.jump_pressed - dt };

        ctx.world.player.add_look(look.x * self.look_sensitivity, -look.y * self.look_sensitivity);
        let heading = Rotator::from_yaw(ctx.world.player.control_rotation.yaw);
        let speed = if sprint { self.sprint_speed } else { self.walk_speed };
        let jumping = self.jump_pressed > 0.0;
        if let Some(movement) = ctx.get_mut(self.movement) {
            movement.max_walk_speed = speed;
            movement.add_input(heading.forward() * steer.y + heading.right() * steer.x);
            if jumping && !movement.is_falling() {
                movement.jump();
                self.jump_pressed = 0.0;
            }
        }
    }
}