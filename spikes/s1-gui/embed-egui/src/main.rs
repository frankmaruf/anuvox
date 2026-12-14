//! S-1 embedding spike: egui (glow) + libmpv render API (throwaway).
//!
//! usage: embed-egui <media> <run-seconds> <shot.png> <label>
//! Video fills the window; a rounded "glass" island slides across it, showing a
//! blurred copy of the live video behind translucent tint and Bengali text.
//! Prints one JSON line with mpv drop counters and UI frame-time stats.

use eframe::{egui, glow};
use glow::HasContext;
use libmpv2::Mpv;
use libmpv2_sys as sys;
use raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

type GetProc = Arc<dyn Fn(&std::ffi::CStr) -> *const c_void + Send + Sync>;

unsafe extern "C" fn get_proc(ctx: *mut c_void, name: *const c_char) -> *mut c_void {
    unsafe {
        let f = &*(ctx as *const GetProc);
        f(CStr::from_ptr(name)) as *mut c_void
    }
}

struct Redraw {
    flag: AtomicBool,
    ctx: egui::Context,
}

unsafe extern "C" fn on_update(ctx: *mut c_void) {
    unsafe {
        let r = &*(ctx as *const Redraw);
        r.flag.store(true, Ordering::SeqCst);
        r.ctx.request_repaint();
    }
}

/// Raw render call: FBO, no flip, and BLOCK_FOR_TARGET_TIME as given.
unsafe fn mpv_render(rc: *mut sys::mpv_render_context, fbo: i32, w: i32, h: i32, block: bool) -> c_int {
    unsafe {
        let mut f = sys::mpv_opengl_fbo { fbo, w, h, internal_format: 0 };
        let mut flip: c_int = 0;
        let mut blk: c_int = block as c_int;
        let mut params = [
            sys::mpv_render_param { type_: sys::mpv_render_param_type_MPV_RENDER_PARAM_OPENGL_FBO, data: &mut f as *mut _ as *mut c_void },
            sys::mpv_render_param { type_: sys::mpv_render_param_type_MPV_RENDER_PARAM_FLIP_Y, data: &mut flip as *mut _ as *mut c_void },
            sys::mpv_render_param { type_: sys::mpv_render_param_type_MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME, data: &mut blk as *mut _ as *mut c_void },
            sys::mpv_render_param { type_: 0, data: std::ptr::null_mut() },
        ];
        sys::mpv_render_context_render(rc, params.as_mut_ptr())
    }
}

struct Target {
    fbo: glow::Framebuffer,
    tex: glow::Texture,
    w: i32,
    h: i32,
    id: egui::TextureId,
}

unsafe fn make_target(gl: &glow::Context, frame: &mut eframe::Frame, w: i32, h: i32) -> Target {
    unsafe {
        let tex = gl.create_texture().unwrap();
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, w, h, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
        let fbo = gl.create_framebuffer().unwrap();
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
        gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(tex), 0);
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        let id = frame.register_native_glow_texture(tex);
        Target { fbo, tex, w, h, id }
    }
}

unsafe fn blit(gl: &glow::Context, a: &Target, b: &Target) {
    unsafe {
        gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(a.fbo));
        gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(b.fbo));
        gl.blit_framebuffer(0, 0, a.w, a.h, 0, 0, b.w, b.h, glow::COLOR_BUFFER_BIT, glow::LINEAR);
    }
}

struct App {
    mpv: &'static Mpv,
    rc: *mut sys::mpv_render_context,
    block: bool,
    gl: Arc<glow::Context>,
    video: Option<Target>,
    blur: Vec<Target>, // 1/4, 1/8, 1/16, back to 1/8
    redraw: &'static Redraw,
    t0: Instant,
    last: Instant,
    dts: Vec<f32>,
    run_s: f32,
    shot: String,
    label: String,
    shot_done: Arc<AtomicBool>,
    shot_sent: bool,
    mpv_renders: u32,
    next_sample: f32,
}

impl App {
    fn report(&self) {
        let mut d = self.dts.clone();
        d.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let n = d.len().max(1);
        let pct = |p: f32| d.get(((n as f32 - 1.0) * p) as usize).copied().unwrap_or(0.0);
        let get = |k: &str| self.mpv.get_property::<i64>(k).unwrap_or(-1);
        let fps = self.mpv.get_property::<f64>("estimated-vf-fps").unwrap_or(-1.0);
        let hw = self.mpv.get_property::<String>("hwdec-current").unwrap_or_default();
        println!(
            "{{\"toolkit\":\"egui-glow\",\"label\":\"{}\",\"ui_frames\":{},\"ui_fps\":{:.1},\"ui_dt_ms_median\":{:.2},\"ui_dt_ms_p95\":{:.2},\"ui_dt_ms_max\":{:.2},\"ui_frames_over_25ms\":{},\"mpv_renders\":{},\"frame_drop_count\":{},\"decoder_frame_drop_count\":{},\"vo_delayed_frame_count\":{},\"mistimed_frame_count\":{},\"estimated_vf_fps\":{:.2},\"hwdec\":\"{}\"}}",
            self.label,
            d.len(),
            d.len() as f32 / self.run_s,
            pct(0.5),
            pct(0.95),
            d.last().copied().unwrap_or(0.0),
            d.iter().filter(|x| **x > 25.0).count(),
            self.mpv_renders,
            get("frame-drop-count"),
            get("decoder-frame-drop-count"),
            get("vo-delayed-frame-count"),
            get("mistimed-frame-count"),
            fps,
            hw
        );
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let now = Instant::now();
        let el = now.duration_since(self.t0).as_secs_f32();
        if el > 1.0 {
            self.dts.push(now.duration_since(self.last).as_secs_f32() * 1000.0);
        }
        self.last = now;

        let full = ui.max_rect();
        let ppp = ctx.pixels_per_point();
        let (w, h) = ((full.width() * ppp) as i32, (full.height() * ppp) as i32);
        let gl = self.gl.clone();
        unsafe {
            sys::mpv_render_context_report_swap(self.rc);
            if self.video.as_ref().map(|v| (v.w, v.h)) != Some((w, h)) {
                self.video = Some(make_target(&gl, frame, w, h));
                self.blur = vec![
                    make_target(&gl, frame, w / 4, h / 4),
                    make_target(&gl, frame, w / 8, h / 8),
                    make_target(&gl, frame, w / 16, h / 16),
                    make_target(&gl, frame, w / 8, h / 8),
                ];
                self.redraw.flag.store(true, Ordering::SeqCst);
            }
            let v = self.video.as_ref().unwrap();
            if self.redraw.flag.swap(false, Ordering::SeqCst) {
                let fbo = v.fbo.0.get() as i32;
                mpv_render(self.rc, fbo, v.w, v.h, self.block);
                self.mpv_renders += 1;
                blit(&gl, v, &self.blur[0]);
                blit(&gl, &self.blur[0], &self.blur[1]);
                blit(&gl, &self.blur[1], &self.blur[2]);
                blit(&gl, &self.blur[2], &self.blur[3]);
                gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            }
        }
        let vid = self.video.as_ref().unwrap().id;
        let blur_id = self.blur[3].id;
        let painter = ui.painter().clone();
        painter.image(vid, full, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);

        // Sliding glass island.
        let iw = 620.0;
        let ih = 132.0;
        let cx = full.center().x + (el * 1.3).sin() * (full.width() - iw) * 0.45;
        let island = egui::Rect::from_center_size(egui::pos2(cx, full.bottom() - 110.0), egui::vec2(iw, ih));
        let uv = egui::Rect::from_min_max(
            egui::pos2((island.min.x - full.min.x) / full.width(), (island.min.y - full.min.y) / full.height()),
            egui::pos2((island.max.x - full.min.x) / full.width(), (island.max.y - full.min.y) / full.height()),
        );
        let r = egui::CornerRadius::same(26);
        ui.put(island, egui::Image::new((blur_id, island.size())).uv(uv).corner_radius(r));
        painter.rect(island, r, egui::Color32::from_black_alpha(110), egui::Stroke::new(1.0, egui::Color32::from_white_alpha(40)), egui::StrokeKind::Inside);
        painter.text(island.left_top() + egui::vec2(26.0, 22.0), egui::Align2::LEFT_TOP, "জানো, ইদানীং তোমাকে প্রায়ই স্বপ্নে দেখি।", egui::FontId::proportional(24.0), egui::Color32::from_gray(240));
        let pos = self.mpv.get_property::<f64>("time-pos").unwrap_or(0.0);
        painter.text(island.left_bottom() + egui::vec2(26.0, -24.0), egui::Align2::LEFT_BOTTOM, format!("{:02}:{:05.2}   1.00x   Dub • বাংলা", (pos / 60.0) as i32, pos % 60.0), egui::FontId::proportional(18.0), egui::Color32::from_rgb(255, 176, 0));

        if el > 8.0 && !self.shot_sent && self.shot != "-" {
            self.shot_sent = true;
            let out = self.shot.clone();
            let done = self.shot_done.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
                let [w, h] = img.size();
                let rgba: Vec<u8> = img.pixels().iter().flat_map(|p| p.to_array()).collect();
                image::save_buffer(&out, &rgba, w as u32, h as u32, image::ColorType::Rgba8).unwrap();
                done.store(true, Ordering::SeqCst);
            })));
        }
        if el >= self.next_sample {
            eprintln!("t={:.0}s drops={}", el, self.mpv.get_property::<i64>("frame-drop-count").unwrap_or(-1));
            self.next_sample += 5.0;
        }
        if el > self.run_s {
            self.report();
            std::process::exit(0);
        }
        ctx.request_repaint();
    }
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();
    let media = args[1].clone();
    let run_s: f32 = args[2].parse().unwrap();
    let shot = args[3].clone();
    let label = args.get(4).cloned().unwrap_or_default();
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1280.0, 720.0]).with_title("anuvox-s1-embed-egui"),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native("anuvox-s1-embed-egui", opts, Box::new(move |cc| {
        let mut fonts = egui::FontDefinitions::default();
        for (name, path) in [
            ("noto", "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf"),
            ("bn", "/usr/share/fonts/truetype/noto/NotoSansBengali-Regular.ttf"),
        ] {
            fonts.font_data.insert(name.into(), Arc::new(egui::FontData::from_owned(std::fs::read(path).unwrap())));
            fonts.families.get_mut(&egui::FontFamily::Proportional).unwrap().insert(0, name.into());
        }
        cc.egui_ctx.set_fonts(fonts);

        let mpv = Mpv::with_initializer(|init| {
            init.set_property("vo", "libmpv")?;
            init.set_property("hwdec", "auto-safe")?;
            init.set_property("ao", "null")?;
            init.set_property("loop-file", "inf")?;
            init.set_property("terminal", "no")?;
            Ok(())
        })
        .unwrap();
        let mpv: &'static Mpv = Box::leak(Box::new(mpv));
        let gp: GetProc = cc.get_proc_address.clone().expect("glow get_proc_address");
        let gp_ptr = Box::into_raw(Box::new(gp)) as *mut c_void;
        let wl = match cc.display_handle().map(|h| h.as_raw()) {
            Ok(RawDisplayHandle::Wayland(h)) => h.display.as_ptr(),
            _ => std::ptr::null_mut(),
        };
        eprintln!("wayland display handle: {}", if wl.is_null() { "none" } else { "yes" });
        let api = CString::new("opengl").unwrap();
        let mut init = sys::mpv_opengl_init_params { get_proc_address: Some(get_proc), get_proc_address_ctx: gp_ptr };
        let mut params = vec![
            sys::mpv_render_param { type_: sys::mpv_render_param_type_MPV_RENDER_PARAM_API_TYPE, data: api.as_ptr() as *mut c_void },
            sys::mpv_render_param { type_: sys::mpv_render_param_type_MPV_RENDER_PARAM_OPENGL_INIT_PARAMS, data: &mut init as *mut _ as *mut c_void },
        ];
        if !wl.is_null() && std::env::var("ANUVOX_NO_WL").is_err() {
            params.push(sys::mpv_render_param { type_: sys::mpv_render_param_type_MPV_RENDER_PARAM_WL_DISPLAY, data: wl });
        }
        params.push(sys::mpv_render_param { type_: 0, data: std::ptr::null_mut() });
        let mut rc: *mut sys::mpv_render_context = std::ptr::null_mut();
        let err = unsafe { sys::mpv_render_context_create(&mut rc, mpv.ctx.as_ptr(), params.as_mut_ptr()) };
        assert!(err >= 0, "mpv_render_context_create failed: {err}");
        let redraw: &'static Redraw = Box::leak(Box::new(Redraw { flag: AtomicBool::new(true), ctx: cc.egui_ctx.clone() }));
        unsafe { sys::mpv_render_context_set_update_callback(rc, Some(on_update), redraw as *const Redraw as *mut c_void) };
        let block = std::env::var("ANUVOX_BLOCK").is_ok();
        mpv.command("loadfile", &[&media]).unwrap();
        let now = Instant::now();
        Ok(Box::new(App {
            mpv,
            rc,
            block,
            gl: cc.gl.clone().unwrap(),
            video: None,
            blur: vec![],
            redraw,
            t0: now,
            last: now,
            dts: vec![],
            run_s,
            shot,
            label,
            shot_done: Arc::new(AtomicBool::new(false)),
            shot_sent: false,
            mpv_renders: 0,
            next_sample: 5.0,
        }))
    }))
}
