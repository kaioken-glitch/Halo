//! Phase 0 kitchen-sink: squircles, type scale, springs, contrast, Light/Dark (Lagoon).
//! Run: cargo run -p lb-gfx --example showcase

use std::time::Instant;

use iced::font::{Family, Weight};
use iced::widget::{button, container, row, scrollable, shader, text, Column};
use iced::{window, Background, Border, Color, Element, Font, Length, Subscription, Theme};
use lb_design::fonts;
use lb_design::tokens::text as ty;
use lb_design::tokens::{Theme as Mode, Tokens};
use lb_design::{contrast_ratio, Animator, Rgb, Spring};
use lb_gfx::{Layer, Squircle};

const APP_NAME: &str = "HALO";

#[derive(Debug, Clone)]
enum Msg {
    ToggleTheme,
    ToggleSpring,
    Frame(Instant),
}

struct Showcase {
    mode: Mode,
    crit: Animator,
    over: Animator,
    last: Option<Instant>,
    frame_ms: f32,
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

fn weight_font(w: u16) -> Font {
    let weight = match w {
        0..=499 => Weight::Normal,
        500..=599 => Weight::Medium,
        600..=649 => Weight::Semibold,
        _ => Weight::Bold,
    };
    Font {
        family: Family::Name(fonts::FAMILY),
        weight,
        ..Font::DEFAULT
    }
}

impl Showcase {
    fn new() -> Self {
        Self {
            mode: Mode::Dark,
            crit: Animator::new(0.0, Spring::hover()),
            over: Animator::new(0.0, Spring::expand()),
            last: None,
            frame_ms: 0.0,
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
            Msg::ToggleSpring => {
                let to = if self.crit.target() < 0.5 { 1.0 } else { 0.0 };
                self.crit.set_target(to);
                self.over.set_target(to);
                self.last = None;
            }
            Msg::Frame(now) => {
                let dt = self
                    .last
                    .map(|l| now.saturating_duration_since(l).as_secs_f32())
                    .unwrap_or(1.0 / 60.0)
                    .min(0.05);
                self.last = Some(now);
                self.frame_ms = dt * 1000.0;
                self.crit.step(dt);
                self.over.step(dt);
            }
        }
    }

    // Frames are requested only while a spring is moving: zero idle CPU.
    fn subscription(&self) -> Subscription<Msg> {
        if self.crit.is_animating() || self.over.is_animating() {
            window::frames().map(Msg::Frame)
        } else {
            Subscription::none()
        }
    }

    fn theme(&self) -> Theme {
        match self.mode {
            Mode::Light => Theme::Light,
            Mode::Dark => Theme::Dark,
        }
    }

    fn view(&self) -> Element<'_, Msg> {
        let t = Tokens::for_theme(self.mode);
        let label = col(t.label);
        let secondary = col(t.secondary_label);
        // Glass-style highlight: only visible on dark; zero on light so solid fills have no halo.
        let highlight = match self.mode {
            Mode::Light => arr(Rgb::new(255, 255, 255), 0.0),
            Mode::Dark => arr(Rgb::new(255, 255, 255), 0.14),
        };

        // Header
        let header = row![
            text(APP_NAME)
                .size(ty::LARGE_TITLE.size)
                .font(weight_font(ty::LARGE_TITLE.weight))
                .color(label),
            container(
                button(text(match self.mode {
                    Mode::Light => "Switch to Dark",
                    Mode::Dark => "Switch to Light",
                }))
                .style(accent_button(t))
                .on_press(Msg::ToggleTheme)
            )
            .width(Length::Fill)
            .align_right(Length::Fill),
        ];

        // Squircle radii: 6 / 10 / 14 / 22
        let radii = [6.0_f32, 10.0, 14.0, 22.0];
        let items: Vec<Squircle> = radii
            .iter()
            .enumerate()
            .map(|(i, r)| {
                Squircle::new(i as f32 * 112.0, 0.0, 96.0, 96.0, *r)
                    .fill(arr(t.accent, 1.0))
                    .stroke(highlight, 1.0)
            })
            .collect();
        let radii_labels = row(radii.iter().map(|r| -> Element<'_, Msg> {
            text(format!("r = {r}"))
                .size(ty::CAPTION.size)
                .color(secondary)
                .width(112)
                .into()
        }));

        // Circular arc vs squircle at r = 22
        let circular = container(
            text("circular arc")
                .size(ty::CAPTION.size)
                .color(col(t.on_accent)),
        )
        .width(140)
        .height(140)
        .padding(10)
        .style(move |_: &Theme| container::Style {
            background: Some(Background::Color(col(t.accent))),
            border: Border {
                radius: 22.0.into(),
                ..Border::default()
            },
            ..container::Style::default()
        });
        let squircle = shader(Layer {
            items: vec![Squircle::new(0.0, 0.0, 140.0, 140.0, 22.0)
                .fill(arr(t.accent, 1.0))
                .stroke(highlight, 1.0)],
        })
        .width(140)
        .height(140);
        let compare = row![
            circular,
            squircle,
            text("Left: circular arc. Right: continuous-curvature squircle (n = 5). Compare the corner-to-edge transition.")
                .size(ty::CALLOUT.size)
                .color(secondary)
                .width(Length::Fill),
        ]
        .spacing(16);

        // Springs
        let travel = 420.0;
        let bars = shader(Layer {
            items: vec![
                Squircle::new(self.crit.value * travel, 0.0, 36.0, 36.0, 10.0)
                    .fill(arr(t.accent, 1.0))
                    .stroke(highlight, 1.0),
                Squircle::new(self.over.value * travel, 48.0, 36.0, 36.0, 10.0)
                    .fill(arr(t.accent_text, 1.0))
                    .stroke(highlight, 1.0),
            ],
        })
        .width(Length::Fill)
        .height(84);
        let springs = row![
            button(text("Toggle (interrupt mid-flight)"))
                .style(accent_button(t))
                .on_press(Msg::ToggleSpring),
            text(format!(
                "top: critical, no overshoot · bottom: slight overshoot · last frame {:.1} ms",
                self.frame_ms
            ))
            .size(ty::CALLOUT.size)
            .color(secondary),
        ]
        .spacing(16);

        // Type scale
        let scale = [
            ("Large Title", ty::LARGE_TITLE),
            ("Title 1", ty::TITLE_1),
            ("Title 2", ty::TITLE_2),
            ("Title 3", ty::TITLE_3),
            ("Body", ty::BODY),
            ("Callout", ty::CALLOUT),
            ("Caption", ty::CAPTION),
        ];
        let type_col = Column::with_children(scale.iter().map(|(name, s)| -> Element<'_, Msg> {
            text(format!("{name} · {}pt / {}", s.size, s.weight))
                .size(s.size)
                .font(weight_font(s.weight))
                .color(label)
                .into()
        }))
        .spacing(6);

        // Contrast (WCAG AA = 4.5)
        let checks = [
            ("label", t.label, t.background),
            ("secondaryLabel", t.secondary_label, t.background),
            ("tertiaryLabel", t.tertiary_label, t.background),
            ("accent (as text)", t.accent_text, t.background),
            ("onAccent on accent", t.on_accent, t.accent),
        ];
        let contrast_col =
            Column::with_children(checks.iter().map(|(name, fg, bg)| -> Element<'_, Msg> {
                let r = contrast_ratio(*fg, *bg);
                text(format!(
                    "{name}: {r:.2}:1  {}",
                    if r >= 4.5 { "AA pass" } else { "FAIL" }
                ))
                .size(ty::BODY.size)
                .color(label)
                .into()
            }))
            .spacing(4);

        let section = |title: &'static str| -> Element<'_, Msg> {
            text(title)
                .size(ty::TITLE_3.size)
                .font(weight_font(ty::TITLE_3.weight))
                .color(label)
                .into()
        };

        let content = Column::new()
            .push(header)
            .push(section("Squircle radii"))
            .push(shader(Layer { items }).width(Length::Fill).height(96))
            .push(radii_labels)
            .push(section("Circular arc vs squircle"))
            .push(compare)
            .push(section("Springs"))
            .push(springs)
            .push(bars)
            .push(section(
                "Type scale (default font for now; Inter comes next)",
            ))
            .push(type_col)
            .push(section("Contrast"))
            .push(contrast_col)
            .spacing(20)
            .padding(24);

        let bg = col(t.background);
        container(scrollable(content))
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_: &Theme| container::Style {
                background: Some(Background::Color(bg)),
                ..container::Style::default()
            })
            .into()
    }
}

fn main() -> iced::Result {
    iced::application(Showcase::new, Showcase::update, Showcase::view)
        .title("HALO · design showcase")
        .font(fonts::INTER_REGULAR)
        .font(fonts::INTER_MEDIUM)
        .font(fonts::INTER_SEMIBOLD)
        .font(fonts::INTER_BOLD)
        .default_font(Font {
            family: Family::Name(fonts::FAMILY),
            ..Font::DEFAULT
        })
        .subscription(Showcase::subscription)
        .theme(Showcase::theme)
        .window_size((980.0, 820.0))
        .run()
}
