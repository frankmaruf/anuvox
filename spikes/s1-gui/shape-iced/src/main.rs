use iced::widget::{container, text};
use iced::{window, Color, Element, Length, Task, Theme};

const LINES: &str = include_str!("../../shaping_lines.txt");
fn txt() -> String { std::env::args().nth(2).map(|p| std::fs::read_to_string(p).unwrap()).unwrap_or(LINES.into()) }
fn size() -> f32 { std::env::args().nth(3).map(|s| s.parse().unwrap()).unwrap_or(26.0) }

#[derive(Debug, Clone)]
enum Msg {
    Shot(window::Screenshot),
}

fn view(_: &()) -> Element<'_, Msg> {
    container(text(txt()).size(size()).color(Color::from_rgb8(240, 240, 240)))
        .padding(20)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(|_| container::Style { background: Some(Color::from_rgb8(16, 16, 16).into()), ..Default::default() })
        .into()
}

fn update(_: &mut (), m: Msg) -> Task<Msg> {
    match m {
        Msg::Shot(s) => {
            let out = std::env::args().nth(1).expect("output png path");
            image::save_buffer(&out, &s.rgba, s.size.width, s.size.height, image::ColorType::Rgba8).unwrap();
            iced::exit()
        }
    }
}

fn main() -> iced::Result {
    iced::application(
        || ((), window::latest().and_then(window::screenshot).map(Msg::Shot)),
        update,
        view,
    )
    .title("anuvox-s1-iced")
    .theme(|_: &()| Theme::Dark)
    .window_size((900.0, 440.0))
    .run()
}
