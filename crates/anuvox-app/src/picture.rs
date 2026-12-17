//! mpv's picture inside the window. mpv draws into a texture, Slint shows the texture.
//!
//! Everything here runs on the window's thread with its OpenGL context current. mpv forbids
//! this thread to call anything of mpv except the render functions, or to wait for a thread
//! that does (see "Threading" in mpv's render.h), so there is no other mpv call in this crate.

use anyhow::{Result, anyhow, bail};
use glow::HasContext;
use libmpv2_sys as sys;
use std::ffi::{CStr, c_char, c_int, c_void};
use std::num::NonZeroU32;

/// mpv's handle on its way to the window's thread.
#[derive(Clone, Copy)]
pub struct Handle(pub *mut sys::mpv_handle);
// SAFETY: libmpv allows its handle to be used from any thread.
unsafe impl Send for Handle {}

pub type GetProc<'a> = &'a dyn Fn(&CStr) -> *const c_void;

unsafe extern "C" fn get_proc(ctx: *mut c_void, name: *const c_char) -> *mut c_void {
    // SAFETY: `ctx` is the `GetProc` given to mpv below, alive while mpv asks.
    unsafe { (*(ctx as *const GetProc<'_>))(CStr::from_ptr(name)).cast_mut() }
}

/// mpv calls this on a thread of its own whenever a new picture is ready.
unsafe extern "C" fn on_update(ctx: *mut c_void) {
    // SAFETY: `ctx` is the leaked function given to mpv below.
    unsafe { (*(ctx as *const Box<dyn Fn() + Send + Sync>))() }
}

/// Copies of the picture, each smaller and softer. The last two lie behind the glass, in turn:
/// Slint draws rounded areas once and keeps them until something about them changes, and new
/// content of the same texture is no change to it. The glass would show the past.
const SIZES: [i32; 6] = [1, 4, 8, 16, 8, 8];
const GLASS: usize = SIZES.len() - 2;

struct Target {
    fbo: glow::Framebuffer,
    tex: glow::Texture,
    width: i32,
    height: i32,
}

pub struct Picture {
    gl: glow::Context,
    mpv: *mut sys::mpv_render_context,
    targets: Vec<Target>,
    /// Replaced when the size changed. Slint may still show them for one more frame.
    old: Vec<Target>,
    blurred: bool,
    /// Which of the two lies behind the glass.
    turn: usize,
}

/// What the window has to do after [`Picture::draw`].
#[derive(Default)]
pub struct Drawn {
    /// New textures to show.
    pub picture: Option<slint::Image>,
    pub glass: Option<slint::Image>,
    pub new_picture: bool,
}

impl Picture {
    /// `wayland` is the display connection; with it mpv shows decoded pictures without copying.
    pub fn new(handle: Handle, get: GetProc<'_>, wayland: Option<*mut c_void>, ready: Box<dyn Fn() + Send + Sync>) -> Result<Picture> {
        // SAFETY: `get` belongs to the current OpenGL context.
        let gl = unsafe { glow::Context::from_loader_function_cstr(get) };
        // SAFETY: plain queries.
        let about = unsafe { [glow::VENDOR, glow::RENDERER, glow::VERSION].map(|k| gl.get_parameter_string(k)) }.join(", ");
        tracing::debug!("drawing with {about}");
        let mut init = sys::mpv_opengl_init_params { get_proc_address: Some(get_proc), get_proc_address_ctx: (&raw const get).cast_mut().cast() };
        let mut params = vec![
            sys::mpv_render_param { type_: sys::mpv_render_param_type_MPV_RENDER_PARAM_API_TYPE, data: c"opengl".as_ptr().cast_mut().cast() },
            sys::mpv_render_param { type_: sys::mpv_render_param_type_MPV_RENDER_PARAM_OPENGL_INIT_PARAMS, data: (&raw mut init).cast() },
        ];
        if let Some(display) = wayland {
            params.push(sys::mpv_render_param { type_: sys::mpv_render_param_type_MPV_RENDER_PARAM_WL_DISPLAY, data: display });
        }
        params.push(sys::mpv_render_param { type_: 0, data: std::ptr::null_mut() });
        let mut mpv = std::ptr::null_mut();
        // SAFETY: the list ends with zero and everything in it outlives the call.
        let code = unsafe { sys::mpv_render_context_create(&mut mpv, handle.0, params.as_mut_ptr()) };
        if code < 0 {
            bail!("mpv cannot draw with this graphics driver ({about}), error {code}");
        }
        // Leaked on purpose: mpv may call it until the very end of the program.
        let ready = Box::into_raw(Box::new(ready));
        // SAFETY: `mpv` was just created, `ready` lives forever.
        unsafe { sys::mpv_render_context_set_update_callback(mpv, Some(on_update), ready.cast()) };
        Ok(Picture { gl, mpv, targets: vec![], old: vec![], blurred: false, turn: 0 })
    }

    /// Draws the newest picture at this size, if anything about it is new.
    pub fn draw(&mut self, width: u32, height: u32, glass: bool) -> Result<Drawn> {
        let old = std::mem::take(&mut self.old);
        self.free(old);
        // SAFETY: the context is valid until `drop`.
        let flags = unsafe { sys::mpv_render_context_update(self.mpv) };
        let new_picture = flags & u64::from(sys::mpv_render_update_flag_MPV_RENDER_UPDATE_FRAME) != 0;
        let (w, h) = (width.max(16) as i32, height.max(16) as i32);
        let mut drawn = Drawn { new_picture, ..Default::default() };
        if self.targets.first().is_none_or(|t| (t.width, t.height) != (w, h)) {
            let made = SIZES.iter().map(|d| self.target(w / d, h / d)).collect::<Result<Vec<_>>>()?;
            self.old = std::mem::replace(&mut self.targets, made);
            (drawn.picture, drawn.glass) = (Some(self.targets[0].image()), Some(self.targets[GLASS + self.turn].image()));
        }
        if new_picture || drawn.picture.is_some() {
            let mut fbo = sys::mpv_opengl_fbo { fbo: self.targets[0].fbo.0.get() as c_int, w, h, internal_format: 0 };
            let (mut flip, mut wait): (c_int, c_int) = (0, 0);
            let mut params = [
                sys::mpv_render_param { type_: sys::mpv_render_param_type_MPV_RENDER_PARAM_OPENGL_FBO, data: (&raw mut fbo).cast() },
                sys::mpv_render_param { type_: sys::mpv_render_param_type_MPV_RENDER_PARAM_FLIP_Y, data: (&raw mut flip).cast() },
                // Otherwise the whole window waits for the film and runs at its 24 pictures per second.
                sys::mpv_render_param { type_: sys::mpv_render_param_type_MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME, data: (&raw mut wait).cast() },
                sys::mpv_render_param { type_: 0, data: std::ptr::null_mut() },
            ];
            // SAFETY: as above; the framebuffer belongs to the current context.
            unsafe { sys::mpv_render_context_render(self.mpv, params.as_mut_ptr()) };
            self.blurred = false;
        }
        if glass && !self.blurred {
            self.turn = 1 - self.turn;
            let soft = GLASS + self.turn;
            self.targets[..GLASS].windows(2).for_each(|t| self.copy(&t[0], &t[1]));
            self.copy(&self.targets[GLASS - 1], &self.targets[soft]);
            drawn.glass = Some(self.targets[soft].image());
            self.blurred = true;
        }
        // SAFETY: gives Slint back the window as its target.
        unsafe { self.gl.bind_framebuffer(glow::FRAMEBUFFER, None) };
        Ok(drawn)
    }

    /// Tells mpv that the window's frame is on the screen, for its timing.
    pub fn shown(&self) {
        // SAFETY: the context is valid until `drop`.
        unsafe { sys::mpv_render_context_report_swap(self.mpv) };
    }

    fn target(&self, width: i32, height: i32) -> Result<Target> {
        let gl = &self.gl;
        // SAFETY: creates and fills new objects in the current context.
        unsafe {
            let tex = gl.create_texture().map_err(|e| anyhow!(e))?;
            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
            gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, width, height, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
            for (key, value) in [
                (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, key, value as i32);
            }
            gl.bind_texture(glow::TEXTURE_2D, None);
            let fbo = gl.create_framebuffer().map_err(|e| anyhow!(e))?;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(tex), 0);
            let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
            gl.clear_color(0.0, 0.0, 0.0, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            if status != glow::FRAMEBUFFER_COMPLETE {
                bail!("the graphics driver refuses a picture of {width}x{height} ({status:#x})");
            }
            Ok(Target { fbo, tex, width, height })
        }
    }

    fn copy(&self, from: &Target, to: &Target) {
        // SAFETY: both belong to the current context.
        unsafe {
            self.gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(from.fbo));
            self.gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(to.fbo));
            self.gl.blit_framebuffer(0, 0, from.width, from.height, 0, 0, to.width, to.height, glow::COLOR_BUFFER_BIT, glow::LINEAR);
        }
    }

    fn free(&self, targets: Vec<Target>) {
        for t in targets {
            // SAFETY: nothing uses them any more.
            unsafe {
                self.gl.delete_framebuffer(t.fbo);
                self.gl.delete_texture(t.tex);
            }
        }
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        // SAFETY: the last use; the window drops this while its context is still current.
        unsafe { sys::mpv_render_context_free(self.mpv) };
        for targets in [std::mem::take(&mut self.targets), std::mem::take(&mut self.old)] {
            self.free(targets);
        }
    }
}

impl Target {
    fn image(&self) -> slint::Image {
        let id = NonZeroU32::new(self.tex.0.get()).expect("textures are never 0");
        // SAFETY: the texture lives until one frame after it was replaced, see `old`.
        unsafe { slint::BorrowedOpenGLTextureBuilder::new_gl_2d_rgba_texture(id, [self.width as u32, self.height as u32].into()) }.build()
    }
}
