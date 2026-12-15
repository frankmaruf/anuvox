//! Renders every mockup screen to a PNG file.
//! usage: anuvox-design <folder with film stills f*.png> <output folder>

use slint::{ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};
use std::{cell::Cell, path::Path, rc::Rc, time::Duration};

slint::include_modules!();

/// The film and its blurred copy, placed the way the window shows them: whole picture, black around it.
fn scene(file: &Path, width: u32, height: u32) -> (Image, Image) {
    let still = image::open(file).expect("still").to_rgba8();
    let scale = (width as f32 / still.width() as f32).min(height as f32 / still.height() as f32);
    let (w, h) = ((still.width() as f32 * scale) as u32, (still.height() as f32 * scale) as u32);
    let fitted = image::imageops::resize(&still, w, h, image::imageops::FilterType::Triangle);
    let mut canvas = image::RgbaImage::from_pixel(width, height, image::Rgba([0, 0, 0, 255]));
    image::imageops::overlay(&mut canvas, &fitted, i64::from((width - w) / 2), i64::from((height - h) / 2));
    let convert = |i: &image::RgbaImage| Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(i.as_raw(), i.width(), i.height()));
    let blurred = image::imageops::fast_blur(&canvas, 28.0);
    (convert(&canvas), convert(&blurred))
}

fn main() -> Result<(), slint::PlatformError> {
    let args: Vec<String> = std::env::args().collect();
    let (stills, out) = (Path::new(&args[1]).to_path_buf(), Path::new(&args[2]).to_path_buf());
    let still = move |t: u32| stills.join(format!("f{t}.png"));
    let ui = Mockup::new()?;
    let line = |time: &str, who: &str, original: &str, dub: &str, now| Spoken { time: time.into(), who: who.into(), original: original.into(), dub: dub.into(), now };
    ui.set_lines(ModelRc::new(VecModel::from(vec![
        line("4:18", "Woman 1", "昨日の夜、駅の前で古い友達に会いました。", "কাল রাতে স্টেশনের সামনে এক পুরোনো বন্ধুর সাথে দেখা।", false),
        line("4:24", "Man 1", "え、本当に？", "তাই নাকি?", false),
        line("4:27", "Woman 1", "うん、十年ぶりだったよ。", "হ্যাঁ, দশ বছর পর।", false),
        line("4:36", "Man 1", "それで、何を話したの？", "তারপর, কী কথা হলো?", true),
        line("4:39", "Woman 1", "仕事のこととか、家族のこととか、いろいろ。", "কাজের কথা, বাড়ির কথা, নানা কিছু।", false),
        line("4:44", "Man 1", "いいね。", "বাহ, ভালো।", false),
    ])));
    let recents: Vec<Image> = [345, 205, 420, 268].iter().map(|t| Image::load_from_path(&still(*t)).expect("still")).collect();
    ui.set_stills(ModelRc::new(VecModel::from(recents)));

    const SCREENS: [(&str, u32); 7] = [("player", 300), ("calm", 300), ("audio", 154), ("transcript", 490), ("assistant", 345), ("start", 345), ("settings", 345)];
    let step = Rc::new(Cell::new(0));
    let (weak, timer) = (ui.as_weak(), slint::Timer::default());
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(450), move || {
        let ui = weak.unwrap();
        let n = step.get();
        if n > 0 {
            let shot = ui.window().take_snapshot().expect("snapshot");
            let file = out.join(format!("{}-{}.png", n, SCREENS[n - 1].0));
            image::save_buffer(&file, shot.as_bytes(), shot.width(), shot.height(), image::ColorType::Rgba8).expect("save");
        }
        let Some((screen, t)) = SCREENS.get(n) else { return slint::quit_event_loop().unwrap() };
        let stage = if matches!(*screen, "transcript" | "assistant") { 880 } else { 1280 };
        let (film, blurred) = scene(&still(*t), stage * 3 / 2, 1080);
        ui.set_film(film);
        ui.set_blurred(blurred);
        ui.set_screen((*screen).into());
        step.set(n + 1);
    });
    ui.run()
}
