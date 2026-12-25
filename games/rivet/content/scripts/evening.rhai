// Turns day into evening once the last ember is found, and much later into a
// night with a moon.

// Where the sun goes first.
let sunset = rotator(-7, 128, 0);
// Of the sun, in the evening.
let warmth = color(1, 0.8, 0.6);
// How much longer the camera has to look then, in stops.
let exposure = limited(1.9, -4.0, 6.0);
// Seconds until the sun is there.
let duration = limited(14.0, 0.1, 600.0);
// Seconds that it stays there.
let evening = limited(45.0, 0.0, 3600.0);
// Seconds from then on until the moon is up.
let nightfall = limited(50.0, 0.1, 3600.0);
let moon = rotator(-32, 155, 0);
let moonlight = color(0.62, 0.76, 1);
let moon_strength = limited(0.35, 0.0, 10.0);
let night_exposure = limited(2.6, -4.0, 6.0);
let _since = -1.0;
let _noon = ();

// Part of the night during which the sun goes down. The moon has the rest.
const DUSK = 0.5;

fn begin_play() {
    this._noon = #{};
    let sun = actor("Sun");
    let look = actor("Look");
    this._noon.rotation = sun.rotation;
    this._noon.color = sun.Light.color;
    this._noon.intensity = sun.Light.intensity;
    this._noon.exposure = look.Settings.exposure_compensation;
}

fn tick(dt) {
    if this._since < 0 {
        if count("Ember") > 0 { return; }
        this._since = time();
    }
    let since = time() - this._since;
    let night = (since - this.duration - this.evening) / this.nightfall;
    if night > 1.02 { return; }
    let share = smoothstep(0, this.duration, since);
    let light = #{
        rotation: lerp(this._noon.rotation, this.sunset, share),
        color: lerp(this._noon.color, this.warmth, share),
        intensity: this._noon.intensity,
        exposure: lerp(this._noon.exposure, this.exposure, share),
    };
    if night > 0 {
        let down = clamp(night / DUSK, 0, 1);
        light.exposure = lerp(this.exposure, this.night_exposure, smoothstep(0, 1, down));
        light.rotation = this.sunset + rotator(11 * down, 6 * down, 0);
        if night > DUSK {
            light.rotation = this.moon;
            light.color = this.moonlight;
            light.intensity = this.moon_strength * lerp(0.25, 1.0, smoothstep(DUSK, 0.9, night));
        }
    }
    let sun = actor("Sun");
    sun.rotation = light.rotation;
    sun.Light.color = light.color;
    sun.Light.intensity = light.intensity;
    let look = actor("Look");
    look.Settings.exposure_compensation = light.exposure;
}
