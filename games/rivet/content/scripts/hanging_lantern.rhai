// A lantern on a rope, which swings in the wind. It catches fire in the evening,
// when the beacon burns.

// The host says when it burns, and every computer makes it flicker.
const RUNS_AT_GUESTS = true;

// Of the rope, in cm.
let length = limited(100.0, 10.0, 1000.0);
let strength = limited(16.0, 0.0, 200.0);
// Seconds after the beacon.
let patience = limited(3.0, 0.0, 600.0);
let wind = limited(1.0, 0.0, 20.0);
let is_lit = false;
let lit_sound = sound("sounds/lantern.ron");
let _glow = 0.0;
let _waits = false;

const FIRE = color(1, 0.5, 0.16);
const FLAME = vec3(0, 0, -42);

fn construct() {
    this.add("StaticMesh", "Lantern", #{
        mesh: "models/hanging_lantern.ron", movable: true, simulate_physics: true, mass_kg: 4.0,
    });
    this.add("PointLight", "Light", #{ location: FLAME, color: FIRE, intensity: 0, attenuation_radius: 1100, source_radius: 9 });
    this.add("Particles", "Flame", #{ effect: "effects/lantern.ron", location: FLAME, active: false });
    this.add("PhysicsConstraint", "Rope", #{
        kind: "rope", location: vec3(0, 0, this.length), damping: 0.25, thickness: 1.5, color: color(0.16, 0.1, 0.06),
    });
}

fn begin_play() {
    if this.is_lit { this._glow = 1.0; }
}

fn tick(dt) {
    let moment = time() + this.location.x * 0.01;
    if !is_guest() {
        let gust = sin(moment * 0.9) * sin(moment * 0.31 + 1);
        this.push(vec3(0.5, 1, 0) * (gust * 90 * this.wind * dt * 4));
        if !this.is_lit && !this._waits && count("Ember") == 0 {
            this._waits = true;
            this.after(this.patience, "light_up");
        }
    }
    if !this.is_lit { return; }
    if this._glow == 0 { play_sound(this.lit_sound, this.Light.world_location); }
    this._glow = damp(this._glow, 1, 2.5, dt);
    this.Light.intensity = this.strength * this._glow * (1 + 0.08 * sin(moment * 11) * sin(moment * 7.3));
    this.Flame.active = true;
}

fn light_up() {
    this.is_lit = true;
}
