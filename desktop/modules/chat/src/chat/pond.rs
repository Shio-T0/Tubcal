//! The pond behind the chats: `pond.frag`, painted into a texture of ours just
//! before the window is drawn, and shown by the page as an ordinary image. It
//! hardly moves. A message sends a ring across it, and then it's still again.

use crate::{Pond, Theme, ui};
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
/// It's all soft shapes: a bigger picture than this is painted smaller.
const PIXELS_MAX: f32 = 1_500_000.0;
/// While a ring crosses the water, on the bare pond, and behind words.
const RINGING: Duration = Duration::from_millis(33);
const BARE: Duration = Duration::from_millis(80);
const QUIET: Duration = Duration::from_millis(400);
/// A ring is gone after this long.
const LASTS: f32 = 7.0;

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
    shore: f32,
    right: bool,
    dark: f32,
    life: f32,
    rings: [[f32; 4]; 6],
}

#[derive(Clone, Copy)]
struct Fell {
    /// Where, as shares of the open water, from its left edge.
    at: (f32, f32),
    when: Instant,
    strength: f32,
}

struct Water {
    at: Option<Instant>,
    time: f64,
    dark: f64,
    life: f64,
    rings: Vec<Fell>,
    /// Where the next ring falls, so two in a row don't fall together.
    turn: u32,
}

thread_local! {
    static PAINTER: RefCell<Option<Painter>> = const { RefCell::new(None) };
    static WATER: RefCell<Water> = const { RefCell::new(Water { at: None, time: 40.0, dark: -1.0, life: -1.0, rings: Vec::new(), turn: 0 }) };
    static TIMER: slint::Timer = slint::Timer::default();
    static EVERY: Cell<Duration> = const { Cell::new(QUIET) };
    static ASKED: Cell<Option<Instant>> = const { Cell::new(None) };
}

fn still() -> bool {
    ui().global::<Theme>().get_still()
}

/// The room is on screen.
pub fn show() {
    if !ui().global::<Pond>().get_shown() {
        return;
    }
    if !TIMER.with(|t| t.running()) {
        WATER.with(|w| w.borrow_mut().at = None);
        run(BARE);
    }
    ui().window().request_redraw();
}

pub fn hide() {
    TIMER.with(|t| t.stop());
    WATER.with(|w| w.borrow_mut().rings.clear());
}

/// Something fell in: theirs far out, yours near you.
pub fn ripple(mine: bool) {
    if still() || !TIMER.with(|t| t.running()) {
        return;
    }
    WATER.with(|w| {
        let mut w = w.borrow_mut();
        w.turn = w.turn.wrapping_add(1);
        let (a, b) = ((w.turn as f32 * 0.618).fract(), (w.turn as f32 * 0.414).fract());
        let at = if mine { (0.52 + 0.26 * a, 0.72 + 0.12 * b) } else { (0.20 + 0.36 * a, 0.22 + 0.26 * b) };
        if w.rings.len() == 6 {
            w.rings.remove(0);
        }
        w.rings.push(Fell { at, when: Instant::now(), strength: if mine { 1.0 } else { 0.85 } });
    });
    run(RINGING);
}

/// You pressed the bare water.
pub fn touch(x: f32, y: f32) {
    if still() || !TIMER.with(|t| t.running()) {
        return;
    }
    let p = ui().global::<Pond>();
    let (w, h, s) = (p.get_width(), p.get_height(), p.get_shore());
    if w <= s || h < 1.0 {
        return;
    }
    WATER.with(|wa| {
        let mut wa = wa.borrow_mut();
        if wa.rings.len() == 6 {
            wa.rings.remove(0);
        }
        let from = if p.get_right() { 0.0 } else { s };
        wa.rings.push(Fell { at: ((x - from) / (w - s), y / h), when: Instant::now(), strength: 0.9 });
    });
    run(RINGING);
}

fn run(every: Duration) {
    if TIMER.with(|t| t.running()) && EVERY.with(|e| e.get()) == every {
        return;
    }
    EVERY.with(|e| e.set(every));
    TIMER.with(|t| t.start(slint::TimerMode::Repeated, every, tick));
}

fn tick() {
    let window = ui().window();
    if window.is_minimized() {
        // Slint only asks the system again when a redraw is wanted: ask now
        // and then, or the pond would stand still after you come back
        if ASKED.with(|a| a.get().is_none_or(|t| t.elapsed() > Duration::from_millis(900))) {
            ASKED.with(|a| a.set(Some(Instant::now())));
            window.request_redraw();
        }
        return;
    }
    let dark = if ui().global::<Theme>().get_dark() { 1.0 } else { 0.0 };
    let bare = 1.0 - f64::from(ui().global::<Pond>().get_calm()).clamp(0.0, 1.0);
    let still = still();
    let (moved, next) = WATER.with(|w| {
        let mut w = w.borrow_mut();
        let now = Instant::now();
        let dt = w.at.replace(now).map(|t| (now - t).as_secs_f64().min(0.5)).unwrap_or(0.0);
        w.rings.retain(|r| r.when.elapsed().as_secs_f32() < LASTS);
        let mut turning = false;
        let mut to = |v: &mut f64, want: f64, over: f64| {
            if *v < 0.0 || still || (*v - want).abs() < 0.004 {
                turning |= *v != want;
                *v = want;
            } else {
                *v += (want - *v) * (1.0 - (-dt / over).exp());
                turning = true;
            }
        };
        let (mut d, mut l) = (w.dark, w.life);
        to(&mut d, dark, 0.28);
        to(&mut l, bare, 0.5);
        (w.dark, w.life) = (d, l);
        if !still {
            w.time += dt;
        }
        let next = if !w.rings.is_empty() || turning { RINGING } else if bare > 0.5 && !still { BARE } else { QUIET };
        (!still || turning, next)
    });
    if moved {
        window.request_redraw();
    }
    run(next);
}

/// The pond, drawn under the interface.
pub struct Still;

impl crate::player::Painter for Still {
    fn setup(&self, gl: crate::player::GetProc) {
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
            ui().global::<Pond>().set_ready(true);
        }
        Err(e) => eprintln!("tubcal: the pond can't be painted here: {e}"),
    }
}

/// Before the window is drawn: paint the pond as the page wants it now.
fn paint() {
    if !TIMER.with(|t| t.running()) {
        return;
    }
    let pond = ui().global::<Pond>();
    let (w, h, shore, right) = (pond.get_width(), pond.get_height(), pond.get_shore(), pond.get_right());
    if w < 40.0 || h < 40.0 {
        return;
    }
    let scale = ui().window().scale_factor().min((PIXELS_MAX / (w * h)).sqrt());
    let look = WATER.with(|wa| {
        let wa = wa.borrow();
        let mut rings = [[0.0, 0.0, -1.0, 0.0]; 6];
        for (r, f) in rings.iter_mut().zip(&wa.rings) {
            // the painting is turned round, a ring isn't
            let across = if right { 1.0 - f.at.0 } else { f.at.0 };
            *r = [shore + (w - shore) * across, h * f.at.1, f.when.elapsed().as_secs_f32(), f.strength];
        }
        Look {
            size: (w, h),
            pixels: ((w * scale).round() as u32, (h * scale).round() as u32),
            time: wa.time as f32,
            shore,
            right,
            dark: wa.dark.max(0.0) as f32,
            life: wa.life.max(0.0) as f32,
            rings,
        }
    });
    let made = PAINTER.with(|p| p.borrow_mut().as_mut().and_then(|p| p.paint(look)));
    if let Some((tex, size)) = made {
        let img = unsafe { slint::BorrowedOpenGLTextureBuilder::new_gl_2d_rgba_texture(tex, size.into()) }
            .origin(slint::BorrowedOpenGLTextureOrigin::TopLeft)
            .build();
        pond.set_picture(img);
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
            for (kind, text) in [(glow::VERTEX_SHADER, VERTEX), (glow::FRAGMENT_SHADER, include_str!("pond.frag"))] {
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
                for (name, v) in [("u_time", look.time), ("u_shore", look.shore), ("u_right", if look.right { 1.0 } else { 0.0 }), ("u_dark", look.dark), ("u_life", look.life)] {
                    gl.uniform_1_f32(at(name).as_ref(), v);
                }
                gl.uniform_4_f32_slice(at("u_rings").as_ref(), look.rings.as_flattened());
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
