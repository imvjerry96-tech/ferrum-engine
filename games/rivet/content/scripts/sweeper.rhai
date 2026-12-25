// Dusty sweeps the yard: from place to place, a little while at each. It stops
// to greet whoever stands before its brushes.

// It never goes farther from where it began, in cm.
let range = limited(1500.0, 0.0, 20000.0);
let speed = limited(130.0, 0.0, 1000.0);
let _home = vec3(0, 0, 0);
let _spins_until = 0.0;
let _greets_until = 0.0;
let _greeted = -100.0;
// Degrees that the wheels and the brushes have turned.
let _rolled = 0.0;
let _swept = 0.0;
let _neck = vec3(0, 0, 0);

fn construct() {
    this.add("Capsule", "Capsule", #{ radius: 38, half_height: 41 });
    this.add("CharacterMovement", "Walk", #{ orient_rotation_to_movement: true, rotation_rate: 150, max_walk_speed: this.speed, max_step_height: 20, max_drop: 20 });
    this.add("SkeletalMesh", "Body", #{ mesh: "models/sweeper.ron", motion: "models/sweeper.ron#Idle", location: vec3(0, 0, -42) });
    this.add("Particles", "Dust", #{ effect: "effects/sweep.ron", location: vec3(30, 0, -36), active: false });
    this.add("Speaker", "Brushes", #{ sound: "sounds/sweeper.ron", active: false });
}

fn begin_play() {
    this._home = this.location;
    this.every(0.25, "look_around");
    this.after(random(0.5, 2), "go_on");
}

fn go_on() {
    if this.is_walking || time() < this._greets_until { return; }
    for i in 0..6 {
        let place = this.random_place(1100);
        if place != () && place.distance(this._home) < this.range {
            this.walk_to(place);
            return;
        }
    }
    this.walk_to(this._home);
}

fn arrived() {
    this._spins_until = time() + random(2, 4);
    this.after(this._spins_until - time() + 0.4, "go_on");
}

fn gave_up() {
    this.after(1.5, "go_on");
}

fn look_around() {
    let guest = player();
    if guest == () || time() - this._greeted < 14 || this.distance(guest) > 260 || !this.sees(guest, 200) { return; }
    this._greeted = time();
    this._greets_until = time() + 2.2;
    this._spins_until = 0;
    this.stop_walking();
    this.Body.play_sound("sounds/sweeper_hello.ron");
    this.after(2.4, "go_on");
}

fn late_tick(dt) {
    let greets = time() < this._greets_until;
    let spins = time() < this._spins_until;
    let pace = vec3(this.velocity.x, this.velocity.y, 0).length();
    let busy = spins || pace > 20;
    if spins { this.rotation.yaw += 110 * dt; }

    this._rolled = wrap_degrees(this._rolled + pace * dt / 15 * 57.3);
    this._swept = wrap_degrees(this._swept + if busy { 520 * dt } else { 0 });
    for side in ["left", "right"] {
        let way = if side == "left" { 1 } else { -1 };
        let spun = if spins { this._swept * 0.4 * way } else { 0 };
        this.Body.turn(`${side}_wheel`, rotator(-this._rolled - spun, 0, 0));
        this.Body.turn(`${side}_brush`, rotator(0, this._swept * way, 0));
    }

    // The eye goes up to whoever it greets.
    let wanted = vec3(-8, 0, 0);
    let guest = player();
    if greets && guest != () {
        let way = rotation_of(guest.location + vec3(0, 0, 60) - this.location - vec3(0, 0, 25));
        wanted = rotator(clamp(way.pitch, -10, 38), clamp(wrap_degrees(way.yaw - this.rotation.yaw), -75, 75), 8 * sin(time() * 9));
    }
    this._neck = damp(this._neck, wanted, 9, dt);
    this.Body.turn("head", this._neck);
    this.Dust.active = busy;
    this.Brushes.active = busy;
    this.Brushes.pitch = if spins { 1.15 } else { 1.0 };
}
