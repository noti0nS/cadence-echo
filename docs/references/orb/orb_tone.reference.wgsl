// Cadence Echo — Orb tone field, REFERENCE ONLY (not compiled; not yet validated against the pinned Rune rev).
// Port of docs/references/orb/orb-prototype.html. Target file: assets/shaders/orb_tone.wgsl (SPEC §7.1).
//
// Pass A (preferred, design.md §4.3): render `tone` into an R16F target over the orb rect, then let
//   rune_fx::Fx::fill(HalftoneParams { input: FillInput::Image, cell: pitch, .. }) turn tone into dots.
// Pass B (fallback): evaluate the hex dot grid here and output the dot coverage directly (fs_dots below).

struct OrbUniforms {
    rect: vec4<f32>,      // orb rect in target px: x, y, w, h
    time: f32,            // seconds (frozen when reduced motion)
    energy: f32,          // eased per state: idle .10, listening .95, speaking .80, thinking .40, result .14
    envelope: f32,        // Live<f32> playback envelope (orb speaks), 1-pole smoothed 0.22
    rms: f32,             // Live<f32> mic RMS 0..1 (user speaks), 1-pole smoothed 0.22
    state: u32,           // 0 idle, 1 listening, 2 speaking, 3 thinking, 4 result, 5 provisioning
    progress: f32,        // provisioning 0..1
    pitch: f32,           // dot pitch in px (≈ size / 70, min 4.2 pt * scale)
    _pad: f32,
};
@group(0) @binding(0) var<uniform> u: OrbUniforms;

const LIGHT: vec3<f32> = vec3<f32>(-0.4782, -0.5778, 0.6576);   // normalize(-0.48, -0.58, 0.66)

struct VsOut { @builtin(position) pos: vec4<f32>, @location(0) p: vec2<f32> };

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    // Full-rect quad; p in [-1, 1] across the orb rect (breathing scale applied on the CPU via rect).
    var corners = array<vec2<f32>, 6>(vec2(-1., -1.), vec2(1., -1.), vec2(-1., 1.), vec2(-1., 1.), vec2(1., -1.), vec2(1., 1.));
    let c = corners[i];
    var o: VsOut;
    o.pos = vec4<f32>(c, 0.0, 1.0);   // replace with rect → clip transform from the compositor frame
    o.p = c;
    return o;
}

fn tone_at(n2: vec2<f32>) -> f32 {
    let rr = dot(n2, n2);
    if (rr > 1.0) { return 0.0; }
    let n = vec3<f32>(n2, sqrt(1.0 - rr));
    let half_v = normalize(LIGHT + vec3<f32>(0.0, 0.0, 1.0));
    let lam = max(0.0, dot(n, LIGHT));
    let spec = pow(max(0.0, dot(n, half_v)), 28.0);

    let rot = u.time * 0.22;
    let rx = n.x * cos(rot) + n.z * sin(rot);
    let rz = -n.x * sin(rot) + n.z * cos(rot);
    let lat = asin(n.y);
    let lon = atan2(rx, rz);
    let pat = 0.5 + 0.5 * sin(lon * 7.0 + sin(lat * 3.0 + u.time * 0.4) * 1.5) * cos(lat * 4.0 - u.time * 0.3);

    let d = sqrt(rr);
    let ripple = max(0.0, sin(d * 13.0 - u.time * 7.5)) * (1.0 - d * 0.5);

    var t = 0.06 + 0.42 * lam + 0.5 * spec + 0.10 * pat;
    t += ripple * u.envelope * u.energy * 0.75;
    if (u.state == 2u) { t += 0.35 * u.rms * max(0.0, n.y) * u.energy; }          // y grows downward in screen space
    if (u.state == 3u) { let s = sin(u.time * 1.7); t += 0.45 * exp(-pow((n.y - s) * 6.0, 2.0)); }
    if (u.state == 5u && (n.y + 1.0) * 0.5 < 1.0 - u.progress) { t *= 0.12; }
    t *= 0.30 + 0.70 * pow(n.z, 0.55);
    return clamp(t, 0.0, 1.0);
}

// Pass A: tone only (single channel).
@fragment
fn fs_tone(in: VsOut) -> @location(0) vec4<f32> {
    let t = tone_at(in.p);
    return vec4<f32>(t, t, t, 1.0);
}

// Pass B: hex-offset dot grid, premultiplied grey-white dots.
@fragment
fn fs_dots(in: VsOut) -> @location(0) vec4<f32> {
    let radius_px = u.rect.z * 0.5;
    let px = in.p * radius_px;                                   // px relative to centre
    let pitch = u.pitch;
    let row = floor((px.y + radius_px) / pitch);
    let offset = select(0.0, pitch * 0.5, (u32(row) % 2u) == 1u);
    let cell_x = floor((px.x + offset) / pitch) * pitch - offset + pitch * 0.5;
    let cell_y = row * pitch - radius_px + pitch * 0.5;
    let centre = vec2<f32>(cell_x, cell_y);
    let t = tone_at(centre / radius_px);
    let r = pitch * 0.48 * pow(t, 0.75);
    let dist = length(px - centre);
    let cov = clamp(r - dist + 0.5, 0.0, 1.0);                  // 1 px AA edge
    if (r < 0.35) { discard; }
    let grey = (150.0 + 105.0 * t) / 255.0;
    let a = cov * (0.25 + 0.75 * t);
    return vec4<f32>(grey * a, grey * a, grey * a, a);
}
