//! The sea behind the podcasts: `sea.frag`, painted into a texture of ours
//! just before the window is drawn, and shown by the pages as an ordinary
//! image. It moves with the sound: an easy swell while something plays, next
//! to nothing when it's paused, and not at all when motion is off.

use crate::{Sea, Sound, Theme, ui};
use glow::HasContext;
use slint::ComponentHandle;
use std::cell::{Cell, RefCell};
use std::ffi::{CStr, c_void};
use std::num::NonZeroU32;
use std::time::{Duration, Instant};

const VERTEX: &str = "
out vec2 v_at;
void main() {
    vec2 q = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
    v_at = q;
    gl_Position = vec4(q * 2.0 - 1.0, 0.0, 1.0);
}";
/// A bigger picture than this is painted smaller and stretched: it's all soft
/// shapes, and the graphics chip has better things to do.
const PIXELS_MAX: f32 = 2_400_000.0;
const PLAYING: Duration = Duration::from_millis(33);
const RESTING: Duration = Duration::from_millis(90);

struct Painter {
    gl: glow::Context,
    program: glow::Program,
    vao: glow::VertexArray,
    fbo: glow::Framebuffer,
    tex: Option<glow::Texture>,
    size: (u32, u32),
    last: Option<Look>,
}

/// Everything the picture depends on. The same look isn't painted twice.
#[derive(Clone, Copy, PartialEq)]
struct Look {
    size: (f32, f32),
    pixels: (u32, u32),
    time: f32,
    drift: f32,
    horizon: f32,
    moon: (f32, f32, f32),
    glow: f32,
    dark: f32,
    swell: f32,
}

struct Water {
    at: Option<Instant>,
    time: f64,
    drift: f64,
    /// How fast it moves, 0..1, on its way to what the sound asks for.
    pace: f64,
    dark: f64,
    /// Horizon, moon x, y and radius, and its light: on their way to what the
    /// page asks for, so the tide goes out and the moon crosses over instead
    /// of jumping. None: the page has just opened, it starts in place.
    sky: Option<[f32; 5]>,
}

thread_local! {
    static PAINTER: RefCell<Option<Painter>> = const { RefCell::new(None) };
    // it starts somewhere pleasant, not flat
    static WATER: RefCell<Water> = const { RefCell::new(Water { at: None, time: 20.0, drift: 30.0, pace: 0.0, dark: -1.0, sky: None }) };
    static TIMER: slint::Timer = slint::Timer::default();
    static RESTS: Cell<bool> = const { Cell::new(false) };
    static MOVING: Cell<bool> = const { Cell::new(true) };
    static ASKED: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// The setting: whether it moves at all.
pub fn set_moving(on: bool) {
    MOVING.with(|m| m.set(on));
    if TIMER.with(|t| t.running()) {
        ui().window().request_redraw();
    }
}

fn still() -> bool {
    ui().global::<Theme>().get_still() || !MOVING.with(|m| m.get())
}

/// The room is on screen: the water may move.
pub fn show() {
    if !TIMER.with(|t| t.running()) {
        WATER.with(|w| {
            let mut w = w.borrow_mut();
            w.at = None;
            w.sky = None;
        });
        run(PLAYING);
    }
    ui().window().request_redraw();
}

/// The sound changed: if the water is there, it picks up at once.
pub fn show_if_open() {
    if TIMER.with(|t| t.running()) {
        run(PLAYING);
    }
}

fn wanted() -> [f32; 5] {
    let sea = ui().global::<Sea>();
    [sea.get_horizon(), sea.get_moon_x(), sea.get_moon_y(), sea.get_moon_r().max(4.0), sea.get_glow().clamp(0.0, 1.0)]
}

pub fn hide() {
    TIMER.with(|t| t.stop());
}

fn run(every: Duration) {
    RESTS.with(|r| r.set(every == RESTING));
    TIMER.with(|t| t.start(slint::TimerMode::Repeated, every, tick));
}

fn tick() {
    let window = ui().window();
    if window.is_minimized() {
        // Slint only asks the system again when a redraw is wanted, and drops
        // the redraw if the window is still away: ask now and then, or the sea
        // would stand still after you come back
        if ASKED.with(|a| a.get().is_none_or(|t| t.elapsed() > Duration::from_millis(700))) {
            ASKED.with(|a| a.set(Some(Instant::now())));
            window.request_redraw();
        }
        return;
    }
    let sound = ui().global::<Sound>();
    let playing = sound.get_active() && !sound.get_paused() && !sound.get_ended();
    let dark = if ui().global::<Theme>().get_dark() { 1.0 } else { 0.0 };
    let still = still();
    let (moved, settled) = WATER.with(|w| {
        let mut w = w.borrow_mut();
        let now = Instant::now();
        let dt = w.at.replace(now).map(|t| (now - t).as_secs_f64().min(0.25)).unwrap_or(0.0);
        let want = if still {
            0.0
        } else if playing {
            1.0
        } else {
            0.16
        };
        // a few seconds to get going, a few more to settle
        let ease = if still { 1.0 } else { 1.0 - (-dt / if want > w.pace { 2.2 } else { 3.0 }).exp() };
        w.pace += (want - w.pace) * ease;
        w.time += dt * w.pace;
        w.drift += dt * if still { 0.0 } else { 0.4 + 0.6 * w.pace };
        let turning = (w.dark - dark).abs() > 0.002;
        if w.dark < 0.0 || still || !turning {
            w.dark = dark;
        } else {
            w.dark += (dark - w.dark) * (1.0 - (-dt / 0.28).exp());
        }
        let want = wanted();
        let share = if still { 1.0 } else { 1.0 - (-dt as f32 / 0.24).exp() };
        let mut gliding = false;
        if let Some(sky) = &mut w.sky {
            for (now, want) in sky.iter_mut().zip(want) {
                if (*now - want).abs() < 0.3 && want > 1.0 || (*now - want).abs() < 0.004 {
                    *now = want;
                } else {
                    *now += (want - *now) * share;
                    gliding = true;
                }
            }
        }
        (!still || turning || gliding, !playing && w.pace < 0.2 && !turning && !gliding)
    });
    if moved {
        window.request_redraw();
    }
    if settled != RESTS.with(|r| r.get()) {
        run(if settled { RESTING } else { PLAYING });
    }
}

/// The sea, drawn under the interface.
pub struct Night;

impl crate::player::Painter for Night {
    fn setup(&self, gl: crate::player::GetProc) {
        setup(gl);
    }
    fn paint(&self) {
        paint();
    }
    fn teardown(&self) {
        teardown();
    }
}

/// While the window sets up OpenGL.
fn setup(loader: &dyn Fn(&CStr) -> *const c_void) {
    let gl = unsafe { glow::Context::from_loader_function_cstr(|s| loader(s)) };
    match unsafe { Painter::new(gl) } {
        Ok(p) => {
            PAINTER.with(|x| *x.borrow_mut() = Some(p));
            ui().global::<Sea>().set_ready(true);
        }
        Err(e) => eprintln!("tubcal: the sea can't be painted here: {e}"),
    }
}

fn teardown() {
    PAINTER.with(|p| p.borrow_mut().take());
}

/// Before the window is drawn: paint the sea as the page wants it now.
fn paint() {
    if !TIMER.with(|t| t.running()) {
        return;
    }
    let sea = ui().global::<Sea>();
    let (w, h) = (sea.get_width(), sea.get_height());
    if w < 40.0 || h < 40.0 {
        return;
    }
    let mut scale = ui().window().scale_factor();
    scale = scale.min((PIXELS_MAX / (w * h)).sqrt());
    let look = WATER.with(|water| {
        let mut water = water.borrow_mut();
        let sky = *water.sky.get_or_insert_with(wanted);
        Look {
            size: (w, h),
            pixels: ((w * scale).round() as u32, (h * scale).round() as u32),
            time: water.time as f32,
            drift: water.drift as f32,
            horizon: sky[0],
            moon: (sky[1], sky[2], sky[3]),
            glow: sky[4],
            dark: water.dark.max(0.0) as f32,
            swell: 0.86 + 0.14 * water.pace as f32,
        }
    });
    let made = PAINTER.with(|p| p.borrow_mut().as_mut().and_then(|p| p.paint(look)));
    if let Some((tex, size)) = made {
        let img = unsafe { slint::BorrowedOpenGLTextureBuilder::new_gl_2d_rgba_texture(tex, size.into()) }
            .origin(slint::BorrowedOpenGLTextureOrigin::TopLeft)
            .build();
        sea.set_picture(img);
    }
}

impl Painter {
    unsafe fn new(gl: glow::Context) -> Result<Painter, String> {
        let v = gl.version();
        let head = match (v.is_embedded, v.major, v.minor) {
            (true, 3.., _) => "#version 300 es\nprecision highp float;\n",
            (false, 3, 0..=2) => "#version 130\n",
            (false, 3.., _) => "#version 330\n",
            _ => return Err(format!("OpenGL {}.{} is too old", v.major, v.minor)),
        };
        unsafe {
            let program = gl.create_program()?;
            for (kind, text) in [(glow::VERTEX_SHADER, VERTEX), (glow::FRAGMENT_SHADER, include_str!("sea.frag"))] {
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
            let (vao, fbo) = (gl.create_vertex_array()?, gl.create_framebuffer()?);
            Ok(Painter { gl, program, vao, fbo, tex: None, size: (0, 0), last: None })
        }
    }

    /// Returns the texture when it's a new one.
    fn paint(&mut self, look: Look) -> Option<(NonZeroU32, (u32, u32))> {
        if self.last == Some(look) {
            return None;
        }
        self.last = Some(look);
        let gl = &self.gl;
        unsafe {
            // the window's renderer keeps state of its own: clear what would
            // spoil the picture, and leave everything as it was found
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

            let mut fresh = None;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.fbo));
            let (w, h) = look.pixels;
            if self.tex.is_none() || self.size != look.pixels {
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
                    self.size = look.pixels;
                    fresh = Some((t.0, look.pixels));
                }
            }
            if self.tex.is_some() {
                gl.viewport(0, 0, w as i32, h as i32);
                gl.use_program(Some(self.program));
                gl.bind_vertex_array(Some(self.vao));
                let at = |name: &str| gl.get_uniform_location(self.program, name);
                gl.uniform_2_f32(at("u_size").as_ref(), look.size.0, look.size.1);
                gl.uniform_3_f32(at("u_moon").as_ref(), look.moon.0, look.moon.1, look.moon.2);
                for (name, v) in [
                    ("u_time", look.time),
                    ("u_drift", look.drift),
                    ("u_horizon", look.horizon),
                    ("u_glow", look.glow),
                    ("u_dark", look.dark),
                    ("u_swell", look.swell),
                ] {
                    gl.uniform_1_f32(at(name).as_ref(), v);
                }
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
            fresh
        }
    }
}

impl Drop for Painter {
    fn drop(&mut self) {
        let gl = &self.gl;
        unsafe {
            if let Some(t) = self.tex.take() {
                gl.delete_texture(t);
            }
            gl.delete_framebuffer(self.fbo);
            gl.delete_vertex_array(self.vao);
            gl.delete_program(self.program);
        }
    }
}

#[cfg(debug_assertions)]
pub fn probe() -> String {
    let sea = ui().global::<Sea>();
    WATER.with(|w| {
        let w = w.borrow();
        format!(
            "sea ready={} running={} {}x{} horizon={} moon={},{} time={:.2} pace={:.2} shows={}",
            sea.get_ready(),
            TIMER.with(|t| t.running()),
            sea.get_width(),
            sea.get_height(),
            sea.get_horizon(),
            sea.get_moon_x(),
            sea.get_moon_y(),
            w.time,
            w.pace,
            slint::Model::row_count(&ui().global::<crate::Podcasts>().get_shows()),
        )
    })
}
