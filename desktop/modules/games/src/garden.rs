//! The raked garden behind the games: `garden.frag`, painted into a texture of
//! ours just before the window is drawn, and shown by the page as an ordinary
//! image. It's nearly still. A move sends one slow wave through the sand.

use crate::{Garden, Theme, ui};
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
/// The lines are fine ones: painted at the screen's own size up to here.
const PIXELS_MAX: f32 = 4_200_000.0;
/// While a wave crosses the sand, and while only the leaves move.
const PASSING: Duration = Duration::from_millis(33);
const QUIET: Duration = Duration::from_millis(140);
/// A wave is gone after this long.
const LASTS: f32 = 11.0;
const PICTURES: [&[u8]; 4] =
    [include_bytes!("../ui/art/stone-1.png"), include_bytes!("../ui/art/stone-2.png"), include_bytes!("../ui/art/stone-3.png"), include_bytes!("../ui/art/leaves.png")];

struct Painter {
    gl: glow::Context,
    program: glow::Program,
    vao: glow::VertexArray,
    fbo: glow::Framebuffer,
    pictures: [glow::Texture; 4],
    tall: [f32; 3],
    tex: Option<glow::Texture>,
    size: (u32, u32),
    last: Option<Look>,
}

/// Everything the picture depends on. The same look isn't painted twice.
#[derive(Clone, Copy, PartialEq)]
struct Look {
    size: (f32, f32),
    pixels: (u32, u32),
    scale: f32,
    time: f32,
    dark: f32,
    board: [f32; 4],
    stones: [[f32; 4]; 3],
    rings: [[f32; 4]; 6],
}

struct Sand {
    at: Option<Instant>,
    time: f64,
    dark: f64,
    waves: Vec<((f32, f32), Instant, f32)>,
}

thread_local! {
    static PAINTER: RefCell<Option<Painter>> = const { RefCell::new(None) };
    static SAND: RefCell<Sand> = const { RefCell::new(Sand { at: None, time: 11.0, dark: -1.0, waves: Vec::new() }) };
    static TIMER: slint::Timer = slint::Timer::default();
    static EVERY: Cell<Duration> = const { Cell::new(QUIET) };
    static ASKED: Cell<Option<Instant>> = const { Cell::new(None) };
}

fn still() -> bool {
    ui().global::<Theme>().get_still()
}

/// The room is on screen.
pub fn show() {
    if !crate::ui().global::<Garden>().get_shown() {
        return;
    }
    if !TIMER.with(|t| t.running()) {
        SAND.with(|w| w.borrow_mut().at = None);
        run(QUIET);
    }
    ui().window().request_redraw();
}

pub fn hide() {
    TIMER.with(|t| t.stop());
    SAND.with(|w| w.borrow_mut().waves.clear());
}

/// Something was put down there, in the page's own pixels.
pub fn wave(x: f32, y: f32, strength: f32) {
    if still() || !TIMER.with(|t| t.running()) {
        return;
    }
    SAND.with(|w| {
        let mut w = w.borrow_mut();
        if w.waves.len() == 6 {
            w.waves.remove(0);
        }
        w.waves.push(((x, y), Instant::now(), strength));
    });
    run(PASSING);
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
        // and then, or the garden would stand still after you come back
        if ASKED.with(|a| a.get().is_none_or(|t| t.elapsed() > Duration::from_millis(900))) {
            ASKED.with(|a| a.set(Some(Instant::now())));
            window.request_redraw();
        }
        return;
    }
    let dark = if ui().global::<Theme>().get_dark() { 1.0 } else { 0.0 };
    let still = still();
    let (moved, next) = SAND.with(|w| {
        let mut w = w.borrow_mut();
        let now = Instant::now();
        let dt = w.at.replace(now).map(|t| (now - t).as_secs_f64().min(0.5)).unwrap_or(0.0);
        w.waves.retain(|r| r.1.elapsed().as_secs_f32() < LASTS);
        let turning = w.dark != dark;
        if w.dark < 0.0 || still || (w.dark - dark).abs() < 0.004 {
            w.dark = dark;
        } else {
            w.dark += (dark - w.dark) * (1.0 - (-dt / 0.28).exp());
        }
        if !still {
            w.time += dt;
        }
        (!still || turning, if !w.waves.is_empty() || turning { PASSING } else { QUIET })
    });
    if moved {
        window.request_redraw();
    }
    run(next);
}

/// The garden, drawn under the interface.
pub struct Raked;

impl crate::player::Painter for Raked {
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
            crate::ui().global::<Garden>().set_ready(true);
        }
        Err(e) => eprintln!("tubcal: the garden can't be painted here: {e}"),
    }
}

/// Where the stones stand. With a board they keep to the sand it leaves; on the
/// other pages they lie low on the right, where no card covers them for long.
fn stones(w: f32, h: f32, board: [f32; 4], tall: [f32; 3]) -> [[f32; 4]; 3] {
    let none = [0.0; 4];
    if board[2] > 1.0 {
        let (left, below) = (board[0] - board[2], h - board[1] - board[3]);
        // the strip of sand beside the board is wide enough for one, or two
        if left > 150.0 {
            let s = (left * 0.24).clamp(34.0, 74.0);
            let low = [left * 0.42, h - s * tall[0] - 58.0, s, 4.0];
            let small = [left * 0.42 + s * 1.62, h - s * 0.30 - 40.0, s * 0.36, 2.0];
            [low, none, if left > 210.0 { small } else { none }]
        } else if below > 90.0 {
            [none, none, [w * 0.06 + 30.0, h - 34.0, 30.0, 2.0]]
        } else {
            [none; 3]
        }
    } else {
        let k = (w / 1200.0).clamp(0.62, 1.15);
        [
            [w - 250.0 * k, h - 74.0 * k, 104.0 * k, 5.0],
            [w - 118.0 * k, h - 158.0 * k, 62.0 * k, 4.0],
            [w - 398.0 * k, h - 40.0 * k, 34.0 * k, 3.0],
        ]
    }
}

/// Before the window is drawn: paint the garden as the page wants it now.
fn paint() {
    if !TIMER.with(|t| t.running()) {
        return;
    }
    let g = crate::ui().global::<Garden>();
    let (w, h) = (g.get_width(), g.get_height());
    if w < 40.0 || h < 40.0 {
        return;
    }
    let scale = ui().window().scale_factor().min((PIXELS_MAX / (w * h)).sqrt());
    let (bw, bh) = (g.get_board_w() / 2.0, g.get_board_h() / 2.0);
    let board = if bw > 1.0 { [g.get_board_x() + bw, g.get_board_y() + bh, bw, bh] } else { [0.0; 4] };
    let made = PAINTER.with(|p| {
        let mut p = p.borrow_mut();
        let p = p.as_mut()?;
        let look = SAND.with(|s| {
            let s = s.borrow();
            let mut rings = [[0.0, 0.0, -1.0, 0.0]; 6];
            for (r, (at, when, strength)) in rings.iter_mut().zip(&s.waves) {
                *r = [at.0, at.1, when.elapsed().as_secs_f32(), *strength];
            }
            Look {
                size: (w, h),
                pixels: ((w * scale).round() as u32, (h * scale).round() as u32),
                scale,
                time: s.time as f32,
                dark: s.dark.max(0.0) as f32,
                board,
                stones: stones(w, h, board, p.tall),
                rings,
            }
        });
        p.paint(look)
    });
    if let Some((tex, size)) = made {
        let img = unsafe { slint::BorrowedOpenGLTextureBuilder::new_gl_2d_rgba_texture(tex, size.into()) }
            .origin(slint::BorrowedOpenGLTextureOrigin::TopLeft)
            .build();
        g.set_picture(img);
    }
}

/// Grey and see-through, or only grey: two channels either way.
unsafe fn picture(gl: &glow::Context, png: &[u8]) -> Result<(glow::Texture, f32), String> {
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
        Ok((t, h as f32 / w as f32))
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
            let program = compile(&gl, include_str!("garden.frag"))?;
            let mut pictures = Vec::with_capacity(4);
            for p in PICTURES {
                pictures.push(picture(&gl, p)?);
            }
            let tall = [pictures[0].1, pictures[1].1, pictures[2].1];
            let pictures = [pictures[0].0, pictures[1].0, pictures[2].0, pictures[3].0];
            let (vao, fbo) = (gl.create_vertex_array()?, gl.create_framebuffer()?);
            Ok(Painter { gl, program, vao, fbo, pictures, tall, tex: None, size: (0, 0), last: None })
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
                for (n, (name, t)) in ["u_stone0", "u_stone1", "u_stone2", "u_leaves"].iter().zip(self.pictures).enumerate() {
                    gl.active_texture(glow::TEXTURE0 + n as u32);
                    gl.bind_sampler(n as u32, None);
                    gl.bind_texture(glow::TEXTURE_2D, Some(t));
                    gl.uniform_1_i32(at(name).as_ref(), n as i32);
                }
                gl.uniform_2_f32(at("u_size").as_ref(), look.size.0, look.size.1);
                for (name, v) in [("u_time", look.time), ("u_dark", look.dark), ("u_scale", look.scale)] {
                    gl.uniform_1_f32(at(name).as_ref(), v);
                }
                gl.uniform_3_f32(at("u_tall").as_ref(), self.tall[0], self.tall[1], self.tall[2]);
                gl.uniform_4_f32_slice(at("u_board").as_ref(), &look.board);
                gl.uniform_4_f32_slice(at("u_stones").as_ref(), look.stones.as_flattened());
                gl.uniform_4_f32_slice(at("u_rings").as_ref(), look.rings.as_flattened());
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
                for n in (0..4).rev() {
                    gl.active_texture(glow::TEXTURE0 + n);
                    gl.bind_texture(glow::TEXTURE_2D, None);
                }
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

/// While the garden is being drawn up: the shader again, from its file.
#[cfg(debug_assertions)]
pub fn redraw() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/src/garden.frag");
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
            Err(e) => eprintln!("garden.frag: {e}"),
        }
    });
    ui().window().request_redraw();
}

impl Drop for Painter {
    fn drop(&mut self) {
        let gl = &self.gl;
        unsafe {
            for t in self.pictures.into_iter().chain(self.tex.take()) {
                gl.delete_texture(t);
            }
            gl.delete_framebuffer(self.fbo);
            gl.delete_vertex_array(self.vao);
            gl.delete_program(self.program);
        }
    }
}
