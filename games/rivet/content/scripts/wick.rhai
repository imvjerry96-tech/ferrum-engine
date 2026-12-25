// Wick has no fire in its lantern. That is why it has taken an ember, which it
// carries on its funnel like a candle. It runs from everybody who comes close.
// Whoever takes the ember back has found a friend: Wick comes along, and gets
// some fire from the beacon in the end.

// The ember that it has taken, by name.
let ember = "EmberWick";
// It never goes farther from where it began, in cm.
let range = limited(1900.0, 0.0, 20000.0);
// How close somebody can come before it runs.
let shyness = limited(720.0, 0.0, 5000.0);
let run_speed = limited(640.0, 0.0, 2000.0);
// `shy`, `running`, `sad`, `friend`, or `glad` once its lantern burns.
let mood = "shy";
let _home = vec3(0, 0, 0);
let _pace = 0.0;
let _glow = 0.0;
let _seen = -100.0;

// Compared to the robot whose movements it has.
const SIZE = 0.62;
const FIRE = color(1, 0.5, 0.14);

fn construct() {
    this.add("Capsule", "Capsule", #{ radius: 22, half_height: 50 });
    this.add("CharacterMovement", "Walk", #{ orient_rotation_to_movement: true, rotation_rate: 640, max_walk_speed: 200 });
    this.add("SkeletalMesh", "Body", #{
        mesh: "models/wick.ron", motion: "motions/robot.ron", feet_on_ground: 1, location: vec3(0, 0, -51), scale: SIZE,
    });
    this.add("Socket", "Hips", #{ joint: "hips", parent: this.Body });
    this.add("StaticMesh", "Flame", #{
        parent: this.Hips, mesh: "Sphere", location: vec3(0, 0, 21), scale: vec3(0.11, 0.11, 0.17),
        color: FIRE, emissive: 4.0, collision: false, cast_shadow: false, visible: false,
    });
    this.add("PointLight", "Lantern", #{
        parent: this.Hips, location: vec3(30, 0, 24), color: FIRE, intensity: 0, attenuation_radius: 600, source_radius: 9,
    });
    this.add("Speaker", "Motor", #{ sound: "sounds/servo.ron", pitch: 1.4, volume: -8 });
}

fn begin_play() {
    this._home = this.location;
    this.every(0.2, "think");
}

fn think() {
    let guest = player();
    if this.mood == "glad" {
        if guest != () { this.come_along(guest); }
        return;
    }
    if count("Ember") == 0 {
        this.mood = "glad";
        this.Body.play("Cheer", "chest", 0.2);
        this.say("sounds/wick_glad.ron");
        spawn_effect("effects/ember_taken.ron", this.Hips.world_location);
        return;
    }
    if guest == () { return; }
    if this.mood == "shy" || this.mood == "running" {
        if actor(this.ember) == () { this.give_up(); return; }
        if this.distance(guest) < this.shyness { this.flee(guest); }
    }
    if this.mood == "friend" { this.come_along(guest); }
}

fn flee(guest) {
    let place = this.place_away_from(guest, 1500, this._home, this.range);
    if place == () { return; }
    this.Walk.max_walk_speed = this.run_speed;
    this.walk_to(place);
    this.mood = "running";
    if time() - this._seen > 6 { this.say("sounds/wick_fright.ron"); }
    this._seen = time();
}

// There it stands, without a light.
fn give_up() {
    this.stop_walking();
    this.mood = "sad";
    this.say("sounds/wick_sad.ron");
    this.after(2.4, "make_friends");
}

fn make_friends() {
    if this.mood != "sad" { return; }
    this.mood = "friend";
    this.say("sounds/wick_glad.ron");
}

fn come_along(guest) {
    // The farther behind, the faster.
    let gap = this.distance(guest);
    this.Walk.max_walk_speed = clamp(gap * 1.5, 160, 800);
    this.follow(guest, 210);
}

fn arrived() {
    if this.mood == "running" { this.mood = "shy"; }
}

fn gave_up() {
    if this.mood == "running" { this.mood = "shy"; }
}

fn late_tick(dt) {
    this._pace = damp(this._pace, vec3(this.velocity.x, this.velocity.y, 0).length(), 14, dt);
    this.Body.set("speed", this._pace / SIZE);
    this.Body.set("falling", if this.is_falling { 1 } else { 0 });
    this.Body.set("rising", if this.velocity.z > 0 { 1 } else { 0 });
    this.Motor.pitch = 1.3 + this._pace / 700;
    this.Body.turn("head", this.look(dt));

    // The ember floats above the funnel.
    let ember = actor(this.ember);
    if ember != () { ember.location = this.location + vec3(0, 0, 84); }

    if this.mood == "glad" { this._glow = damp(this._glow, 1, 1.5, dt); }
    this.Flame.visible = this._glow > 0.05;
    let moment = time() + 3;
    this.Lantern.intensity = 2.6 * this._glow * (1 + 0.08 * sin(moment * 11) * sin(moment * 7.3));
}

// Where its head turns: to whoever is near, or to the ground.
fn look(dt) {
    let guest = player();
    if this.mood == "sad" { return rotator(-28, 0, 0); }
    if guest == () || this.distance(guest) > 1400 { return rotator(0, 24 * sin(time() * 0.7), 0); }
    let way = rotation_of(guest.location - this.location - vec3(0, 0, 30));
    let aside = wrap_degrees(way.yaw - this.rotation.yaw);
    if aside > 130 || aside < -130 { return rotator(0, 0, 0); }
    rotator(clamp(way.pitch, -20, 30), clamp(aside, -70, 70), 0)
}

fn animation_event(name) {
    if name != "step" && name != "land" { return; }
    let step = play_sound("sounds/step.ron", this.location - vec3(0, 0, 48));
    step.pitch = 1.45;
    step.volume = -7;
}

fn say(file) {
    this.Body.play_sound(file);
}
