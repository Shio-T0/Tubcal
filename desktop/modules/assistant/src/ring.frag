// The ring: one brushed circle (ensō). Two real strokes (ui/art/strokes.png: a wet
// one and a dry one) are bent round it. While it speaks, the bristles reach out
// with the pitch of the voice, low at the start of the stroke and high at its end,
// and the voice leaves ink on the water: thin rings that spread and fade, as in
// marbled paper. While you speak they go inwards.
//
// Everything is in the page's own pixels; the colour is the ink's, as thick as it lies.

in vec2 v_at;
out vec4 color;

uniform vec2 u_size;
uniform float u_scale;
uniform vec3 u_ring;        // where it stands, how big
uniform vec3 u_ink;
uniform float u_time;
uniform float u_drawn;      // how much of the stroke is there: 0 to 1
uniform float u_open;       // how wide it's open
uniform float u_dry;        // less ink on the brush
uniform float u_think;      // a thinner place goes round
uniform float u_speak;
uniform float u_hear;
uniform float u_loud;
uniform float u_step;       // how far between two steps of the past
uniform float u_bands[24];
uniform float u_past[40];
uniform sampler2D u_strokes;

const float TAU = 6.2831853;

float hash(vec2 p) {
    p = fract(p * vec2(123.34, 456.21));
    p += dot(p, p + 45.32);
    return fract(p.x * p.y);
}

float noise(vec2 p) {
    vec2 i = floor(p), f = fract(p);
    f = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash(i), hash(i + vec2(1, 0)), f.x), mix(hash(i + vec2(0, 1)), hash(i + vec2(1, 1)), f.x), f.y);
}

// Round the circle without a seam.
float round_noise(float a, float k, float t) {
    return noise(vec2(cos(a), sin(a)) * k + vec2(t, -t * 0.7) + 40.0);
}

float band(float x) {
    x = clamp(x, 0.0, 1.0) * 23.0;
    int i = int(floor(x));
    float f = fract(x);
    f = f * f * (3.0 - 2.0 * f);
    return mix(u_bands[i], u_bands[min(i + 1, 23)], f);
}

float past(float x) {
    x += u_step;
    if (x < 0.0 || x > 38.0) return 0.0;
    int i = int(floor(x));
    return mix(u_past[i], u_past[i + 1], fract(x));
}

void main() {
    vec2 p = v_at * u_size - u_ring.xy;
    float R = u_ring.z;
    float r = length(p);
    // it starts low on the left and goes round with the clock
    float a = atan(p.y, p.x);
    float turn = fract((a - 2.30) / TAU);

    // the breath of the hand: a circle drawn by an arm isn't a compass's
    float wob = (round_noise(a, 0.9, 0.0) - 0.5) * 0.075 + (round_noise(a, 2.3, 3.0) - 0.5) * 0.022;
    float mine = R * (1.0 + wob);
    float length_ = 1.0 - u_open;
    float u = turn / length_;
    float half_ = R * mix(0.112, 0.082, smoothstep(0.05, 0.95, u)) * (0.90 + 0.22 * round_noise(a, 1.3, 9.0));

    // the voice in the bristles
    float b = band(u) * max(u_speak, u_hear * 0.55);
    float out_ = r - mine;
    float reach = half_ * (1.0 + b * (out_ > 0.0 ? 0.75 : 0.35));
    float v = out_ / reach;

    float ink = 0.0;
    if (u < 1.0 && abs(v) < 1.35) {
        // 0.40 of the picture's height from its middle to the edge of the stroke
        vec2 at = vec2(0.004 + u * 0.985, 0.5 + v * 0.40);
        vec2 dx = vec2(1.0 / (TAU * R * length_ * u_scale), 0.0);
        vec2 dy = vec2(0.0, 0.40 / (half_ * u_scale));
        vec2 two = textureGrad(u_strokes, at, dx, dy).rg;
        // the dry stroke shows more as the ink runs out, and where it's loud
        float dry = clamp(u_dry + 0.18 + smoothstep(0.15, 0.8, u) * 0.45 + b * 0.5 + (round_noise(a, 1.7, 21.0) - 0.5) * 0.7, 0.0, 1.0);
        ink = mix(two.r, two.g * 0.96, smoothstep(0.25, 0.85, dry));
        // ink isn't one black: it's thinner here and there
        ink *= 1.0 - 0.13 * smoothstep(0.35, 0.9, noise(vec2(turn * 26.0, v * 1.6 + 8.0)));
        ink *= smoothstep(1.35, 1.05, abs(v));
        // where the brush came down: round, and a little rough
        float s = u * length_ * TAU * R / half_;
        if (s < 1.3) {
            float side = sqrt(max(0.0, 1.0 - pow(1.0 - clamp(s / 1.3, 0.0, 1.0), 2.0)));
            float rough = 0.10 * (noise(vec2(v * 7.0, s * 5.0)) - 0.5);
            ink *= smoothstep(-0.03, 0.05, side + rough - abs(v) * 0.93);
        }
        // the hairs leave the paper one after the other
        float leaves = 0.90 + 0.10 * noise(vec2(v * 13.0 + 3.0, 5.0));
        ink *= 1.0 - smoothstep(leaves - 0.05, leaves, u);
        // the stroke being drawn
        ink *= smoothstep(0.0, 0.035, u_drawn * 1.04 - u);
        // a thinner place that goes round while it thinks
        float gap = fract(turn - u_time * 0.34);
        ink *= 1.0 - u_think * 0.62 * smoothstep(0.42, 0.0, gap) * smoothstep(0.0, 0.05, gap);
    }

    // hairs of the brush that leave the stroke where the voice is, leaning the way
    // it was drawn
    if (u < 1.0 && b > 0.02 && out_ > 0.0) {
        for (int layer = 0; layer < 2; layer++) {
            float many = layer == 0 ? 190.0 : 330.0;
            float lean = turn * many - (out_ - reach * 0.7) / R * (layer == 0 ? 17.0 : 26.0);
            float id = floor(lean);
            float rnd = hash(vec2(id, float(layer) * 7.0 + 1.0));
            float from = reach * (0.62 + 0.25 * hash(vec2(id, 4.0)));
            float long_ = half_ * (0.25 + 3.1 * rnd * rnd) * b;
            float t = (out_ - from) / max(long_, 0.5);
            if (t > 0.0 && t < 1.0 && long_ * u_scale > 2.5) {
                float px = many / (TAU * R * u_scale);         // a pixel, in hairs
                float thick = mix(0.30, 0.05, t) * (0.5 + 0.5 * hash(vec2(id, 9.0)));
                float hair = 1.0 - smoothstep(thick, thick + px * 1.3, abs(fract(lean) - 0.5));
                ink = max(ink, hair * (1.0 - t * 0.75) * (layer == 0 ? 0.92 : 0.6) * smoothstep(0.02, 0.12, b) * smoothstep(0.015, 0.09, u) * smoothstep(0.88, 0.66, u));
            }
        }
        ink *= smoothstep(0.0, 0.035, u_drawn * 1.04 - u);
    }

    // ink on the water
    float water = 0.0;
    float lap = R * 0.019;                       // how far a ring goes in one step
    float t_ = u_time;
    float warp = 0.075 * sin(2.0 * a + t_ * 0.23) + 0.060 * sin(3.0 * a - t_ * 0.31 + 1.7) + 0.034 * sin(5.0 * a + t_ * 0.19 + 4.1) + 0.016 * sin(8.0 * a - t_ * 0.27);
    if (u_speak > 0.01) {
        float d = (r - mine - R * 0.11) / (1.0 + warp);
        if (d > 0.0) {
            float back = d / (lap * 1.0);
            float s = past(back);
            float since = back + u_step;
            float line = abs(fract((u_time * 50.0 - since) / 8.0) - 0.5) * 2.0;
            float thick = 0.05 + 0.13 * s;
            line = smoothstep(1.0 - thick - 1.4 / max(lap * 4.0 * u_scale, 1.0), 1.0 - thick * 0.4, line);
            water += u_speak * line * smoothstep(0.03, 0.35, s) * exp(-back / 15.0) * 0.62 * smoothstep(0.0, R * 0.05, d);
        }
    }
    if (u_hear > 0.01) {
        float d = (mine - R * 0.11 - r) / (1.0 + warp * 0.7);
        if (d > 0.0 && r > R * 0.06) {
            float back = d / (lap * 1.0);
            float s = past(back);
            float since = back + u_step;
            float line = abs(fract((u_time * 50.0 - since) / 8.0) - 0.5) * 2.0;
            line = smoothstep(0.86 - 1.4 / max(lap * 4.0 * u_scale, 1.0), 0.97, line);
            water += u_hear * line * smoothstep(0.03, 0.4, s) * exp(-back / 17.0) * 0.45 * smoothstep(0.0, R * 0.05, d) * smoothstep(0.06, 0.4, r / R);
        }
    }

    // the words under the ring stay clear of it
    water *= 1.0 - smoothstep(1.02, 1.34, p.y / R);

    float k = clamp(ink + water * (1.0 - ink), 0.0, 1.0);
    color = vec4(u_ink, k);
}
