// Draws the rectangles of the user interface over the finished image. Colours
// are mixed the way the screen shows them, as on the web, and come multiplied
// with their opacity.

const SHADOW = 1u;
const PICTURE = 2u;

struct Quad {
    center: vec2f,
    extent: vec2f,
    turn: vec2f,
    slope: vec2f,
    radius: vec4f,
    color: vec4f,
    color_end: vec4f,
    border_color: vec4f,
    source: vec4f,
    clip: vec4f,
    hole: vec4f,
    clip_radius: f32,
    border: f32,
    blur: f32,
    backdrop: f32,
    kind: u32,
    layer: u32,
    unused: vec2u,
}

@group(1) @binding(0) var<storage, read> quads: array<Quad>;
@group(1) @binding(1) var atlas: texture_2d_array<f32>;
// The scene, already out of focus.
@group(1) @binding(2) var behind: texture_2d<f32>;

struct Corner {
    @builtin(position) position: vec4f,
    // From the middle, along the sides of the quad, in pixels.
    @location(0) place: vec2f,
    @location(1) @interpolate(flat) index: u32,
}

@vertex
fn vertex(@builtin(vertex_index) i: u32, @builtin(instance_index) index: u32) -> Corner {
    let quad = quads[index];
    let side = vec2f(f32(i & 1u), f32(i >> 1u)) * 2.0 - 1.0;
    // Edges are a pixel soft, shadows much more.
    let reach = select(1.0, quad.blur * 1.5 + 1.0, quad.kind == SHADOW);
    let place = side * (quad.extent + reach);
    let turned = vec2f(place.x * quad.turn.x - place.y * quad.turn.y, place.x * quad.turn.y + place.y * quad.turn.x);
    let clip = (quad.center + turned) / frame.shown_size * 2.0 - 1.0;
    return Corner(vec4f(clip.x, -clip.y, 0.0, 1.0), place, index);
}

// The radius of the corner that is closest, clockwise from the upper left.
fn nearest_radius(place: vec2f, radius: vec4f) -> f32 {
    let sides = select(radius.xw, radius.yz, place.x > 0.0);
    return select(sides.x, sides.y, place.y > 0.0);
}

// How much of a pixel is inside a box with round corners.
fn inside(place: vec2f, extent: vec2f, radius: vec4f, inset: f32) -> f32 {
    let r = nearest_radius(place, radius);
    let q = abs(place) - extent + r;
    let edge = min(max(q.x, q.y), 0.0) + length(max(q, vec2f())) - r;
    return saturate(0.5 - edge - inset);
}

// The integral of a bell curve, close enough for the eye.
fn bell_sum(x: vec2f) -> vec2f {
    let a = abs(x);
    let b = 1.0 + (0.278393 + (0.230389 + 0.078108 * a * a) * a) * a;
    return sign(x) * (1.0 - 1.0 / (b * b * b * b)) * 0.5 + 0.5;
}

// A box out of focus. Along the lines it can be calculated, across them a few
// are added up.
fn soft_box(place: vec2f, extent: vec2f, radius: f32, sigma: f32) -> f32 {
    const STEPS = 8;
    let low = max(-extent.y, place.y - 3.0 * sigma);
    let high = min(extent.y, place.y + 3.0 * sigma);
    let height = (high - low) / f32(STEPS);
    if height <= 0.0 {
        return 0.0;
    }
    var sum = 0.0;
    for (var i = 0; i < STEPS; i++) {
        let y = low + (f32(i) + 0.5) * height;
        let corner = max(abs(y) - (extent.y - radius), 0.0);
        let half_width = extent.x - radius + sqrt(max(radius * radius - corner * corner, 0.0));
        let ends = bell_sum((place.x + vec2f(-half_width, half_width)) * (sqrt(0.5) / sigma));
        let away = (y - place.y) / sigma;
        sum += (ends.y - ends.x) * exp(-0.5 * away * away);
    }
    return sum * height / (sigma * sqrt(6.2831853));
}

fn scene_out_of_focus(position: vec2f) -> vec3f {
    let uv = position / frame.shown_size;
    let texel = 1.0 / vec2f(textureDimensions(behind));
    var sum = vec3f(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let weight = f32((2 - abs(x)) * (2 - abs(y))) / 16.0;
            sum += textureSampleLevel(behind, linear_clamp, uv + vec2f(vec2i(x, y)) * texel, 0.0).rgb * weight;
        }
    }
    return encode(develop(sum * frame.exposure));
}

@fragment
fn fragment(corner: Corner) -> @location(0) vec4f {
    let quad = quads[corner.index];
    let place = corner.place;
    var color: vec4f;
    switch quad.kind {
        case SHADOW: {
            let radius = nearest_radius(place, quad.radius);
            // Nothing is seen of it through the box itself.
            let spread = quad.extent.x - quad.hole.z;
            let hole = inside(place - quad.hole.xy, quad.hole.zw, max(quad.radius - spread, vec4f()), 0.0);
            color = quad.color * soft_box(place, quad.extent, radius, quad.blur * 0.5) * (1.0 - hole);
        }
        case PICTURE: {
            let share = place / quad.extent * 0.5 + 0.5;
            let texel = mix(quad.source.xy, quad.source.zw, share) / vec2f(textureDimensions(atlas));
            let sample = textureSampleLevel(atlas, linear_clamp, texel, quad.layer, 0.0);
            color = sample * quad.color * inside(place, quad.extent, quad.radius, 0.0);
        }
        default: {
            let share = saturate(dot(place, quad.slope) * 0.5 + 0.5);
            color = mix(quad.color, quad.color_end, share);
            // Hides the steps of soft changes.
            color += vec4f(vec3f((dither(vec2i(corner.position.xy)) - 0.5) / 255.0 * color.a), 0.0);
            if quad.backdrop > 0.0 {
                let scene = vec4f(scene_out_of_focus(corner.position.xy), 1.0) * quad.backdrop;
                color += scene * (1.0 - color.a);
            }
            if quad.border > 0.0 {
                let border = quad.border_color * (1.0 - inside(place, quad.extent, quad.radius, quad.border));
                color = border + color * (1.0 - border.a);
            }
            color *= inside(place, quad.extent, quad.radius, 0.0);
        }
    }
    let middle = (quad.clip.xy + quad.clip.zw) * 0.5;
    let extent = (quad.clip.zw - quad.clip.xy) * 0.5;
    return color * inside(corner.position.xy - middle, extent, vec4f(quad.clip_radius), 0.0);
}
