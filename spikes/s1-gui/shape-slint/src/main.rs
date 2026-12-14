slint::slint! {
    export component W inherits Window {
        title: "anuvox-s1-slint";
        width: 900px;
        height: 440px;
        background: #101010;
        in property <string> lines;
        in property <length> fsize: 26px;
        Text { x: 20px; y: 20px; text: lines; color: #f0f0f0; font-size: fsize; }
    }
}

fn main() {
    let out = std::env::args().nth(1).expect("output png path");
    let w = W::new().unwrap();
    let txt = std::env::args().nth(2).map(|p| std::fs::read_to_string(p).unwrap()).unwrap_or(include_str!("../../shaping_lines.txt").into());
    w.set_lines(txt.into());
    if let Some(sz) = std::env::args().nth(3) { w.set_fsize(sz.parse().unwrap()); }
    let weak = w.as_weak();
    slint::Timer::single_shot(std::time::Duration::from_millis(1200), move || {
        let w = weak.upgrade().unwrap();
        let snap = w.window().take_snapshot().unwrap();
        image::save_buffer(&out, snap.as_bytes(), snap.width(), snap.height(), image::ColorType::Rgba8).unwrap();
        slint::quit_event_loop().unwrap();
    });
    w.run().unwrap();
}
