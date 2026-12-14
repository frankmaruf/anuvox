//! S-1 embedding spike: Slint (femtovg OpenGL) + libmpv render API (throwaway).
//! usage: embed-slint <media> <run-seconds> <shot.png> <label>
use glow::HasContext;
use libmpv2::Mpv;
use libmpv2_sys as sys;
use raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
use slint::{GraphicsAPI, RenderingState};
use std::cell::RefCell;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::num::NonZeroU32;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

slint::slint! {
    export component W inherits Window {
        title: "anuvox-s1-embed-slint";
        preferred-width: 1280px;
        preferred-height: 720px;
        background: black;
        in property <image> video;
        in property <image> blurred;
        in property <string> timecode;
        in property <bool> show-island: true;
        Image { x: 0; y: 0; width: root.width; height: root.height; source: video; image-fit: fill; }
        island := Rectangle {
            visible: root.show-island;
            width: 620px;
            height: 132px;
            x: (root.width - self.width) / 2 + sin(animation-tick() / 4833ms * 360deg) * (root.width - self.width) * 0.45;
            y: root.height - 110px - self.height / 2;
            border-radius: 26px;
            clip: true;
            Image { x: -island.x; y: -island.y; width: root.width; height: root.height; source: blurred; image-fit: fill; }
            Rectangle { background: rgba(0, 0, 0, 0.43); border-radius: 26px; border-width: 1px; border-color: rgba(255, 255, 255, 0.16); }
            Text { x: 26px; y: 22px; text: "জানো, ইদানীং তোমাকে প্রায়ই স্বপ্নে দেখি।"; color: #f0f0f0; font-size: 24px; font-family: "Noto Sans Bengali"; }
            Text { x: 26px; y: parent.height - 22px - self.height; text: timecode; color: #ffb000; font-size: 18px; font-family: "Noto Sans Bengali"; }
        }
    }
}

static REDRAW: AtomicBool = AtomicBool::new(true);
static FIRST_FRAME: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

unsafe extern "C" fn get_proc(ctx: *mut c_void, name: *const c_char) -> *mut c_void {
    unsafe {
        let f = &*(ctx as *const &dyn Fn(&CStr) -> *const c_void);
        f(CStr::from_ptr(name)) as *mut c_void
    }
}
thread_local! {
    static WIN: RefCell<Option<slint::Weak<W>>> = const { RefCell::new(None) };
}

/// Called by mpv on its own thread when a new frame is ready: mark it and ask Slint to redraw.
unsafe extern "C" fn on_update(_: *mut c_void) {
    REDRAW.store(true, Ordering::SeqCst);
    let _ = slint::invoke_from_event_loop(|| {
        WIN.with(|w| {
            if let Some(win) = w.borrow().as_ref().and_then(|w| w.upgrade()) {
                win.window().request_redraw();
            }
        })
    });
}

struct Target {
    fbo: glow::Framebuffer,
    tex: glow::Texture,
    w: i32,
    h: i32,
}
unsafe fn make_target(gl: &glow::Context, w: i32, h: i32) -> Target {
    unsafe {
        let tex = gl.create_texture().unwrap();
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, w, h, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
        gl.bind_texture(glow::TEXTURE_2D, None);
        let fbo = gl.create_framebuffer().unwrap();
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
        gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(tex), 0);
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        Target { fbo, tex, w, h }
    }
}
unsafe fn blit(gl: &glow::Context, a: &Target, b: &Target) {
    unsafe {
        gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(a.fbo));
        gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(b.fbo));
        gl.blit_framebuffer(0, 0, a.w, a.h, 0, 0, b.w, b.h, glow::COLOR_BUFFER_BIT, glow::LINEAR);
    }
}
fn image_of(t: &Target) -> slint::Image {
    unsafe {
        slint::BorrowedOpenGLTextureBuilder::new_gl_2d_rgba_texture(
            NonZeroU32::new(t.tex.0.get()).unwrap(),
            [t.w as u32, t.h as u32].into(),
        )
        .origin(slint::BorrowedOpenGLTextureOrigin::TopLeft)
        .build()
    }
}

struct Gl {
    gl: glow::Context,
    rc: *mut sys::mpv_render_context,
    video: Target,
    blur: Vec<Target>,
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let media = args[1].clone();
    let run_s: f64 = args[2].parse().unwrap();
    let shot = args[3].clone();
    let label = args.get(4).cloned().unwrap_or_default();

    let mpv = Mpv::with_initializer(|init| {
        init.set_property("vo", "libmpv")?;
        init.set_property("hwdec", "auto-safe")?;
        init.set_property("ao", "null")?;
        init.set_property("loop-file", "inf")?;
        if std::env::var("ANUVOX_START_PAUSED").is_ok() {
            init.set_property("pause", true)?;
        }
        Ok(())
    })
    .unwrap();
    let mpv: &'static Mpv = Box::leak(Box::new(mpv));
    let w = W::new().unwrap();
    let weak = w.as_weak();
    WIN.with(|x| *x.borrow_mut() = Some(w.as_weak()));
    let state: Rc<RefCell<Option<Gl>>> = Rc::new(RefCell::new(None));
    let dts: Rc<RefCell<Vec<f64>>> = Rc::new(RefCell::new(Vec::new()));
    let t0 = Instant::now();
    let last = Rc::new(RefCell::new(Instant::now()));
    let renders = Rc::new(RefCell::new(0u32));
    let (st, d2, l2, r2) = (state.clone(), dts.clone(), last.clone(), renders.clone());
    let media2 = media.clone();
    w.window()
        .set_rendering_notifier(move |rs, api| match rs {
            RenderingState::RenderingSetup => {
                let GraphicsAPI::NativeOpenGL { get_proc_address } = api else { panic!("not OpenGL") };
                let gl = unsafe { glow::Context::from_loader_function_cstr(|s| get_proc_address(s)) };
                let wl = match weak.upgrade().unwrap().window().window_handle().display_handle().map(|h| h.as_raw()) {
                    Ok(RawDisplayHandle::Wayland(h)) => h.display.as_ptr(),
                    _ => std::ptr::null_mut(),
                };
                eprintln!("wayland display: {}", if wl.is_null() { "no" } else { "yes" });
                let gpa: &dyn Fn(&CStr) -> *const c_void = get_proc_address;
                let api_name = CString::new("opengl").unwrap();
                let mut init = sys::mpv_opengl_init_params { get_proc_address: Some(get_proc), get_proc_address_ctx: &gpa as *const _ as *mut c_void };
                let mut params = vec![
                    sys::mpv_render_param { type_: sys::mpv_render_param_type_MPV_RENDER_PARAM_API_TYPE, data: api_name.as_ptr() as *mut c_void },
                    sys::mpv_render_param { type_: sys::mpv_render_param_type_MPV_RENDER_PARAM_OPENGL_INIT_PARAMS, data: &mut init as *mut _ as *mut c_void },
                ];
                if !wl.is_null() {
                    params.push(sys::mpv_render_param { type_: sys::mpv_render_param_type_MPV_RENDER_PARAM_WL_DISPLAY, data: wl });
                }
                params.push(sys::mpv_render_param { type_: 0, data: std::ptr::null_mut() });
                let mut rc = std::ptr::null_mut();
                let err = unsafe { sys::mpv_render_context_create(&mut rc, mpv.ctx.as_ptr(), params.as_mut_ptr()) };
                assert!(err >= 0, "render context: {err}");
                unsafe { sys::mpv_render_context_set_update_callback(rc, Some(on_update), std::ptr::null_mut()) };
                mpv.command("loadfile", &[&media2]).unwrap();
                let size = weak.upgrade().unwrap().window().size();
                let (pw, ph) = (size.width as i32, size.height as i32);
                let video = unsafe { make_target(&gl, pw, ph) };
                let blur = unsafe { vec![make_target(&gl, pw / 4, ph / 4), make_target(&gl, pw / 8, ph / 8), make_target(&gl, pw / 16, ph / 16), make_target(&gl, pw / 8, ph / 8)] };
                let ww = weak.upgrade().unwrap();
                ww.set_video(image_of(&video));
                ww.set_blurred(image_of(&blur[3]));
                *st.borrow_mut() = Some(Gl { gl, rc, video, blur });
            }
            RenderingState::BeforeRendering => {
                if let Some(g) = st.borrow_mut().as_mut() {
                    if REDRAW.swap(false, Ordering::SeqCst) {
                        unsafe {
                            let mut f = sys::mpv_opengl_fbo { fbo: g.video.fbo.0.get() as i32, w: g.video.w, h: g.video.h, internal_format: 0 };
                            let (mut flip, mut blk): (c_int, c_int) = (0, 0);
                            let mut p = [
                                sys::mpv_render_param { type_: sys::mpv_render_param_type_MPV_RENDER_PARAM_OPENGL_FBO, data: &mut f as *mut _ as *mut c_void },
                                sys::mpv_render_param { type_: sys::mpv_render_param_type_MPV_RENDER_PARAM_FLIP_Y, data: &mut flip as *mut _ as *mut c_void },
                                sys::mpv_render_param { type_: sys::mpv_render_param_type_MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME, data: &mut blk as *mut _ as *mut c_void },
                                sys::mpv_render_param { type_: 0, data: std::ptr::null_mut() },
                            ];
                            sys::mpv_render_context_render(g.rc, p.as_mut_ptr());
                            blit(&g.gl, &g.video, &g.blur[0]);
                            blit(&g.gl, &g.blur[0], &g.blur[1]);
                            blit(&g.gl, &g.blur[1], &g.blur[2]);
                            blit(&g.gl, &g.blur[2], &g.blur[3]);
                            g.gl.bind_framebuffer(glow::FRAMEBUFFER, None);
                        }
                        *r2.borrow_mut() += 1;
                    }
                }
            }
            RenderingState::AfterRendering => {
                if std::env::var("ANUVOX_START_PAUSED").is_ok() && *r2.borrow() >= 1 && mpv.get_property::<bool>("pause").unwrap_or(false) {
                    let delay: u64 = std::env::var("ANUVOX_UNPAUSE_DELAY_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
                    if FIRST_FRAME.get().is_none() { let _ = FIRST_FRAME.set(Instant::now()); }
                    if FIRST_FRAME.get().unwrap().elapsed().as_millis() as u64 >= delay {
                        let _ = mpv.set_property("pause", false);
                        eprintln!("unpaused at t={:.2}s", t0.elapsed().as_secs_f64());
                    }
                }
                let now = Instant::now();
                if now.duration_since(t0).as_secs_f64() > 1.0 {
                    d2.borrow_mut().push(now.duration_since(*l2.borrow()).as_secs_f64() * 1000.0);
                }
                *l2.borrow_mut() = now;
                if let Some(g) = st.borrow().as_ref() {
                    unsafe { sys::mpv_render_context_report_swap(g.rc) };
                }
            }
            _ => {}
        })
        .unwrap();

    let tc = slint::Timer::default();
    let weak2 = w.as_weak();
    tc.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(100), move || {
        let pos = mpv.get_property::<f64>("time-pos").unwrap_or(0.0);
        weak2.upgrade().unwrap().set_timecode(format!("{:02}:{:05.2}   1.00x   Dub • বাংলা", (pos / 60.0) as i32, pos % 60.0).into());
    });
    let weak3 = w.as_weak();
    if shot != "-" { slint::Timer::single_shot(std::time::Duration::from_millis(8000), move || {
        if let Ok(s) = weak3.upgrade().unwrap().window().take_snapshot() {
            image::save_buffer(&shot, s.as_bytes(), s.width(), s.height(), image::ColorType::Rgba8).unwrap();
        }
    }); }
    let sampler = slint::Timer::default();
    let t_start = Instant::now();
    let sample_ms: u64 = std::env::var("ANUVOX_SAMPLE_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(5000);
    sampler.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(sample_ms), move || {
        eprintln!("t={:.0}s drops={}", t_start.elapsed().as_secs_f64(), mpv.get_property::<i64>("frame-drop-count").unwrap_or(-1));
    });
    if std::env::var("ANUVOX_NO_ISLAND").is_ok() {
        w.set_show_island(false);
    }
    let mut seek_timers = Vec::new();
    if let Ok(spec) = std::env::var("ANUVOX_SEEK_AT") {
        // comma list of wall_s:target_s
        for item in spec.split(',') {
            let (at, to) = item.split_once(':').unwrap();
            let (at, to): (f64, f64) = (at.parse().unwrap(), to.parse().unwrap());
            let t = slint::Timer::default();
            t.start(slint::TimerMode::SingleShot, std::time::Duration::from_secs_f64(at), move || {
                let _ = mpv.command("seek", &[&to.to_string(), "absolute"]);
                eprintln!("seek to {to}s at t={at}s");
            });
            seek_timers.push(t);
        }
    }
    let (d3, r3) = (dts.clone(), renders.clone());
    slint::Timer::single_shot(std::time::Duration::from_secs_f64(run_s), move || {
        let mut d = d3.borrow().clone();
        d.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let n = d.len().max(1);
        let pct = |p: f64| d.get(((n as f64 - 1.0) * p) as usize).copied().unwrap_or(0.0);
        let get = |k: &str| mpv.get_property::<i64>(k).unwrap_or(-1);
        println!(
            "{{\"toolkit\":\"slint-femtovg\",\"label\":\"{}\",\"ui_frames\":{},\"ui_fps\":{:.1},\"ui_dt_ms_median\":{:.2},\"ui_dt_ms_p95\":{:.2},\"ui_dt_ms_max\":{:.2},\"ui_frames_over_25ms\":{},\"mpv_renders\":{},\"frame_drop_count\":{},\"decoder_frame_drop_count\":{},\"vo_delayed_frame_count\":{},\"estimated_vf_fps\":{:.2},\"hwdec\":\"{}\"}}",
            label, d.len(), d.len() as f64 / run_s, pct(0.5), pct(0.95), d.last().copied().unwrap_or(0.0),
            d.iter().filter(|x| **x > 25.0).count(), r3.borrow(), get("frame-drop-count"), get("decoder-frame-drop-count"),
            get("vo-delayed-frame-count"), mpv.get_property::<f64>("estimated-vf-fps").unwrap_or(-1.0),
            mpv.get_property::<String>("hwdec-current").unwrap_or_default()
        );
        std::process::exit(0);
    });
    w.run().unwrap();
}
