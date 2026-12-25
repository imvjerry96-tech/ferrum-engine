// A street lamp that catches fire as the lamplighter walks by.

// The host says which ones burn, and every computer makes them flicker.
const RUNS_AT_GUESTS = true;

// How close the player has to come, in cm.
let nearness = limited(340.0, 50.0, 2000.0);
// Of the light, once it burns.
let strength = limited(20.0, 0.0, 200.0);
let is_lit = false;
let lit_sound = sound("sounds/lantern.ron");
let _glow = 0.0;
let _shift = 0.0;

const FIRE = color(1, 0.5, 0.16);
const FLAME = vec3(60, 0, 222);

fn construct() {
    this.add("StaticMesh", "Post", #{ mesh: "models/lantern.ron" });
    this.add("PointLight", "Light", #{
        location: FLAME, color: FIRE, intensity: 0, attenuation_radius: 1300, source_radius: 9,
    });
    this.add("Particles", "Flame", #{ effect: "effects/lantern.ron", location: FLAME, active: false });
}

fn begin_play() {
    this._shift = random(0, 100);
    if this.is_lit { this._glow = 1.0; }
}

fn tick(dt) {
    if !this.is_lit {
        let guest = player();
        if is_guest() || guest == () || this.distance(guest) > this.nearness { return; }
        this.is_lit = true;
        this.tell_everybody();
    }
    if this._glow == 0 { play_sound(this.lit_sound, this.Light.world_location); }
    this._glow = damp(this._glow, 1, 2.5, dt);
    let moment = time() + this._shift;
    let flicker = 1 + 0.08 * sin(moment * 11) * sin(moment * 7.3) + 0.05 * sin(moment * 23);
    this.Light.intensity = this.strength * this._glow * flicker;
    this.Flame.active = true;
}

// The interface shows for a while how many there are and how many burn.
fn tell_everybody() {
    let lamps = actors("scripts/lantern.rhai");
    let lit = lamps.filter(|lamp| lamp.is_lit).len();
    ui_set("lamps.total", lamps.len());
    ui_set("lamps.lit", lit);
    ui_set("lamps.moment", time());
    ui_set("lamps.show", true);
    this.after(5, "hide_number");
    if lit == lamps.len() {
        // The whole road is lit.
        let above = this.location + vec3(0, 0, 500);
        spawn_effect("effects/fireworks.ron", above);
        play_sound("sounds/fireworks.ron", above + vec3(0, 0, 600));
    }
}

fn hide_number() {
    // Another lamp may have been lit since then.
    if time() - ui_get("lamps.moment") > 4.9 { ui_set("lamps.show", false); }
}
