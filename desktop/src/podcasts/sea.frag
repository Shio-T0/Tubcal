// The sea behind the podcasts, painted like an ink wash: a sky, faint islands,
// long swells in layers, and a moon (by day a low sun) with its light broken
// on the water. Greys only, and stronger ones than you see: the page's own
// paper is laid over the picture, part see-through (SeaView). All lengths are in the interface's own pixels, y down.

uniform vec2 u_size;      // the picture
uniform float u_time;     // how far the water has moved
uniform float u_drift;    // the same for the mist, which never quite stops
uniform float u_horizon;  // where the water begins
uniform vec3 u_moon;      // x, y, radius
uniform float u_glow;     // how strong its light is
uniform float u_dark;     // 1 in the evening colours, 0 by day
uniform float u_swell;    // how high the swells run

in vec2 v_at;             // 0..1, y down
out vec4 o_color;

const int LAYERS = 9;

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

vec3 day_or_night(vec3 day, vec3 night) {
    return mix(day, night, u_dark);
}

// The top of swell `n` (0 at the horizon, 1 nearest) at `x`, below its base.
float swell(float x, float n, float seed) {
    float length = mix(70.0, 560.0, pow(n, 1.25));
    float a = x / length * 6.2832;
    float t = u_time * mix(0.16, 0.42, n);
    float s = sin(a + t + seed) + 0.55 * sin(a * 0.57 - t * 0.6 + seed * 2.3)
            + 0.28 * sin(a * 1.73 + t * 1.3 + seed * 4.1);
    // narrow at the crest, wide in the trough
    s = 0.5 + 0.5 * s / 1.83;
    s = pow(s, 1.7);
    return -s * mix(2.0, 44.0, pow(n, 1.15)) * u_swell;
}

// An island's outline: how high it stands over the horizon at `x`.
float island(float x, float centre, float half_width, float height, float seed) {
    float d = (x - centre) / half_width;
    float body = smoothstep(1.0, 0.0, abs(d));
    float ragged = 0.72 + 0.4 * noise(vec2(x / 46.0, seed)) + 0.16 * noise(vec2(x / 13.0, seed + 3.0));
    return body * body * height * ragged;
}

void main() {
    vec2 p = v_at * u_size;
    float w = u_size.x, h = u_size.y;
    float hz = u_horizon;
    vec3 moon = day_or_night(vec3(1.0), vec3(0.96));
    float to_moon = distance(p, u_moon.xy);

    // the paper's own unevenness, where the wash pooled
    float pool = cloud(p / vec2(420.0, 260.0) + 3.0);

    vec3 color;
    {
        // the sky: a darker band at the very top, light gathering low down
        float v = clamp(p.y / hz, 0.0, 1.0);
        vec3 top = day_or_night(vec3(0.765), vec3(0.050));
        vec3 mid = day_or_night(vec3(0.825), vec3(0.092));
        vec3 low = day_or_night(vec3(0.905), vec3(0.215));
        color = mix(top, mid, smoothstep(0.0, 0.42, v));
        color = mix(color, low, smoothstep(0.45, 1.0, v));
        color += (pool - 0.5) * day_or_night(vec3(0.050), vec3(0.030));

        // its halo, then the disc with a few stains on it
        float wide = exp(-to_moon / (u_moon.z * 6.0)) * 0.40;
        float close = exp(-max(to_moon - u_moon.z, 0.0) / (u_moon.z * 0.85)) * 0.26;
        vec3 air = day_or_night(vec3(0.700), vec3(0.440)); // by day the sun is left bare, its edge washed round
        color = mix(color, air, wide * u_glow);
        color = mix(color, mix(air, moon, 0.5 * u_dark), close * u_glow);
        float stains = cloud((p - u_moon.xy) / (u_moon.z * 0.75) + 40.0);
        vec3 face = moon * (1.0 - smoothstep(0.42, 0.75, stains) * mix(0.03, 0.15, u_dark));
        float disc = 1.0 - smoothstep(u_moon.z - 0.9, u_moon.z + 0.9, to_moon);
        color = mix(color, face, disc * mix(0.35, 1.0, u_glow));

        // long mist, thin bands of it, in front of the moon too
        float m = cloud(vec2(p.x / 520.0 + u_drift * 0.010, p.y / 46.0));
        float belt = smoothstep(0.10, 0.75, v) * (0.35 + 0.65 * smoothstep(0.5, 1.0, v));
        color = mix(color, low, smoothstep(0.48, 0.78, m) * belt * mix(0.55, 0.62, u_dark));

        // two islands, darkest along their backs, lost in mist at their feet
        for (int i = 0; i < 2; i++) {
            float near = float(i);
            float top_of = i == 0
                ? max(island(p.x, w * 0.18, w * 0.17, 40.0, 2.0), island(p.x, w * 0.33, w * 0.10, 21.0, 5.0))
                : max(island(p.x, w * 0.86, w * 0.13, 58.0, 9.0), island(p.x, w * 0.74, w * 0.09, 22.0, 12.0));
            float over = top_of - (hz - p.y);
            if (top_of > 0.5) {
                float edge = smoothstep(-0.6, 0.9, over);
                float wash = mix(1.0, 0.12, smoothstep(0.0, max(top_of, 8.0) * 0.95, over));
                vec3 ink = day_or_night(vec3(0.430), vec3(0.055));
                color = mix(color, ink, edge * wash * mix(0.42, 0.62, near) * mix(0.8, 1.0, u_dark));
            }
        }
    }

    // the water, from the horizon towards you
    if (p.y > hz - 46.0) {
        float deep = max(h - hz, 60.0);
        for (int i = 0; i < LAYERS; i++) {
            float n = float(i) / float(LAYERS - 1);
            float seed = float(i) * 2.17 + 0.6;
            float base = hz + deep * pow(n, 1.65) * 0.86;
            float top = i == 0 ? hz : base + swell(p.x, n, seed);
            float below = p.y - top;
            if (below < -1.5) continue;
            float cover = smoothstep(-0.8, 0.8, below);

            // the wash of this swell: strongest under its crest, thinning down
            vec3 far = day_or_night(vec3(0.760), vec3(0.165));
            vec3 near = day_or_night(vec3(0.575), vec3(0.030));
            vec3 ink = mix(far, near, pow(n, 0.8));
            float reach = mix(9.0, 110.0, n);
            vec3 thin = mix(ink, day_or_night(vec3(0.880), vec3(0.215)), mix(0.34, 0.48, n));
            float fade = smoothstep(0.0, reach, below);
            float mottled = cloud(vec2(p.x / mix(60.0, 240.0, n) + seed * 3.0, p.y / mix(8.0, 40.0, n)));
            vec3 wash = mix(ink, thin, clamp(fade * 0.9 + (mottled - 0.5) * 0.5, 0.0, 1.0));

            // drawn lines that follow the crest, the brush running dry along them
            float line = 0.0;
            if (i > 0) {
                for (int k = 0; k < 4; k++) {
                    float gap = float(k) * float(k + 2) * mix(1.1, 4.4, n);
                    float thick = mix(0.45, 1.15, n) * (1.0 - 0.17 * float(k));
                    float dry = smoothstep(0.34, 0.66, noise(vec2(p.x / mix(38.0, 150.0, n) + seed * 7.0 + float(k) * 5.0 + u_time * 0.02, float(k) * 3.0 + seed)));
                    float d = abs(below - gap - 0.8);
                    line = max(line, (1.0 - smoothstep(thick * 0.5, thick * 0.5 + 1.0, d)) * dry * (1.0 - 0.21 * float(k)));
                }
            }
            vec3 stroke = day_or_night(vec3(1.0), vec3(0.680));
            wash = mix(wash, stroke, line * mix(0.30, 0.55, n) * mix(1.0, 0.72, u_dark));

            // the moon's light on it, in broken strips that widen towards you
            float down = (p.y - hz) / deep;
            float spread = u_moon.z * (0.55 + 2.6 * down);
            float lane = exp(-pow((p.x - u_moon.x) / spread, 2.0));
            float strips = noise(vec2((p.x - u_moon.x) / mix(16.0, 90.0, down) + seed, p.y / mix(1.7, 7.5, down) - u_time * 0.35));
            strips = smoothstep(0.50, 0.74, strips + lane * 0.14);
            float up = clamp((hz - u_moon.y) / 60.0, 0.0, 1.0);
            wash = mix(wash, moon, lane * strips * u_glow * up * mix(0.50, 0.50, u_dark) * (1.0 - 0.60 * down));
            wash = mix(wash, moon, lane * 0.13 * u_glow * up * (1.0 - down));

            color = mix(color, wash, cover);
        }
        // a breath of mist lies along the horizon
        vec3 haze = day_or_night(vec3(0.915), vec3(0.235));
        float lying = exp(-pow((p.y - hz + 3.0) / 11.0, 2.0)) * (0.45 + 0.55 * cloud(vec2(p.x / 260.0 - u_drift * 0.013, 7.0)));
        color = mix(color, haze, lying * 0.62);
    }

    // the tooth of the paper, which also keeps the slow gradients smooth
    float grain = fract(sin(dot(floor(gl_FragCoord.xy), vec2(12.9898, 78.233))) * 43758.5453) - 0.5;
    float fibre = noise(p * vec2(0.31, 0.55) + 9.0) - 0.5;
    color += (grain * 0.014 + fibre * 0.006) * mix(1.25, 1.0, u_dark);
    o_color = vec4(clamp(color, 0.0, 1.0), 1.0);
}
