// The lens of the lighthouse: two beams that go round once the beacon burns.

// Every computer turns it by itself, always to the same place.
const RUNS_AT_GUESTS = true;

// Degrees per second.
let speed = limited(20.0, 0.0, 360.0);
let strength = limited(700.0, 0.0, 10000.0);
// Seconds until the beams are as bright as they get.
let patience = limited(12.0, 0.1, 600.0);
let _share = 0.0;

fn construct() {
    this.add("Scene", "Middle");
    for i in 0..2 {
        this.add("SpotLight", `Beam${i + 1}`, #{
            rotation: rotator(-1.2, 180 * i, 0), color: color(1, 0.7, 0.38), intensity: 0, visible: false,
            attenuation_radius: 9000, source_radius: 12, inner_cone_angle: 1.6, outer_cone_angle: 4.2,
            volumetric_scattering_intensity: 16.0,
        });
    }
}

fn tick(dt) {
    if this._share == 0 && count("Ember") > 0 { return; }
    this._share = min(1.0, this._share + dt / this.patience);
    this.rotation.yaw = (time() * this.speed) % 360;
    for beam in [this.Beam1, this.Beam2] {
        beam.visible = true;
        beam.intensity = this.strength * smoothstep(0, 1, this._share);
    }
}
