//! mpv's picture inside a Slint window, with glass, Bengali and Hindi over it.
use anyhow::{Context, Result, anyhow, bail};
use glow::HasContext;
use libmpv2::Mpv;
use libmpv2_sys as sys;
use raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
use serde_json::{Value, json};
use slint::{ComponentHandle, GraphicsAPI, RenderingState};
use std::cell::{Cell, RefCell};
use std::ffi::{CStr, c_char, c_int, c_void};
use std::num::NonZeroU32;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

slint::slint! {
    #[edition = "1.19"]
    import "/usr/share/fonts/truetype/noto/NotoSansBengali-Regular.ttf";
    import "/usr/share/fonts/truetype/noto/NotoSansDevanagari-Regular.ttf";
    export component W inherits Window {
        title: "Anuvox test";
        preferred-width: 1280px;
        preferred-height: 720px;
        background: black;
        in property <image> video;
        in property <image> blurred;
        in property <string> told;
        in property <string> time;
        callback fullscreen();
        forward-focus: keys;
        keys := FocusScope {
            key-pressed(e) => { if (e.text == "f" || e.text == "F") { root.fullscreen(); return accept; } return reject; }
        }
        Image { width: 100%; height: 100%; source: video; image-fit: fill; }
        island := Rectangle {
            width: min(720px, root.width - 40px);
            height: 190px;
            x: (root.width - self.width) / 2 * (1 + 0.9 * sin(animation-tick() / 4833ms * 360deg));
            y: root.height - 40px - self.height;
            border-radius: 26px;
            clip: true;
            Image { x: -island.x; y: -island.y; width: root.width; height: root.height; source: blurred; image-fit: fill; }
            Rectangle { background: rgba(0, 0, 0, 0.6); border-radius: 26px; border-width: 1px; border-color: rgba(255, 255, 255, 0.16); }
            Text { x: 26px; y: 18px; text: "জানো, ইদানীং তোমাকে প্রায়ই স্বপ্নে দেখি। স্ত্রী কৌতূহলে"; color: white; font-size: 24px; font-family: "Noto Sans Bengali"; }
            Text { x: 26px; y: 64px; text: "राष्ट्रीय दृष्टि, शुद्ध श्रृंगार, धर्म"; color: white; font-size: 24px; font-family: "Noto Sans Devanagari"; }
            Text { x: 26px; y: 110px; width: parent.width - 52px; text: told; color: #ffb000; font-size: 16px; wrap: word-wrap; }
            Text { x: 26px; y: 158px; text: time; color: #d0d0d0; font-size: 14px; }
        }
    }
}

thread_local! {
    static WIN: RefCell<Option<slint::Weak<W>>> = const { RefCell::new(None) };
}

/// mpv calls this on its own thread when a new picture is ready.
unsafe extern "C" fn on_update(_: *mut c_void) {
    slint::invoke_from_event_loop(|| WIN.with(|w| { if let Some(w) = w.borrow().as_ref().and_then(|w| w.upgrade()) { w.window().request_redraw() } })).ok();
}

unsafe extern "C" fn get_proc(ctx: *mut c_void, name: *const c_char) -> *mut c_void {
    unsafe { (*(ctx as *const &dyn Fn(&CStr) -> *const c_void))(CStr::from_ptr(name)) as *mut c_void }
}

struct Target {
    fbo: glow::Framebuffer,
    tex: glow::Texture,
    w: i32,
    h: i32,
}

impl Target {
    fn new(gl: &glow::Context, w: i32, h: i32) -> Result<Self> {
        unsafe {
            let tex = gl.create_texture().map_err(|e| anyhow!(e))?;
            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
            gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, w, h, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
            for (k, v) in [(glow::TEXTURE_MIN_FILTER, glow::LINEAR), (glow::TEXTURE_MAG_FILTER, glow::LINEAR), (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE), (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE)] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, k, v as i32);
            }
            gl.bind_texture(glow::TEXTURE_2D, None);
            let fbo = gl.create_framebuffer().map_err(|e| anyhow!(e))?;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(tex), 0);
            let state = gl.check_framebuffer_status(glow::FRAMEBUFFER);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            if state != glow::FRAMEBUFFER_COMPLETE {
                bail!("cannot draw into a {w}x{h} texture: {state:#x}");
            }
            Ok(Self { fbo, tex, w, h })
        }
    }

    fn image(&self) -> slint::Image {
        let id = NonZeroU32::new(self.tex.0.get()).expect("a texture is never 0");
        unsafe { slint::BorrowedOpenGLTextureBuilder::new_gl_2d_rgba_texture(id, [self.w as u32, self.h as u32].into()) }.build()
    }

    fn copy_to(&self, gl: &glow::Context, b: &Self) {
        unsafe {
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(self.fbo));
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(b.fbo));
            gl.blit_framebuffer(0, 0, self.w, self.h, 0, 0, b.w, b.h, glow::COLOR_BUFFER_BIT, glow::LINEAR);
        }
    }
}

struct Picture {
    gl: glow::Context,
    mpv: *mut sys::mpv_render_context,
    /// The picture, then its smaller and smaller copies. The last one is the glass.
    targets: Vec<Target>,
    /// Replaced by a resize, but Slint may still hold them for one more frame.
    old: Vec<Target>,
}

impl Picture {
    fn new(m: &Mpv, w: &W, get: &dyn Fn(&CStr) -> *const c_void) -> Result<(Self, String)> {
        let gl = unsafe { glow::Context::from_loader_function_cstr(|s| get(s)) };
        let about = unsafe { [glow::VENDOR, glow::RENDERER, glow::VERSION].map(|k| gl.get_parameter_string(k)) }.join(" | ");
        let mut init = sys::mpv_opengl_init_params { get_proc_address: Some(get_proc), get_proc_address_ctx: &get as *const _ as *mut c_void };
        let mut params = vec![
            sys::mpv_render_param { type_: sys::mpv_render_param_type_MPV_RENDER_PARAM_API_TYPE, data: c"opengl".as_ptr() as *mut c_void },
            sys::mpv_render_param { type_: sys::mpv_render_param_type_MPV_RENDER_PARAM_OPENGL_INIT_PARAMS, data: &mut init as *mut _ as *mut c_void },
        ];
        if let Ok(RawDisplayHandle::Wayland(h)) = w.window().window_handle().display_handle().map(|h| h.as_raw()) {
            params.push(sys::mpv_render_param { type_: sys::mpv_render_param_type_MPV_RENDER_PARAM_WL_DISPLAY, data: h.display.as_ptr() });
        }
        params.push(sys::mpv_render_param { type_: 0, data: std::ptr::null_mut() });
        let mut mpv = std::ptr::null_mut();
        let err = unsafe { sys::mpv_render_context_create(&mut mpv, m.ctx.as_ptr(), params.as_mut_ptr()) };
        if err < 0 {
            bail!("mpv cannot draw with this OpenGL ({about}): error {err}");
        }
        unsafe { sys::mpv_render_context_set_update_callback(mpv, Some(on_update), std::ptr::null_mut()) };
        Ok((Self { gl, mpv, targets: Vec::new(), old: Vec::new() }, about))
    }

    /// Draws the newest picture if there is one, or if the window changed its size.
    fn draw(&mut self, w: &W) -> Result<bool> {
        for t in self.old.drain(..) {
            unsafe {
                self.gl.delete_framebuffer(t.fbo);
                self.gl.delete_texture(t.tex);
            }
        }
        let new = unsafe { sys::mpv_render_context_update(self.mpv) } & u64::from(sys::mpv_render_update_flag_MPV_RENDER_UPDATE_FRAME) != 0;
        let size = w.window().size();
        let (pw, ph) = (size.width.max(16) as i32, size.height.max(16) as i32);
        let resized = self.targets.first().is_none_or(|t| (t.w, t.h) != (pw, ph));
        if resized {
            let made: Result<Vec<_>> = [1, 4, 8, 16, 8].iter().map(|d| Target::new(&self.gl, pw / d, ph / d)).collect();
            self.old = std::mem::replace(&mut self.targets, made?);
            w.set_video(self.targets[0].image());
            w.set_blurred(self.targets[4].image());
        }
        if !new && !resized {
            return Ok(false);
        }
        let mut fbo = sys::mpv_opengl_fbo { fbo: self.targets[0].fbo.0.get() as c_int, w: pw, h: ph, internal_format: 0 };
        let (mut flip, mut wait): (c_int, c_int) = (0, 0);
        let mut params = [
            sys::mpv_render_param { type_: sys::mpv_render_param_type_MPV_RENDER_PARAM_OPENGL_FBO, data: &mut fbo as *mut _ as *mut c_void },
            sys::mpv_render_param { type_: sys::mpv_render_param_type_MPV_RENDER_PARAM_FLIP_Y, data: &mut flip as *mut _ as *mut c_void },
            sys::mpv_render_param { type_: sys::mpv_render_param_type_MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME, data: &mut wait as *mut _ as *mut c_void },
            sys::mpv_render_param { type_: 0, data: std::ptr::null_mut() },
        ];
        unsafe { sys::mpv_render_context_render(self.mpv, params.as_mut_ptr()) };
        self.targets.windows(2).for_each(|t| t[0].copy_to(&self.gl, &t[1]));
        unsafe { self.gl.bind_framebuffer(glow::FRAMEBUFFER, None) };
        Ok(new)
    }
}

/// With `shot` the measured test, without it a window to play with.
pub fn run(clip: &Path, log: &Path, told: &str, shot: Option<&Path>) -> Result<()> {
    slint::BackendSelector::new().backend_name("winit".into()).renderer_name("femtovg".into()).require_opengl().select().context("no OpenGL window")?;
    let m: &'static Mpv = Box::leak(Box::new(crate::mpv(log, &[("vo", "libmpv")])?));
    let w = W::new().context("no window")?;
    w.set_told(told.into());
    WIN.with(|x| *x.borrow_mut() = Some(w.as_weak()));
    let weak = w.as_weak();
    w.on_fullscreen(move || { if let Some(w) = weak.upgrade() { w.window().set_fullscreen(!w.window().is_fullscreen()) } });

    let opened = Instant::now();
    let about = Rc::new(RefCell::new(String::new()));
    let first: Rc<Cell<Option<Instant>>> = Rc::default();
    let playing: Rc<Cell<Option<Instant>>> = Rc::default();
    let frames: Rc<RefCell<Vec<f64>>> = Rc::default();
    let picture: RefCell<Option<Picture>> = RefCell::new(None);
    let (weak, clip, last) = (w.as_weak(), clip.to_string_lossy().into_owned(), Cell::new(Instant::now()));
    let (about2, first2, playing2, frames2) = (about.clone(), first.clone(), playing.clone(), frames.clone());
    w.window().set_rendering_notifier(move |state, api| {
        let Some(w) = weak.upgrade() else { return };
        let mut p = picture.borrow_mut();
        match state {
            RenderingState::RenderingSetup => {
                let GraphicsAPI::NativeOpenGL { get_proc_address } = api else { fail("Slint does not draw with OpenGL here") };
                let (new, gpu) = Picture::new(m, &w, get_proc_address).unwrap_or_else(|e| fail(&format!("{e:#}")));
                *about2.borrow_mut() = gpu;
                *p = Some(new);
                m.command("loadfile", &[&clip]).unwrap_or_else(|e| fail(&format!("cannot open the clip: {e}")));
            }
            RenderingState::BeforeRendering => {
                let drawn = p.as_mut().is_some_and(|p| p.draw(&w).unwrap_or_else(|e| fail(&format!("{e:#}"))));
                if drawn && first2.get().is_none() && m.get_property::<f64>("time-pos").is_ok() {
                    first2.set(Some(Instant::now()));
                }
            }
            RenderingState::AfterRendering => {
                if let Some(p) = p.as_ref() {
                    unsafe { sys::mpv_render_context_report_swap(p.mpv) };
                }
                let now = Instant::now();
                if playing2.get().is_some() {
                    frames2.borrow_mut().push((now - last.get()).as_secs_f64() * 1000.0);
                }
                last.set(now);
            }
            _ => {}
        }
    }).map_err(|e| anyhow!("{e}"))?;

    let timer = slint::Timer::default();
    let (weak, shot) = (w.as_weak(), shot.map(Path::to_path_buf));
    let (mut drops, mut sampled, mut seeked) = (crate::Drops::default(), 0.0, false);
    let mut step = 0;
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(50), move || {
        let Some(w) = weak.upgrade() else { return };
        let Some(first) = first.get() else {
            if opened.elapsed().as_secs() > 20 {
                fail(&format!("no picture after 20 s ({})", about.borrow()));
            }
            return;
        };
        // The window draws for a second before playback starts: its first frames are slow.
        let Some(start) = playing.get() else {
            if first.elapsed().as_secs() >= 1 {
                m.set_property("pause", false).ok();
                playing.set(Some(Instant::now()));
            }
            return;
        };
        let t = start.elapsed().as_secs_f64();
        if t >= sampled + 1.0 {
            sampled += 1.0;
            let count = m.get_property("frame-drop-count").unwrap_or(0);
            drops.sample(t, count);
            w.set_time(format!("{t:.0} s, {count} pictures lost, {}", m.get_property::<String>("hwdec-current").unwrap_or_default()).into());
        }
        let Some(shot) = &shot else {
            if crate::alone() {
                by_itself(&w, t, &mut step, m);
            }
            return;
        };
        if t >= crate::SEEK_AT && !seeked {
            seeked = true;
            m.command("seek", &[&crate::SEEK_TO.to_string(), "absolute"]).ok();
        }
        if t >= crate::END_AT {
            let mut v = crate::facts(m);
            drops.write(&mut v);
            v["first_picture_ms"] = json!((first - opened).as_millis());
            (v["gpu"], v["window"]) = (json!(*about.borrow()), json!(format!("{}x{}, scale {}", w.window().size().width, w.window().size().height, w.window().scale_factor())));
            frame_times(&mut v, &mut frames.borrow_mut());
            v["picture"] = json!(look(&w, shot).unwrap_or_else(|e| fail(&format!("no screenshot: {e:#}"))));
            println!("{v}");
            std::process::exit(0);
        }
    });
    w.run().context("the window failed")?;
    println!("{}", json!({ "closed": true, "seconds": opened.elapsed().as_secs(), "lost": m.get_property::<i64>("frame-drop-count").unwrap_or(-1) }));
    std::process::exit(0)
}

/// Does what the owner is asked to do by hand, and leaves a picture of every step.
fn by_itself(w: &W, t: f64, step: &mut usize, m: &Mpv) {
    if t < 1.5 * (*step + 1) as f64 {
        return;
    }
    *step += 1;
    let n = *step;
    let size = w.window().size();
    let shown = std::env::current_exe().ok().and_then(|e| Some(look(w, &e.parent()?.join(format!("results/free-{n}.png"))))).map_or_else(|| "?".into(), |r| format!("{r:?}"));
    println!("{n}: {}x{} full screen {} picture {shown} at {:.1}", size.width, size.height, w.window().is_fullscreen(), m.get_property::<f64>("time-pos").unwrap_or(-1.0));
    match n {
        1 => w.window().set_size(slint::LogicalSize::new(700.0, 620.0)),
        2 | 3 => w.invoke_fullscreen(),
        4 => m.set_property("pause", true).unwrap_or_default(),
        5 => w.window().set_size(slint::LogicalSize::new(1000.0, 500.0)),
        _ => w.hide().unwrap_or_default(),
    }
}

/// A panic cannot leave Slint's drawing callback, so the reason is printed and the test ends.
fn fail(why: &str) -> ! {
    println!("{}", json!({ "failed": why }));
    std::process::exit(1)
}

fn frame_times(v: &mut Value, ms: &mut [f64]) {
    ms.sort_by(f64::total_cmp);
    let at = |p: f64| ms.get(((ms.len().max(1) - 1) as f64 * p) as usize).map_or(0.0, |x| (x * 10.0).round() / 10.0);
    v["window_frame_ms"] = json!({ "median": at(0.5), "p95": at(0.95), "max": at(1.0), "count": ms.len() });
}

/// Saves the window, and tells whether its upper half shows more than one flat color.
fn look(w: &W, file: &Path) -> Result<bool> {
    let s = w.window().take_snapshot()?;
    image::save_buffer(file, s.as_bytes(), s.width(), s.height(), image::ColorType::Rgba8)?;
    let light: Vec<f64> = s.as_slice()[..(s.width() * s.height() / 2) as usize].iter().step_by(97).map(|p| f64::from(p.r) + f64::from(p.g) + f64::from(p.b)).collect();
    let mean = light.iter().sum::<f64>() / light.len().max(1) as f64;
    Ok((light.iter().map(|l| (l - mean).powi(2)).sum::<f64>() / light.len().max(1) as f64).sqrt() > 6.0)
}
