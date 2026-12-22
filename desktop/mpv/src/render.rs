//! Drawing mpv's picture inside the window. The window renders with OpenGL;
//! mpv draws each new frame into a texture of ours, at the size the picture is
//! shown, just before the window paints, and the interface shows that texture
//! as an ordinary image.

use super::{Mpv, sys};
use glow::HasContext;
use std::ffi::{CStr, c_void};
use std::os::raw::c_char;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

pub struct GlRender {
    gl: glow::Context,
    api: &'static sys::Api,
    ctx: *mut sys::mpv_render_context,
    fbo: Option<glow::Framebuffer>,
    tex: Option<glow::Texture>,
    size: (u32, u32),
    /// A small copy of the frame, for the light around the picture.
    small: Option<(glow::Framebuffer, glow::Texture)>,
    sample: Option<Vec<u8>>,
}

/// Asks the interface thread for a repaint. Set before the first `GlRender`.
pub static REDRAW: OnceLock<fn()> = OnceLock::new();

/// A frame is waiting; the interface thread asks for a repaint once.
pub static FRAME_WAITING: AtomicBool = AtomicBool::new(false);

/// The interface wants a small copy of the next frame drawn.
pub static SAMPLE_WANTED: AtomicBool = AtomicBool::new(false);

/// The small copy's size: SAMPLE_W×SAMPLE_H, RGBA, rows top down.
pub const SAMPLE_W: u32 = 128;
pub const SAMPLE_H: u32 = 72;

type ProcLoader<'a> = &'a dyn Fn(&CStr) -> *const c_void;

unsafe extern "C" fn get_proc(ctx: *mut c_void, name: *const c_char) -> *mut c_void {
    unsafe {
        let loader = &*(ctx as *const ProcLoader);
        loader(CStr::from_ptr(name)) as *mut c_void
    }
}

unsafe extern "C" fn on_update(_: *mut c_void) {
    // from mpv's thread: ask for one repaint, however many frames pile up
    if !FRAME_WAITING.swap(true, Ordering::AcqRel) {
        if let Some(ask) = REDRAW.get() {
            ask();
        }
    }
}

impl GlRender {
    /// Made while the window sets up OpenGL; `loader` only lives that long, and
    /// mpv looks every function up now.
    pub fn new(mpv: &Mpv, loader: ProcLoader) -> Result<GlRender, String> {
        let gl = unsafe { glow::Context::from_loader_function_cstr(|s| loader(s)) };
        let mut init = sys::mpv_opengl_init_params {
            get_proc_address: Some(get_proc),
            get_proc_address_ctx: &loader as *const ProcLoader as *mut c_void,
        };
        let api_type = c"opengl";
        let mut params = [
            sys::mpv_render_param { type_: sys::RENDER_API_TYPE, data: api_type.as_ptr() as *mut c_void },
            sys::mpv_render_param {
                type_: sys::RENDER_OPENGL_INIT_PARAMS,
                data: &mut init as *mut _ as *mut c_void,
            },
            sys::mpv_render_param { type_: sys::RENDER_INVALID, data: std::ptr::null_mut() },
        ];
        let mut ctx: *mut sys::mpv_render_context = std::ptr::null_mut();
        let api = mpv.api;
        let r = unsafe { (api.mpv_render_context_create)(&mut ctx, mpv.h, params.as_mut_ptr()) };
        if r < 0 || ctx.is_null() {
            let e = unsafe { CStr::from_ptr((api.mpv_error_string)(r)).to_string_lossy().into_owned() };
            return Err(format!("mpv couldn't draw in this window ({e})"));
        }
        unsafe { (api.mpv_render_context_set_update_callback)(ctx, Some(on_update), std::ptr::null_mut()) };
        Ok(GlRender { gl, api, ctx, fbo: None, tex: None, size: (0, 0), small: None, sample: None })
    }

    fn resize(&mut self, w: u32, h: u32) -> Option<std::num::NonZeroU32> {
        let gl = &self.gl;
        unsafe {
            if let Some(t) = self.tex.take() {
                gl.delete_texture(t);
            }
            if let Some(f) = self.fbo.take() {
                gl.delete_framebuffer(f);
            }
            let prev_fbo = gl.get_parameter_i32(glow::FRAMEBUFFER_BINDING);
            let prev_tex = gl.get_parameter_i32(glow::TEXTURE_BINDING_2D);
            let tex = gl.create_texture().ok()?;
            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                w as i32,
                h as i32,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(None),
            );
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
            let fbo = gl.create_framebuffer().ok()?;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(tex), 0);
            gl.clear_color(0.0, 0.0, 0.0, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
            gl.bind_framebuffer(glow::FRAMEBUFFER, std::num::NonZeroU32::new(prev_fbo as u32).map(glow::NativeFramebuffer));
            gl.bind_texture(glow::TEXTURE_2D, std::num::NonZeroU32::new(prev_tex as u32).map(glow::NativeTexture));
            self.tex = Some(tex);
            self.fbo = Some(fbo);
            self.size = (w, h);
            Some(tex.0)
        }
    }

    /// Before the window paints: draw mpv's newest frame at `w`×`h` pixels.
    /// Returns the texture when it's new (made, or made at a new size).
    pub fn draw(&mut self, w: u32, h: u32) -> Option<(std::num::NonZeroU32, (u32, u32))> {
        FRAME_WAITING.store(false, Ordering::Release);
        let (w, h) = (w.clamp(16, 4096), h.clamp(16, 4096));
        let mut fresh = None;
        if self.size != (w, h) || self.fbo.is_none() {
            fresh = self.resize(w, h).map(|t| (t, (w, h)));
        }
        let flags = unsafe { (self.api.mpv_render_context_update)(self.ctx) };
        let frame = flags & sys::RENDER_UPDATE_FRAME != 0;
        if !(frame || fresh.is_some()) {
            return fresh;
        }
        let Some(fbo) = self.fbo else { return fresh };
        let gl = &self.gl;
        unsafe {
            // The window's renderer leaves its own state behind (a scissor box, the
            // stencil test, a bound pixel buffer…); mpv expects a clean context, and
            // with them its hardware-decoded frames came out partly drawn. Clear them
            // for mpv, then put back what the window's renderer relies on.
            let prev_fbo = gl.get_parameter_i32(glow::FRAMEBUFFER_BINDING);
            let mut vp = [0i32; 4];
            gl.get_parameter_i32_slice(glow::VIEWPORT, &mut vp);
            let scissor = gl.is_enabled(glow::SCISSOR_TEST);
            let blend = gl.is_enabled(glow::BLEND);
            let stencil = gl.is_enabled(glow::STENCIL_TEST);
            let depth = gl.is_enabled(glow::DEPTH_TEST);
            let cull = gl.is_enabled(glow::CULL_FACE);
            gl.disable(glow::SCISSOR_TEST);
            gl.disable(glow::STENCIL_TEST);
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::CULL_FACE);
            gl.disable(glow::BLEND);
            gl.color_mask(true, true, true, true);
            gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, None);
            gl.bind_buffer(glow::PIXEL_PACK_BUFFER, None);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
            gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, 0);
            gl.pixel_store_i32(glow::PACK_ALIGNMENT, 4);
            gl.use_program(None);
            gl.bind_vertex_array(None);
            gl.active_texture(glow::TEXTURE0);
            let mut target = sys::mpv_opengl_fbo { fbo: fbo.0.get() as i32, w: w as i32, h: h as i32, internal_format: 0 };
            let mut flip: i32 = 0;
            let mut params = [
                sys::mpv_render_param {
                    type_: sys::RENDER_OPENGL_FBO,
                    data: &mut target as *mut _ as *mut c_void,
                },
                sys::mpv_render_param { type_: sys::RENDER_FLIP_Y, data: &mut flip as *mut _ as *mut c_void },
                sys::mpv_render_param { type_: sys::RENDER_INVALID, data: std::ptr::null_mut() },
            ];
            (self.api.mpv_render_context_render)(self.ctx, params.as_mut_ptr());
            if frame && SAMPLE_WANTED.swap(false, Ordering::AcqRel) {
                if self.small.is_none() {
                    self.small = make_small(gl);
                }
                if let Some((small, _)) = self.small {
                    self.sample = read_small(gl, fbo, small, w, h);
                }
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, std::num::NonZeroU32::new(prev_fbo as u32).map(glow::NativeFramebuffer));
            gl.viewport(vp[0], vp[1], vp[2], vp[3]);
            for (cap, on) in [
                (glow::SCISSOR_TEST, scissor),
                (glow::BLEND, blend),
                (glow::STENCIL_TEST, stencil),
                (glow::DEPTH_TEST, depth),
                (glow::CULL_FACE, cull),
            ] {
                if on { gl.enable(cap) } else { gl.disable(cap) }
            }
            gl.use_program(None);
            gl.bind_vertex_array(None);
            gl.bind_buffer(glow::ARRAY_BUFFER, None);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
            gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, 0);
        }
        fresh
    }

    /// The small copy of a frame, once, when one was asked for and drawn.
    pub fn take_sample(&mut self) -> Option<Vec<u8>> {
        self.sample.take()
    }

    pub fn swapped(&self) {
        unsafe { (self.api.mpv_render_context_report_swap)(self.ctx) };
    }
}

impl Drop for GlRender {
    fn drop(&mut self) {
        unsafe {
            (self.api.mpv_render_context_free)(self.ctx);
            if let Some(t) = self.tex.take() {
                self.gl.delete_texture(t);
            }
            if let Some(f) = self.fbo.take() {
                self.gl.delete_framebuffer(f);
            }
            if let Some((f, t)) = self.small.take() {
                self.gl.delete_framebuffer(f);
                self.gl.delete_texture(t);
            }
        }
    }
}

/// The framebuffer the small copy is drawn into.
unsafe fn make_small(gl: &glow::Context) -> Option<(glow::Framebuffer, glow::Texture)> {
    unsafe {
        let prev_tex = gl.get_parameter_i32(glow::TEXTURE_BINDING_2D);
        let tex = gl.create_texture().ok()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA8 as i32,
            SAMPLE_W as i32,
            SAMPLE_H as i32,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(None),
        );
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
        let fbo = gl.create_framebuffer().ok()?;
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
        gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(tex), 0);
        gl.bind_texture(glow::TEXTURE_2D, std::num::NonZeroU32::new(prev_tex as u32).map(glow::NativeTexture));
        Some((fbo, tex))
    }
}

/// Shrink the frame in `from` (w×h) into the small framebuffer and read it
/// back: 37 KB, a few times a minute. The caller puts the bindings back.
unsafe fn read_small(gl: &glow::Context, from: glow::Framebuffer, small: glow::Framebuffer, w: u32, h: u32) -> Option<Vec<u8>> {
    unsafe {
        gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(from));
        gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(small));
        gl.blit_framebuffer(
            0,
            0,
            w as i32,
            h as i32,
            0,
            0,
            SAMPLE_W as i32,
            SAMPLE_H as i32,
            glow::COLOR_BUFFER_BIT,
            glow::LINEAR,
        );
        gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(small));
        let mut px = vec![0u8; (SAMPLE_W * SAMPLE_H * 4) as usize];
        gl.read_pixels(
            0,
            0,
            SAMPLE_W as i32,
            SAMPLE_H as i32,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelPackData::Slice(Some(&mut px)),
        );
        (gl.get_error() == glow::NO_ERROR).then_some(px)
    }
}
