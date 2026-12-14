use eframe::egui;
use std::sync::Arc;

const LINES: &str = include_str!("../../shaping_lines.txt");
fn text() -> String { std::env::args().nth(2).map(|p| std::fs::read_to_string(p).unwrap()).unwrap_or(LINES.into()) }
fn size() -> f32 { std::env::args().nth(3).map(|s| s.parse().unwrap()).unwrap_or(26.0) }

struct App {
    out: String,
    frames: u32,
    done: std::sync::Arc<std::sync::atomic::AtomicBool>,
}
impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::Frame::new().fill(egui::Color32::from_gray(16)).inner_margin(20.0).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            ui.label(egui::RichText::new(text()).size(size()).color(egui::Color32::from_gray(240)));
        });
        let ctx = ui.ctx().clone();
        self.frames += 1;
        if self.frames == 10 {
            let out = self.out.clone();
            let done = self.done.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
                let [w, h] = img.size();
                let rgba: Vec<u8> = img.pixels().iter().flat_map(|p| p.to_array()).collect();
                image::save_buffer(&out, &rgba, w as u32, h as u32, image::ColorType::Rgba8).unwrap();
                done.store(true, std::sync::atomic::Ordering::SeqCst);
            })));
        }
        if self.done.load(std::sync::atomic::Ordering::SeqCst) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        ctx.request_repaint();
    }
}

fn main() -> eframe::Result {
    let out = std::env::args().nth(1).expect("output png path");
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([900.0, 440.0]).with_title("anuvox-s1-egui"),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native("anuvox-s1-egui", opts, Box::new(|cc| {
        let mut fonts = egui::FontDefinitions::default();
        for (name, path) in [
            ("noto", "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf"),
            ("bn", "/usr/share/fonts/truetype/noto/NotoSansBengali-Regular.ttf"),
            ("hi", "/usr/share/fonts/truetype/noto/NotoSansDevanagari-Regular.ttf"),
        ] {
            fonts.font_data.insert(name.into(), Arc::new(egui::FontData::from_owned(std::fs::read(path).unwrap())));
            fonts.families.get_mut(&egui::FontFamily::Proportional).unwrap().insert(0, name.into());
        }
        cc.egui_ctx.set_fonts(fonts);
        Ok(Box::new(App { out, frames: 0, done: Default::default() }))
    }))
}
