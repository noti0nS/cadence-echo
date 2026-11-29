// Cadence Echo — Orb GPU shader (design.md §4, docs/references/orb/orb-prototype.html).
// Single-pass hex-offset halftone dot sphere + radial halo + elliptical contact shadow +
// signal.live ring (only while speaking) with white clipping flicker.
// Respects site.srgb_blend: encodes output to sRGB when srgb_blend > 0.5, linear otherwise.

struct OrbUniforms {
    rect: vec4<f32>,      // orb bounds in target physical px: x, y, w, h
    viewport: vec2<f32>,  // render target size in physical px: vw, vh
    time: f32,            // seconds (frozen when reduced > 0.5)
    energy: f32,          // eased state energy: idle .10, listening .95, speaking .80, thinking .40, result .14
    envelope: f32,        // playback envelope Live<f32>, 1-pole 0.22
    rms: f32,             // mic RMS Live<f32>, 1-pole 0.22
    state: u32,           // 0 idle, 1 listening, 2 speaking, 3 thinking, 4 result, 5 provisioning
    progress: f32,        // provisioning 0..1
    pitch: f32,           // dot pitch in physical px (max(4.2 * scale, orb_size / 70))
    scale: f32,           // DPI scale factor
    clipped: f32,         // 1.0 when mic peak > -1.0 dBFS else 0.0
    reduced: f32,         // 1.0 when reduced motion active else 0.0
    srgb_blend: f32,      // 1.0 when Renderer::srgb_blend() is true, 0.0 for linear target
    hover: f32,           // eased 0..1 pointer presence over the orb (idle state only)
    spin: f32,            // accumulated extra rotation (radians) from hover/agitation
    agitation: f32,       // eased 0..1 pointer speed while hovering
    pointer: vec2<f32>,   // pointer in slot space, -1..1 (0,0 = centre)
    _pad: vec2<f32>,
};

@group(0) @binding(0) var<uniform> u: OrbUniforms;

const LIGHT: vec3<f32> = vec3<f32>(-0.4782, -0.5778, 0.6576); // normalize(-0.48, -0.58, 0.66)

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) local_px: vec2<f32>, // physical px relative to orb center
};

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0, -1.0),
        vec2<f32>(-1.0,  1.0),
        vec2<f32>(-1.0,  1.0),
        vec2<f32>( 1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
    );
    let c = corners[idx];
    // Expand quad slightly (1.15x) so the signal.live ring at R+14+6*rms and contact shadow are never clipped.
    let half_ext = u.rect.zw * 0.5 * 1.15;
    let center = u.rect.xy + u.rect.zw * 0.5;
    let px = center + c * half_ext;

    let ndc_x = (px.x / max(u.viewport.x, 1.0)) * 2.0 - 1.0;
    let ndc_y = 1.0 - (px.y / max(u.viewport.y, 1.0)) * 2.0;

    var out: VsOut;
    out.pos = vec4<f32>(ndc_x, ndc_y, 0.0, 1.0);
    out.local_px = c * half_ext;
    return out;
}

// Pointer projected onto the sphere's unit disc (sphere radius is 0.40 of the slot, half-slot 0.50).
fn pointer_on_sphere() -> vec2<f32> {
    let p = u.pointer * 1.25;
    let l = length(p);
    return select(p, p / max(l, 1e-4), l > 1.0);
}

fn tone_at(n2: vec2<f32>) -> f32 {
    let rr = dot(n2, n2);
    if (rr > 1.0) {
        return 0.0;
    }
    let n = vec3<f32>(n2, sqrt(1.0 - rr));
    let hv = u.hover;
    let pn = pointer_on_sphere();
    // Hover: the key light leans a little toward the cursor (no extra brightness).
    let light = normalize(mix(LIGHT, vec3<f32>(pn.x, pn.y, 0.70), hv * 0.25));
    let half_v = normalize(light + vec3<f32>(0.0, 0.0, 1.0));
    let lam = max(0.0, dot(n, light));
    let spec = pow(max(0.0, dot(n, half_v)), 28.0);

    let rot = u.time * 0.22 + u.spin;
    let cr = cos(rot);
    let sr = sin(rot);
    let rx = n.x * cr + n.z * sr;
    let rz = -n.x * sr + n.z * cr;
    let lat = asin(clamp(n.y, -1.0, 1.0));
    let lon = atan2(rx, rz);
    let pat = 0.5 + 0.5 * sin(lon * 7.0 + sin(lat * 3.0 + u.time * 0.4) * 1.5) * cos(lat * 4.0 - u.time * 0.3);

    let d = sqrt(rr);
    let ripple = max(0.0, sin(d * 13.0 - u.time * 7.5)) * (1.0 - d * 0.5);

    var t = 0.06 + 0.42 * lam + 0.5 * spec + 0.10 * pat;
    if (u.reduced < 0.5) {
        t += ripple * u.envelope * u.energy * 0.75;
    } else {
        t *= 0.85 + 0.55 * u.energy;
    }
    if (hv > 0.001) {
        // A soft dent under the cursor: dots there shrink, like a fingertip pressing the surface.
        let dd = length(n2 - pn);
        let dent = exp(-dd * dd * 14.0);
        t *= 1.0 - 0.28 * hv * dent;
        // Only quick pointer motion stirs a faint ripple out of the dent.
        let ring = max(0.0, sin(dd * 18.0 - u.time * 7.0)) * max(0.0, 1.0 - dd * 0.9);
        t += 0.07 * hv * u.agitation * ring;
    }
    if (u.state == 2u) {
        t += 0.35 * u.rms * max(0.0, n.y) * u.energy;
    }
    if (u.state == 3u && u.reduced < 0.5) {
        let s = sin(u.time * 1.7);
        t += 0.45 * exp(-pow((n.y - s) * 6.0, 2.0));
    }
    if (u.state == 5u) {
        let fill_line = 1.0 - u.progress;
        let fill_frac = (n.y + 1.0) * 0.5;
        let filled = smoothstep(fill_line - 0.025, fill_line + 0.025, fill_frac);
        t *= mix(0.28, 1.0, filled);
    }
    t *= 0.30 + 0.70 * pow(n.z, 0.55);
    return clamp(t, 0.0, 1.0);
}

fn srgb_to_linear_scalar(c: f32) -> f32 {
    if (c <= 0.04045) {
        return c / 12.92;
    }
    return pow((c + 0.055) / 1.055, 2.4);
}

fn premul_over(top: vec4<f32>, bottom: vec4<f32>) -> vec4<f32> {
    return top + bottom * (1.0 - top.a);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let size_px = min(u.rect.z, u.rect.w);
    let active_audio = select(u.envelope, u.rms, u.state == 2u);
    let breathe = select(
        1.0 + 0.012 * sin(u.time * 1.4) + 0.025 * active_audio * u.energy,
        1.0,
        u.reduced > 0.5
    );
    // Hover: barely-there swell, plus a small jiggle when the pointer moves fast.
    let swell = 1.0 + 0.010 * u.hover + 0.010 * u.agitation * sin(u.time * 14.0);
    let radius_px = size_px * 0.40 * breathe * swell;
    // The sphere leans a few px toward the cursor; the shadow stays put, so it reads as a tilt.
    let lean = u.pointer * size_px * 0.018 * u.hover;
    let px = in.local_px - lean;

    // 1. Subtle radial halo behind the sphere (upper-left bias).
    let halo_center = vec2<f32>(-0.12, -0.16) * size_px;
    let halo_d = length(px - halo_center) / (size_px * 0.45);
    let halo_a = clamp(1.0 - halo_d, 0.0, 1.0);
    let halo_col = vec4<f32>(1.0, 1.0, 1.0, 1.0) * (halo_a * halo_a * 0.055);
    var acc = halo_col;

    // 2. Elliptical contact shadow beneath the sphere.
    let shadow_delta = (in.local_px - vec2<f32>(0.0, size_px * 0.43)) / vec2<f32>(size_px * 0.31, size_px * 0.036);
    let shadow_d = length(shadow_delta);
    let shadow_a = clamp(1.0 - shadow_d, 0.0, 1.0);
    let shadow_col = vec4<f32>(0.0, 0.0, 0.0, shadow_a * shadow_a * 0.70);
    acc = premul_over(shadow_col, acc);

    // 3. Hex-offset halftone dot grid inside the sphere.
    let pitch = max(u.pitch, 2.0);
    let row = floor((px.y + radius_px) / pitch);
    let offset = select(0.0, pitch * 0.5, (i32(row) & 1) == 1);
    let cell_x = floor((px.x + offset) / pitch) * pitch - offset + pitch * 0.5;
    let cell_y = row * pitch - radius_px + pitch * 0.5;
    let centre = vec2<f32>(cell_x, cell_y);

    let t = tone_at(centre / max(radius_px, 1.0));
    let dot_r = pitch * 0.48 * pow(t, 0.75);
    if (dot_r >= 0.35 * u.scale) {
        let dist = length(px - centre);
        let cov = clamp(dot_r - dist + 0.5, 0.0, 1.0);
        if (cov > 0.001) {
            let grey_srgb = (150.0 + 105.0 * t) / 255.0;
            let grey = select(srgb_to_linear_scalar(grey_srgb), grey_srgb, u.srgb_blend > 0.5);
            let a = cov * (0.25 + 0.75 * t);
            let dot_col = vec4<f32>(grey * a, grey * a, grey * a, a);
            acc = premul_over(dot_col, acc);
        }
    }

    // 4. Signal ring ONLY while the microphone is open (state == 2 / speaking).
    //    Flickers white on clipping (> -1.0 dBFS).
    if (u.state == 2u) {
        let ring_r = radius_px + (14.0 + 6.0 * u.rms) * u.scale;
        let half_w = 0.75 * u.scale;
        let d_ring = abs(length(px) - ring_r);
        let ring_cov = clamp(half_w - d_ring + 0.5, 0.0, 1.0);
        if (ring_cov > 0.001) {
            let ring_a = ring_cov * (0.25 + 0.60 * u.rms);
            // #3FB950 in sRGB (0.2471, 0.7255, 0.3137) vs linear (0.0497, 0.4851, 0.0782).
            let live_srgb = vec3<f32>(0.2471, 0.7255, 0.3137);
            let live_lin = vec3<f32>(0.0497, 0.4851, 0.0782);
            let live_rgb = select(live_lin, live_srgb, u.srgb_blend > 0.5);
            let sig_rgb = select(live_rgb, vec3<f32>(1.0, 1.0, 1.0), u.clipped > 0.5);
            let ring_col = vec4<f32>(sig_rgb * ring_a, ring_a);
            acc = premul_over(ring_col, acc);
        }
    }

    return acc;
}
