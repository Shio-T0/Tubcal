// The pond under the chats, painted like an ink wash: still water seen from
// its bank, a few lily pads, a carp's shadow passing now and then, and a ring
// where something falls in. Greys only, and stronger ones than you see: the
// page's own paper is laid over the picture, part see-through (PondView). All
// lengths are in the interface's own pixels, y down.

uniform vec2 u_size;      // the picture
uniform float u_time;     // how far the water has moved
uniform float u_shore;    // the list's width: nothing floats under it
uniform float u_right;    // 1 when the list is on the right: the pond is turned round
uniform float u_dark;     // 1 in the evening colours, 0 by day
uniform float u_life;     // 1 on the bare pond, 0 behind words
uniform vec4 u_rings[6];  // x, y, seconds since it fell in (under 0: none), strength

in vec2 v_at;             // 0..1, y down
out vec4 o_color;

const float SLANT = 0.40; // how flat a circle lies on the water

float hash(vec2 p) {
    p = fract(p * vec2(123.34, 456.21));
    p += dot(p, p + 45.32);
    return fract(p.x * p.y);
}
float noise(vec2 p) {
    vec2 i = floor(p), f = fract(p);
    f = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash(i), hash(i + vec2(1.0, 0.0)), f.x),
               mix(hash(i + vec2(0.0, 1.0)), hash(i + vec2(1.0, 1.0)), f.x), f.y);
}
float cloud(vec2 p) {
    float v = 0.0, a = 0.5;
    for (int i = 0; i < 4; i++) {
        v += a * noise(p);
        p = p * 2.03 + 17.1;
        a *= 0.5;
    }
    return v;
}
float day_or_night(float day, float night) {
    return mix(day, night, u_dark);
}

// How the water stands at a point: the rings that pass there.
float rings(vec2 p) {
    float sum = 0.0;
    for (int i = 0; i < 6; i++) {
        vec4 r = u_rings[i];
        if (r.z < 0.0) continue;
        float d = length((p - r.xy) / vec2(1.0, SLANT));
        // three or four thin rings, one inside the other, wider and fainter as they go
        float front = 26.0 + 74.0 * pow(r.z, 0.82);
        float behind = front - d;
        float near = smoothstep(-5.0, 6.0, behind) * exp(-max(behind, 0.0) / (30.0 + 12.0 * r.z));
        float fade = r.w * exp(-r.z * 0.62) * smoothstep(0.0, 0.10, r.z);
        sum += sin(behind * 6.2832 / (19.0 + 3.0 * r.z)) * near * fade;
    }
    return sum;
}

// A lily pad: how much of it covers the point, and how dark its wash is there.
vec2 pad(vec2 p, vec2 at, float size, float turn) {
    vec2 q = (p - at) / vec2(1.0, SLANT);
    float r = length(q) / size;
    if (r > 1.15) return vec2(0.0);
    float a = atan(q.y, q.x) - turn;
    a = mod(a + 3.14159, 6.28318) - 3.14159;
    float edge = 1.0 + 0.022 * sin(a * 5.0 + turn * 7.0) + 0.012 * sin(a * 11.0 + turn);
    float cut = smoothstep(0.02, 0.05, abs(a) - 0.17 * smoothstep(0.02, 1.0, r));
    float soft = 1.6 / size;
    float cover = (1.0 - smoothstep(edge - soft, edge + soft, r)) * mix(1.0, cut, smoothstep(0.05, 0.12, r));
    // the wash pools at the rim; fine veins from the middle
    float veins = pow(abs(cos(a * 6.5)), 60.0) * smoothstep(0.08, 0.3, r) * smoothstep(1.0, 0.75, r);
    float wash = 0.52 + 0.38 * smoothstep(0.55, 1.0, r) - 0.20 * veins + 0.24 * (cloud(q / 26.0 + turn * 9.0) - 0.5);
    return vec2(cover, wash);
}

// The shadow of a carp under the surface, on its slow way round.
float carp(vec2 p, float t, float away) {
    float a = t * 0.055 + away;
    float w = u_size.x - u_shore;
    vec2 mid = vec2(u_shore + w * 0.52, u_size.y * 0.56);
    vec2 wide = vec2(w * 0.36, u_size.y * 0.25);
    vec2 at = mid + wide * vec2(cos(a), sin(a * 1.31 + away));
    vec2 way = normalize(wide * vec2(-sin(a), 1.31 * cos(a * 1.31 + away)) / vec2(1.0, SLANT));
    vec2 q = (p - at) / vec2(1.0, SLANT);
    float along = dot(q, way), side = dot(q, vec2(-way.y, way.x));
    // it bends a little as it swims, more towards the tail
    side += sin(along * 0.045 + t * 1.3) * 5.0 * smoothstep(20.0, -70.0, along);
    float s = along / 58.0;
    float body = 13.0 * pow(max(1.0 - s * s, 0.0), 0.7) * (0.72 + 0.28 * s);
    // past its nose and its tail the nearest of it is an end, not a side
    float d = abs(along) < 58.0 ? abs(side) - body : length(vec2(abs(along) - 58.0, side));
    float tail = max(abs(along + 66.0) - 15.0, abs(side) - 3.0 - 9.0 * smoothstep(-54.0, -82.0, along));
    float fins = length(vec2(along - 18.0, abs(side) - 15.0) / vec2(11.0, 7.0)) * 8.0 - 8.0;
    d = min(min(d, tail), fins);
    return 1.0 - smoothstep(-5.0, 7.0, d);
}

void main() {
    vec2 p = v_at * u_size;
    if (u_right > 0.5) p.x = u_size.x - p.x;
    float w = u_size.x, h = u_size.y;
    float ring = rings(p);
    // what's reflected moves where the water does
    vec2 q = p + vec2(0.0, ring * 9.0);

    // the sky in the water: light from the far bank, darker towards you
    float far = clamp(q.y / h, 0.0, 1.0);
    float c = mix(day_or_night(0.905, 0.200), day_or_night(0.795, 0.085), smoothstep(0.0, 1.0, far));
    // clouds in it, drawn out sideways
    float cl = cloud(vec2(q.x / 430.0 + u_time * 0.006, q.y / 74.0));
    c += (cl - 0.5) * day_or_night(0.120, 0.075);
    // where the brush went over the wet paper
    c += (cloud(p / vec2(300.0, 210.0) + 8.0) - 0.5) * day_or_night(0.040, 0.022);
    // long, thin lines where the surface lies differently, closer together far off
    float depth = mix(150.0, 30.0, 1.0 - far);
    float l = noise(vec2(q.x / 210.0 + u_time * 0.020, q.y / (depth * 0.11) + sin(q.x / 340.0 + u_time * 0.05) * 0.7));
    float line = smoothstep(0.80, 0.97, l) * (0.35 + 0.65 * noise(vec2(q.x / 120.0, q.y / 60.0)));
    c += line * day_or_night(0.075, 0.075);
    c -= smoothstep(0.86, 0.99, noise(vec2(q.x / 180.0 - u_time * 0.016 + 40.0, q.y / (depth * 0.13)))) * day_or_night(0.065, 0.030);

    if (u_life > 0.01) {
        float fish = carp(q, u_time, 0.4) * 0.9 + carp(q, u_time * 0.86, 3.3) * 0.55;
        c = mix(c, day_or_night(0.560, 0.015), min(fish, 1.0) * u_life * day_or_night(0.40, 0.62));
    }

    // the rings, lit on one side and dark on the other
    c += ring * day_or_night(ring > 0.0 ? 0.200 : 0.230, 0.200);

    // the pads: a family of them low on the right, one or two strayed
    float open = w - u_shore;
    float k = clamp(open / 1000.0, 0.62, 1.2);
    vec2 low = vec2(w, h);
    for (int i = 0; i < 8; i++) {
        vec2 at; float size; float turn;
        if (i == 0) { at = low + vec2(-122.0, -86.0) * k; size = 82.0; turn = 2.3; }
        else if (i == 1) { at = low + vec2(-262.0, -48.0) * k; size = 58.0; turn = 0.7; }
        else if (i == 2) { at = low + vec2(-34.0, -146.0) * k; size = 60.0; turn = 3.6; }
        else if (i == 3) { at = low + vec2(-226.0, -118.0) * k; size = 34.0; turn = 5.0; }
        else if (i == 4) { at = low + vec2(-372.0, -84.0) * k; size = 25.0; turn = 1.7; }
        else if (i == 5) { at = low + vec2(-118.0, -178.0) * k; size = 22.0; turn = 4.2; }
        else if (i == 6) { at = vec2(u_shore + open * 0.15, h * 0.27); size = 30.0; turn = 0.2; }
        else { at = vec2(u_shore + open * 0.205, h * 0.305); size = 17.0; turn = 2.9; }
        size *= k;
        // each rocks on its own time, and more when a ring goes under it
        float lift = rings(at) * 3.0 + sin(u_time * 0.35 + float(i) * 1.9) * 0.8;
        at += vec2(sin(u_time * 0.11 + float(i) * 2.4) * 2.5, lift);
        turn += sin(u_time * 0.07 + float(i)) * 0.04;
        // its shadow first, soft and a little lower
        vec2 s = pad(p - vec2(3.0, 5.0), at, size * 1.03, turn);
        c = mix(c, day_or_night(0.55, 0.02), s.x * 0.30);
        vec2 v = pad(p, at, size, turn);
        float tone = mix(day_or_night(0.780, 0.300), day_or_night(0.400, 0.105), clamp(v.y, 0.0, 1.0));
        c = mix(c, tone, v.x * mix(0.62, 0.95, u_life));
    }

    o_color = vec4(vec3(clamp(c, 0.0, 1.0)), 1.0);
}
