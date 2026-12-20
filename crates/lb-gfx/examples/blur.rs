//! Backdrop-blur spike: glass panels over moving colour, with a frame-time readout.
//! Run: cargo run --release -p lb-gfx --example blur

use std::time::Instant;

use iced::widget::{button, container, row, shader, stack, text};
use iced::{window, Background, Border, Color, Element, Length, Subscription, Theme};
use lb_design::tokens::radius;
use lb_design::tokens::{Material, Theme as Mode, Tokens};
use lb_design::Rgb;
use lb_gfx::{Glass, Layer, Squircle};

#[derive(Debug, Clone)]
enum Msg {
    ToggleTheme,
    Frame(Instant),
}

struct Blur {
    mode: Mode,
    start: Instant,
    last: Option<Instant>,
    ms: f32,
}

fn col(c: Rgb) -> Color {
    Color::from_rgb8(c.r, c.g, c.b)
}

fn arr(c: Rgb, a: f32) -> [f32; 4] {
    [
        c.r as f32 / 255.0,
        c.g as f32 / 255.0,
        c.b as f32 / 255.0,
        a,
    ]
}

fn accent_button(t: Tokens) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let base = match status {
            button::Status::Hovered => t.accent.mix(Rgb::new(255, 255, 255), 0.12),
            button::Status::Pressed => t.accent.mix(Rgb::new(0, 0, 0), 0.12),
            _ => t.accent,
        };
        button::Style {
            background: Some(Background::Color(col(base))),
            text_color: col(t.on_accent),
            border: Border {
                radius: 10.0.into(),
                ..Border::default()
            },
            ..button::Style::default()
        }
    }
}

impl Blur {
    fn new() -> Self {
        Self {
            mode: Mode::Dark,
            start: Instant::now(),
            last: None,
            ms: 16.7,
        }
    }

    fn update(&mut self, msg: Msg) {
        match msg {
            Msg::ToggleTheme => {
                self.mode = match self.mode {
                    Mode::Light => Mode::Dark,
                    Mode::Dark => Mode::Light,
                }
            }
            Msg::Frame(now) => {
                if let Some(last) = self.last {
                    let dt = now.saturating_duration_since(last).as_secs_f32() * 1000.0;
                    self.ms = self.ms * 0.92 + dt * 0.08;
                }
                self.last = Some(now);
            }
        }
    }

    // Always animating: this is a stress test, not the app.
    fn subscription(&self) -> Subscription<Msg> {
        window::frames().map(Msg::Frame)
    }

    fn theme(&self) -> Theme {
        match self.mode {
            Mode::Light => Theme::Light,
            Mode::Dark => Theme::Dark,
        }
    }

    fn view(&self) -> Element<'_, Msg> {
        let t = Tokens::for_theme(self.mode);
        let time = self.start.elapsed().as_secs_f32();

        // Layer 0: moving colour + sharp stripes (so blur is obvious).
        let mut items =
            vec![Squircle::new(0.0, 0.0, 4000.0, 3000.0, 0.0).fill(arr(t.background, 1.0))];
        let palette = [
            0x2DD4BF_u32,
            0x7C8BFF,
            0xF2A93B,
            0xE0457B,
            0x3B82F6,
            0x34D399,
        ];
        for i in 0..10 {
            let f = i as f32;
            let x = 520.0 + 400.0 * (time * 0.35 + f * 1.7).sin();
            let y = 330.0 + 250.0 * (time * 0.27 + f * 2.3).cos();
            let s = 170.0 + (i % 3) as f32 * 60.0;
            items.push(
                Squircle::new(x - s / 2.0, y - s / 2.0, s, s, 60.0)
                    .fill(arr(Rgb::hex(palette[i % 6]), 1.0)),
            );
        }
        for i in 0..8 {
            let x = (i as f32 * 140.0 + time * 40.0) % 1100.0 - 50.0;
            items.push(Squircle::new(x, 0.0, 5.0, 900.0, 0.0).fill([1.0, 1.0, 1.0, 0.9]));
        }
        let scene = shader(Layer { items })
            .width(Length::Fill)
            .height(Length::Fill);

        // Layer 1+: glass panels, each with its label in a layer above the glass.
        let panel = |material: Material, name: &'static str| -> Element<'_, Msg> {
            stack![
                shader(Glass::new(material, self.mode, radius::SHEET))
                    .width(Length::Fill)
                    .height(Length::Fill),
                container(text(name).size(17).color(col(t.label))).padding(16),
            ]
            .width(260)
            .height(170)
            .into()
        };
        let panels = container(
            row![
                panel(Material::Thin, "Thin"),
                panel(Material::Regular, "Regular"),
                panel(Material::Chrome, "Chrome"),
            ]
            .spacing(32),
        )
        .center(Length::Fill);

        let hud = container(
            row![
                text(format!(
                    "frame {:.1} ms  ({:.0} fps)",
                    self.ms,
                    1000.0 / self.ms.max(0.1)
                ))
                .size(13)
                .color(col(t.label)),
                button(text("Light / Dark"))
                    .style(accent_button(t))
                    .on_press(Msg::ToggleTheme),
            ]
            .spacing(16),
        )
        .padding(16);

        stack![scene, panels, hud]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }
}

fn main() -> iced::Result {
    iced::application(Blur::new, Blur::update, Blur::view)
        .title("HALO · backdrop blur spike")
        .subscription(Blur::subscription)
        .theme(Blur::theme)
        .window_size((1000.0, 700.0))
        .run()
}
