// The garden the games are played in: raked sand seen from the veranda. Fine
// lines run across and bend round whatever stands on it (the board, a few
// stones), the shadow of a maple moves a little, and a move sends one slow wave
// through the lines. Greys only, and stronger ones than you see: the page's own
// paper is laid over the picture, part see-through (GardenView). All lengths
// are in the interface's own pixels, y down.

uniform vec2 u_size;
uniform float u_time;
uniform float u_dark;     // 1 in the evening colours, 0 by day
uniform float u_scale;    // pixels painted for each of the interface's
uniform vec4 u_board;     // the board's middle and half its size; 0 wide: none
uniform vec4 u_stones[3]; // each stone's middle, half its width, how far its rings go
uniform vec4 u_rings[6];  // x, y, seconds since the move (under 0: none), strength
uniform vec3 u_tall;      // each stone's height for its width
uniform sampler2D u_stone0;
uniform sampler2D u_stone1;
uniform sampler2D u_stone2;
uniform sampler2D u_leaves;

in vec2 v_at;             // 0..1, y down
out vec4 o_color;

const float GAP = 11.5;   // from one line to the next
const float TAU = 6.28318;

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

float from_board(vec2 p) {
    vec2 q = abs(p - u_board.xy) - u_board.zw + 9.0;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - 9.0;
}
// A stone stands on a flattened round of sand.
float from_stone(vec2 p, vec4 s, float tall) {
    vec2 r = s.z * vec2(1.03, clamp(tall, 0.50, 0.72) * 0.98);
    vec2 q = p - s.xy - vec2(0.0, s.z * max(tall - 0.72, 0.0) * 0.85);
    float k = length(q / r);
    return k < 0.05 ? -s.z : k * (k - 1.0) / length(q / (r * r));
}

// Which line of the rake a point lies on, in lines: rings near what stands
// there, long lines everywhere else. y: how near the border between the two is.
vec2 rake(vec2 p) {
    float lines = p.y + 10.0 * sin(p.x / 310.0 + 0.8) + 5.0 * sin(p.x / 127.0 + p.y / 480.0);
    float at = lines / GAP + 400.0, edge = 1e3;
    float best = 1e5;
    if (u_board.z > 1.0) {
        float d = from_board(p), reach = 6.0 * GAP;
        if (d < reach) { at = d / GAP; best = d; }
        edge = min(edge, abs(d - reach));
    }
    for (int i = 0; i < 3; i++) {
        if (u_stones[i].z < 1.0) continue;
        float d = from_stone(p, u_stones[i], i == 0 ? u_tall.x : i == 1 ? u_tall.y : u_tall.z), reach = u_stones[i].w * GAP;
        if (d < reach && d < best) { at = d / GAP; best = d; }
        // only a border that shows
        if (best > d - 0.01 || best > 1e4) edge = min(edge, abs(d - reach));
    }
    return vec2(at, edge);
}

// How far the lines are pushed by the waves that pass.
float waves(vec2 p) {
    float sum = 0.0;
    for (int i = 0; i < 6; i++) {
        vec4 r = u_rings[i];
        if (r.z < 0.0) continue;
        float d = length(p - r.xy);
        // most moves are made under the board: it's out on the sand after two seconds
        float front = 20.0 + 175.0 * pow(r.z, 0.78);
        float near = exp(-pow((d - front) / (46.0 + 14.0 * r.z), 2.0));
        sum += sin((d - front) / 24.0) * near * r.w * exp(-r.z * 0.20) * smoothstep(0.0, 0.25, r.z) * (1.0 - smoothstep(8.0, 11.0, r.z));
    }
    return sum;
}

vec4 stone(int i, vec2 uv) {
    if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0) return vec4(0.0);
    vec2 t = i == 0 ? texture(u_stone0, uv).rg : i == 1 ? texture(u_stone1, uv).rg : texture(u_stone2, uv).rg;
    return vec4(t.r, 0.0, 0.0, t.g);
}

float leaves(vec2 p, vec2 at, float size, float turn, float soft) {
    vec2 q = (p - at) / size;
    float s = sin(turn), c = cos(turn);
    q = vec2(q.x * c - q.y * s, q.x * s + q.y * c);
    vec2 uv = vec2(q.x + 1.0, q.y);
    vec2 in_ = smoothstep(vec2(0.0), vec2(0.03), uv) * smoothstep(vec2(1.0), vec2(0.99), uv);
    return textureLod(u_leaves, clamp(uv, 0.0, 1.0), soft).r * in_.x * in_.y;
}

void main() {
    vec2 p = v_at * u_size;
    float px = 1.0 / u_scale;

    // the lines, and how they slope at this point
    float wave = waves(p);
    vec2 here = rake(p);
    float dx = rake(p + vec2(0.7, 0.0)).x - here.x, dy = rake(p + vec2(0.0, 0.7)).x - here.x;
    vec2 slope = vec2(dx, dy);
    // across a border the two sides have nothing to do with each other
    slope = length(slope) > 0.5 ? vec2(0.0, 0.7 / GAP) : slope;
    slope *= GAP / 0.7;
    // a hand held the rake: it isn't quite even
    float at = here.x + (noise(p / vec2(90.0, 60.0)) - 0.5) * 0.34 + wave * 0.62;
    float a = at * TAU;
    float groove = pow(0.5 + 0.5 * cos(a), 2.2);        // 1 where a tine went
    float lit = sin(a) * (0.75 + 0.25 * cos(a));
    float side = dot(slope, normalize(vec2(-0.42, -0.91)));
    float worn = 0.62 + 0.62 * (cloud(p / vec2(360.0, 250.0) + 3.0) - 0.5) + 0.25 * noise(p / 23.0);
    worn *= smoothstep(0.0, 5.0, here.y) * 0.85 + 0.15;

    float c = day_or_night(0.872, 0.168);
    // where the light falls, and drifts
    c += (cloud(p / vec2(620.0, 420.0) + vec2(u_time * 0.004, 0.0)) - 0.5) * day_or_night(0.085, 0.060);
    c += (0.5 - v_at.y) * day_or_night(0.030, 0.030);
    c -= lit * side * worn * day_or_night(0.088, 0.056);
    c -= groove * worn * day_or_night(0.075, 0.034);
    c += (1.0 - groove) * wave * day_or_night(0.040, 0.030);
    // the sand itself
    vec2 grain = floor(p * min(u_scale, 1.5));
    c += (hash(grain) - 0.5) * day_or_night(0.052, 0.034) + (hash(grain * 0.5 + 9.0) - 0.5) * day_or_night(0.026, 0.018);

    // the board's shadow on the sand
    if (u_board.z > 1.0) {
        float d = from_board(p - vec2(7.0, 12.0));
        c -= day_or_night(0.30, 0.115) * exp(-max(d, 0.0) / 13.0) * step(-60.0, d);
        c -= day_or_night(0.10, 0.045) * exp(-max(d, 0.0) / 48.0);
    }

    for (int i = 0; i < 3; i++) {
        vec4 s = u_stones[i];
        if (s.z < 1.0) continue;
        float tall = i == 0 ? u_tall.x : i == 1 ? u_tall.y : u_tall.z;
        // its shadow lies to the lower right
        float d = from_stone(p - vec2(s.z * 0.13, s.z * 0.10), s, tall);
        c -= day_or_night(0.34, 0.120) * (1.0 - smoothstep(-s.z * 0.30, s.z * 0.20, d));
        vec2 half_ = s.z * vec2(1.0, tall);
        vec4 t = stone(i, (p - s.xy) / half_ * 0.5 + 0.5);
        // a little darker and flatter than it was painted, and it stands in the sand
        float body = mix(0.10 + 0.72 * t.r, 0.020 + 0.235 * t.r, u_dark);
        float foot = (p.y - s.y) / half_.y;
        body *= 1.0 - 0.25 * smoothstep(0.55, 1.0, foot);
        c = mix(c, body, t.a * (1.0 - 0.75 * smoothstep(0.90, 1.0, foot) * noise(p / 5.0)));
    }

    // the maple's shadow over everything, close at the twigs and soft at the tips
    float big = clamp(min(u_size.x * 0.62, u_size.y * 0.98), 380.0, 980.0);
    float swing = sin(u_time * 0.21) * 0.6 + sin(u_time * 0.133 + 1.7) * 0.4;
    vec2 from = vec2(u_size.x + 36.0 + 5.0 * swing, -34.0 + 2.5 * sin(u_time * 0.17 + 0.6));
    vec2 q = p + 2.2 * vec2(sin(u_time * 0.31 + p.y / 130.0), cos(u_time * 0.27 + p.x / 150.0));
    float shade = leaves(q, from, big, 0.012 * swing, 2.4) * 0.68 + leaves(q + vec2(15.0, 19.0), from, big, 0.016 * swing, 3.6) * 0.40;
    c -= min(shade, 1.0) * day_or_night(0.150, 0.066);

    c = clamp(c, 0.0, 1.0);
    // warm, like the paper it's under
    o_color = vec4(c * vec3(1.0, 0.985, 0.955), 1.0);
}
