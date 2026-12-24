//! The brushed ring, painted by `ring.frag` into a texture of ours just before the
//! window is drawn. It's at rest most of the time; what it does shows what goes on:
//! it opens to listen, thins as it thinks, and its bristles and its ink follow the
//! voice.

use crate::voice::{self, Mode};
use crate::{Assist, Ring, ui};
use glow::HasContext;
use slint::ComponentHandle;
use std::cell::{Cell, RefCell};
use std::ffi::{CStr, c_void};
use std::num::NonZeroU32;
use std::time::{Duration, Instant};
use tubcal_core::Theme;

const VERTEX: &str = "
out vec2 v_at;
void main() {
    vec2 q = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
    v_at = q;
    gl_Position = vec4(q * 2.0 - 1.0, 0.0, 1.0);
}";
const PIXELS_MAX: f32 = 3_600_000.0;
/// While there's a voice (as often as it's measured), and at rest.
const ALIVE: Duration = Duration::from_millis(20);
const REST: Duration = Duration::from_millis(120);
const STROKES: &[u8] = include_bytes!("../ui/art/strokes.png");
/// The small one over other rooms: its side, and its radius, as `OverView` has it.
const SMALL: (f32, f32) = (64.0, 19.0);

struct Painter {
    gl: glow::Context,
    program: glow::Program,
    vao: glow::VertexArray,
    fbo: glow::Framebuffer,
    strokes: glow::Texture,
    tex: Option<glow::Texture>,
    size: (u32, u32),
    last: Option<Frame>,
}

/// Everything the picture depends on. The same one isn't painted twice.
#[derive(Clone, Debug, PartialEq)]
struct Frame {
    size: (f32, f32),
    pixels: (u32, u32),
    scale: f32,
    ring: [f32; 3],
    ink: [f32; 3],
    time: f32,
    /// drawn, open, dry, think, speak, hear, loud, step
    how: [f32; 8],
    bands: [f32; 24],
    past: [f32; 40],
}

/// What goes on, each eased towards what it should be.
#[derive(Clone, Copy, Debug)]
struct Mood {
    at: Option<Instant>,
    time: f64,
    drawn: f32,
    open: f32,
    dry: f32,
    think: f32,
    speak: f32,
    hear: f32,
    mode: Mode,
    talking: bool,
    posed: bool,
}

thread_local! {
    static PAINTER: RefCell<Option<Painter>> = const { RefCell::new(None) };
    static MOOD: Cell<Mood> = const {
        Cell::new(Mood { at: None, time: 7.0, drawn: 0.0, open: 0.06, dry: 0.15, think: 0.0, speak: 0.0, hear: 0.0, mode: Mode::Off, talking: false, posed: false })
    };
    static TIMER: slint::Timer = slint::Timer::default();
    static EVERY: Cell<Duration> = const { Cell::new(REST) };
    static ASKED: Cell<Option<Instant>> = const { Cell::new(None) };
}

fn still() -> bool {
    tubcal_core::ui().global::<Theme>().get_still()
}

fn redraw_window() {
    tubcal_core::ui().window().request_redraw();
}

/// The ring is on screen, here or small over another room.
pub fn show() {
    if !TIMER.with(|t| t.running()) {
        MOOD.with(|m| m.set(Mood { at: None, ..m.get() }));
        run(ALIVE);
    }
    redraw_window();
}

pub fn hide() {
    TIMER.with(|t| t.stop());
}

/// It's drawn anew, one stroke round.
pub fn draw() {
    MOOD.with(|m| m.set(Mood { drawn: 0.0, ..m.get() }));
    if TIMER.with(|t| t.running()) {
        run(ALIVE);
    }
}

pub fn mood(mode: Mode, talking: bool) {
    let was = MOOD.with(Cell::get);
    if was.mode != mode || was.talking != talking {
        MOOD.with(|m| m.set(Mood { mode, talking, ..was }));
        if TIMER.with(|t| t.running()) {
            run(ALIVE);
        }
    }
}

fn run(every: Duration) {
    if TIMER.with(|t| t.running()) && EVERY.with(Cell::get) == every {
        return;
    }
    EVERY.with(|e| e.set(every));
    TIMER.with(|t| t.start(slint::TimerMode::Repeated, every, tick));
}

fn tick() {
    let window = tubcal_core::ui();
    let window = window.window();
    if window.is_minimized() {
        if ASKED.with(|a| a.get().is_none_or(|t| t.elapsed() > Duration::from_millis(900))) {
            ASKED.with(|a| a.set(Some(Instant::now())));
            window.request_redraw();
        }
        return;
    }
    let still = still();
    let mut m = MOOD.with(Cell::get);
    let now = Instant::now();
    let dt = m.at.replace(now).map_or(0.0, |t| (now - t).as_secs_f64().min(0.3));
    m.time += dt;
    let dt = dt as f32;
    let mut moving = false;
    let mut to = |x: &mut f32, goal: f32, slow: f32| {
        if still || (*x - goal).abs() < 0.003 {
            *x = goal;
        } else {
            *x += (goal - *x) * (1.0 - (-dt / slow).exp());
            moving = true;
        }
    };
    if !m.posed {
        let on = |b: bool| if b { 1.0 } else { 0.0 };
        let hears = matches!(m.mode, Mode::Listening | Mode::Hearing);
        // open while there's somebody to listen to, nearly closed at rest
        to(&mut m.open, if hears { 0.17 } else { 0.055 }, 0.35);
        to(&mut m.dry, if m.mode == Mode::Thinking { 0.4 } else { 0.12 }, 0.5);
        to(&mut m.think, on(m.mode == Mode::Thinking), 0.3);
        to(&mut m.speak, on(m.mode == Mode::Speaking), 0.18);
        to(&mut m.hear, on(hears), 0.18);
    }
    if m.drawn < 1.0 {
        m.drawn = if still { 1.0 } else { (m.drawn + dt / 1.25).min(1.0) };
        moving = true;
    }
    MOOD.with(|x| x.set(m));
    let alive = moving || m.posed || (!still && !matches!(m.mode, Mode::Off | Mode::Asleep));
    if alive || !still || m.mode == Mode::Speaking {
        window.request_redraw();
    }
    run(if alive { ALIVE } else { REST });
}

/// The ring, drawn under the interface.
pub struct Ink;

impl tubcal_core::player::Painter for Ink {
    fn setup(&self, gl: tubcal_core::player::GetProc) {
        setup(gl);
    }
    fn paint(&self) {
        paint();
    }
    fn teardown(&self) {
        PAINTER.with(|p| p.borrow_mut().take());
    }
}

fn setup(loader: &dyn Fn(&CStr) -> *const c_void) {
    let gl = unsafe { glow::Context::from_loader_function_cstr(|s| loader(s)) };
    match unsafe { Painter::new(gl) } {
        Ok(p) => {
            PAINTER.with(|x| *x.borrow_mut() = Some(p));
            ui().global::<Ring>().set_ready(true);
        }
        Err(e) => eprintln!("tubcal: the ring can't be painted here: {e}"),
    }
}

/// A stroke starts fast and is slowed down at its end.
fn eased(t: f32) -> f32 {
    1.0 - (1.0 - t).powf(2.4)
}

fn paint() {
    if !TIMER.with(|t| t.running()) {
        return;
    }
    let g = ui().global::<Ring>();
    let small = ui().global::<Assist>().get_elsewhere();
    let (w, h, ring) = if small { (SMALL.0, SMALL.0, [SMALL.0 / 2.0, SMALL.0 / 2.0, SMALL.1]) } else { (g.get_width(), g.get_height(), [g.get_x(), g.get_y(), g.get_r()]) };
    if w < 40.0 || h < 40.0 || ring[2] < 4.0 {
        return;
    }
    let window = tubcal_core::ui();
    let scale = window.window().scale_factor().min((PIXELS_MAX / (w * h)).sqrt());
    let ink = window.global::<Theme>().get_ink();
    let still = still();
    let m = MOOD.with(Cell::get);
    let look = voice::look();
    // it breathes: two and a half pixels in nine seconds
    let breath = if still { 0.0 } else { (m.time * std::f64::consts::TAU / 9.0).sin() as f32 * 0.008 };
    let quiet = m.speak < 0.01 && m.hear < 0.01;
    let mut f = Frame {
        size: (w, h),
        pixels: ((w * scale).round().max(1.0) as u32, (h * scale).round().max(1.0) as u32),
        scale,
        ring: [ring[0], ring[1], ring[2] * (1.0 + breath + 0.035 * look.loud * m.speak)],
        ink: [f32::from(ink.red()) / 255.0, f32::from(ink.green()) / 255.0, f32::from(ink.blue()) / 255.0],
        time: if still || (quiet && m.think < 0.01) { 0.0 } else { (m.time % 3600.0) as f32 },
        how: [eased(m.drawn), m.open, m.dry, m.think, m.speak, m.hear, look.loud, 0.0],
        bands: look.bands,
        past: look.past,
    };
    if m.posed {
        let s = |i: usize, k: f64| ((i as f64 * k + m.time * 3.0).sin() * 0.5 + 0.5) as f32;
        f.bands = std::array::from_fn(|i| s(i, 0.9) * s(i, 0.31) * (1.0 - i as f32 / 30.0));
        f.past = std::array::from_fn(|i| {
            let t = m.time * 50.0 - i as f64;
            ((t * 0.21).sin().abs() * (t * 0.047).sin().abs()) as f32
        });
    } else if quiet {
        (f.bands, f.past) = ([0.0; 24], [0.0; 40]);
    }
    if still {
        f.past = [0.0; 40];
    }
    let made = PAINTER.with(|p| p.borrow_mut().as_mut()?.paint(f));
    if let Some((tex, size)) = made {
        let img = unsafe { slint::BorrowedOpenGLTextureBuilder::new_gl_2d_rgba_texture(tex, size.into()) }.origin(slint::BorrowedOpenGLTextureOrigin::TopLeft).build();
        g.set_picture(img);
    }
}

unsafe fn picture(gl: &glow::Context, png: &[u8]) -> Result<glow::Texture, String> {
    let img = image::load_from_memory_with_format(png, image::ImageFormat::Png).map_err(|e| e.to_string())?.to_luma_alpha8();
    let (w, h) = img.dimensions();
    unsafe {
        let t = gl.create_texture()?;
        gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, None);
        gl.bind_texture(glow::TEXTURE_2D, Some(t));
        // the window's renderer leaves these as it likes
        for (k, v) in [(glow::UNPACK_ALIGNMENT, 1), (glow::UNPACK_ROW_LENGTH, 0), (glow::UNPACK_SKIP_PIXELS, 0), (glow::UNPACK_SKIP_ROWS, 0)] {
            gl.pixel_store_i32(k, v);
        }
        gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RG8 as i32, w as i32, h as i32, 0, glow::RG, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(Some(img.as_raw())));
        gl.generate_mipmap(glow::TEXTURE_2D);
        for (k, v) in [
            (glow::TEXTURE_MIN_FILTER, glow::LINEAR_MIPMAP_LINEAR),
            (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
            (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
            (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
        ] {
            gl.tex_parameter_i32(glow::TEXTURE_2D, k, v as i32);
        }
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
        gl.bind_texture(glow::TEXTURE_2D, None);
        Ok(t)
    }
}

unsafe fn compile(gl: &glow::Context, fragment: &str) -> Result<glow::Program, String> {
    let v = gl.version();
    let head = match (v.is_embedded, v.major, v.minor) {
        (true, 3.., _) => "#version 300 es\nprecision highp float;\n",
        (false, 3, 0..=2) => "#version 130\n",
        (false, 3.., _) => "#version 330\n",
        _ => return Err(format!("OpenGL {}.{} is too old", v.major, v.minor)),
    };
    unsafe {
        let program = gl.create_program()?;
        for (kind, text) in [(glow::VERTEX_SHADER, VERTEX), (glow::FRAGMENT_SHADER, fragment)] {
            let shader = gl.create_shader(kind)?;
            gl.shader_source(shader, &format!("{head}{text}"));
            gl.compile_shader(shader);
            if !gl.get_shader_compile_status(shader) {
                return Err(gl.get_shader_info_log(shader));
            }
            gl.attach_shader(program, shader);
            gl.delete_shader(shader);
        }
        gl.link_program(program);
        if !gl.get_program_link_status(program) {
            return Err(gl.get_program_info_log(program));
        }
        Ok(program)
    }
}

impl Painter {
    unsafe fn new(gl: glow::Context) -> Result<Painter, String> {
        unsafe {
            let program = compile(&gl, include_str!("ring.frag"))?;
            let strokes = picture(&gl, STROKES)?;
            let (vao, fbo) = (gl.create_vertex_array()?, gl.create_framebuffer()?);
            Ok(Painter { gl, program, vao, fbo, strokes, tex: None, size: (0, 0), last: None })
        }
    }

    /// Returns the texture when it's a new one.
    fn paint(&mut self, f: Frame) -> Option<(NonZeroU32, (u32, u32))> {
        if self.last.as_ref() == Some(&f) {
            return None;
        }
        let gl = &self.gl;
        let mut fresh = None;
        unsafe {
            // the window's renderer keeps state of its own: clear what would spoil
            // the picture, and leave everything as it was found
            let fbo_was = gl.get_parameter_i32(glow::FRAMEBUFFER_BINDING);
            let mut viewport = [0i32; 4];
            gl.get_parameter_i32_slice(glow::VIEWPORT, &mut viewport);
            let caps = [glow::SCISSOR_TEST, glow::BLEND, glow::STENCIL_TEST, glow::DEPTH_TEST, glow::CULL_FACE];
            let were = caps.map(|c| gl.is_enabled(c));
            for c in caps {
                gl.disable(c);
            }
            gl.color_mask(true, true, true, true);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.fbo));
            let (w, h) = f.pixels;
            if self.tex.is_none() || self.size != f.pixels {
                if let Some(t) = self.tex.take() {
                    gl.delete_texture(t);
                }
                if let Ok(t) = gl.create_texture() {
                    gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, None);
                    gl.bind_texture(glow::TEXTURE_2D, Some(t));
                    let none = glow::PixelUnpackData::Slice(None);
                    gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, w as i32, h as i32, 0, glow::RGBA, glow::UNSIGNED_BYTE, none);
                    for (k, v) in [
                        (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                        (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                        (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                        (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
                    ] {
                        gl.tex_parameter_i32(glow::TEXTURE_2D, k, v as i32);
                    }
                    gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(t), 0);
                    self.tex = Some(t);
                    self.size = f.pixels;
                    fresh = Some((t.0, f.pixels));
                }
            }
            if self.tex.is_some() {
                gl.viewport(0, 0, w as i32, h as i32);
                gl.use_program(Some(self.program));
                gl.bind_vertex_array(Some(self.vao));
                let at = |name: &str| gl.get_uniform_location(self.program, name);
                gl.bind_sampler(0, None);
                gl.bind_texture(glow::TEXTURE_2D, Some(self.strokes));
                gl.uniform_1_i32(at("u_strokes").as_ref(), 0);
                gl.uniform_2_f32(at("u_size").as_ref(), f.size.0, f.size.1);
                gl.uniform_3_f32_slice(at("u_ring").as_ref(), &f.ring);
                gl.uniform_3_f32_slice(at("u_ink").as_ref(), &f.ink);
                gl.uniform_1_f32(at("u_scale").as_ref(), f.scale);
                gl.uniform_1_f32(at("u_time").as_ref(), f.time);
                for (name, v) in ["u_drawn", "u_open", "u_dry", "u_think", "u_speak", "u_hear", "u_loud", "u_step"].iter().zip(f.how) {
                    gl.uniform_1_f32(at(name).as_ref(), v);
                }
                gl.uniform_1_f32_slice(at("u_bands").as_ref(), &f.bands);
                gl.uniform_1_f32_slice(at("u_past").as_ref(), &f.past);
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, NonZeroU32::new(fbo_was as u32).map(glow::NativeFramebuffer));
            gl.viewport(viewport[0], viewport[1], viewport[2], viewport[3]);
            for (c, on) in caps.into_iter().zip(were) {
                if on { gl.enable(c) } else { gl.disable(c) }
            }
            gl.use_program(None);
            gl.bind_vertex_array(None);
            gl.bind_texture(glow::TEXTURE_2D, None);
        }
        self.last = Some(f);
        fresh
    }
}

/// For scripts and for drawing it up: holds it in a mood ("speak", "hear",
/// "think", "rest"; "off" lets it go).
#[cfg(debug_assertions)]
pub fn pose(how: &str) {
    let m = MOOD.with(Cell::get);
    let is = |s: &str| if how == s { 1.0 } else { 0.0 };
    MOOD.with(|x| {
        x.set(Mood {
            posed: how != "off",
            drawn: 1.0,
            open: if how == "hear" { 0.17 } else { 0.055 },
            dry: if how == "think" { 0.4 } else { 0.12 },
            think: is("think"),
            speak: is("speak"),
            hear: is("hear"),
            ..m
        })
    });
    show();
    run(ALIVE);
}

/// The shader again, from its file.
#[cfg(debug_assertions)]
pub fn redraw() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/src/ring.frag");
    let Ok(text) = std::fs::read_to_string(path) else { return };
    PAINTER.with(|p| {
        let mut p = p.borrow_mut();
        let Some(p) = p.as_mut() else { return };
        match unsafe { compile(&p.gl, &text) } {
            Ok(new) => {
                unsafe { p.gl.delete_program(p.program) };
                p.program = new;
                p.last = None;
            }
            Err(e) => eprintln!("ring.frag: {e}"),
        }
    });
    redraw_window();
}

impl Drop for Painter {
    fn drop(&mut self) {
        let gl = &self.gl;
        unsafe {
            for t in [Some(self.strokes), self.tex.take()].into_iter().flatten() {
                gl.delete_texture(t);
            }
            gl.delete_framebuffer(self.fbo);
            gl.delete_vertex_array(self.vao);
            gl.delete_program(self.program);
        }
    }
}
