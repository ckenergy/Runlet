use crate::model::LogLevel;
use iced::widget::{button, container, scrollable, text_input};
use iced::{Background, Border, Color, Shadow, Theme, Vector};

// JetBrains / Android Studio New UI Dark Palette
pub const BG_WINDOW: Color = Color::from_rgb(0.118, 0.122, 0.133); // #1E1F22
pub const BG_TOOLBAR: Color = Color::from_rgb(0.169, 0.176, 0.188); // #2B2D30
pub const BG_SURFACE: Color = Color::from_rgb(0.145, 0.153, 0.165); // #25272A
pub const BG_POPUP: Color = Color::from_rgb(0.196, 0.204, 0.220); // #323438
pub const BG_HOVER: Color = Color::from_rgb(0.243, 0.255, 0.275); // #3E4146
pub const BG_CONSOLE: Color = Color::from_rgb(0.098, 0.102, 0.114); // #191A1D
pub const BORDER: Color = Color::from_rgb(0.247, 0.255, 0.275); // #3F4146
pub const BORDER_SUBTLE: Color = Color::from_rgb(0.200, 0.208, 0.224); // #333539

pub const ACCENT_BLUE: Color = Color::from_rgb(0.208, 0.455, 0.941); // #3574F0 (JetBrains selection blue)
pub const ACCENT_BLUE_HOVER: Color = Color::from_rgb(0.259, 0.502, 0.961);
pub const RUN_GREEN: Color = Color::from_rgb(0.349, 0.659, 0.412); // #59A869
pub const RUN_GREEN_BG: Color = Color::from_rgb(0.149, 0.263, 0.184);
pub const STOP_RED: Color = Color::from_rgb(0.859, 0.345, 0.376); // #DB5860
pub const STOP_RED_BG: Color = Color::from_rgb(0.310, 0.153, 0.169);
pub const WARN_AMBER: Color = Color::from_rgb(0.902, 0.729, 0.341); // #E6BA57
pub const FLUTTER_CYAN: Color = Color::from_rgb(0.251, 0.725, 0.969); // #40B9F7
pub const ANDROID_GREEN: Color = Color::from_rgb(0.239, 0.863, 0.518); // #3DDC84

pub const TEXT_PRIMARY: Color = Color::from_rgb(0.827, 0.839, 0.863); // #D3D6DC
pub const TEXT_SECONDARY: Color = Color::from_rgb(0.576, 0.596, 0.635); // #9398A2
pub const TEXT_MUTED: Color = Color::from_rgb(0.424, 0.443, 0.478); // #6C717A
pub const TEXT_WHITE: Color = Color::WHITE;

pub fn app_theme() -> Theme {
    Theme::custom(
        "Runlet Dark".to_string(),
        iced::theme::Palette {
            background: BG_WINDOW,
            text: TEXT_PRIMARY,
            primary: ACCENT_BLUE,
            success: RUN_GREEN,
            danger: STOP_RED,
        },
    )
}

pub fn log_level_color(level: LogLevel) -> Color {
    match level {
        LogLevel::Verbose => TEXT_MUTED,
        LogLevel::Debug => Color::from_rgb(0.451, 0.678, 0.941),
        LogLevel::Info => TEXT_PRIMARY,
        LogLevel::Warn => WARN_AMBER,
        LogLevel::Error => STOP_RED,
        LogLevel::System => FLUTTER_CYAN,
    }
}

pub fn toolbar_container(_: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BG_TOOLBAR)),
        border: Border {
            color: BORDER_SUBTLE,
            width: 1.0,
            radius: 0.0.into(),
        },
        ..Default::default()
    }
}

pub fn surface_container(_: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BG_SURFACE)),
        border: Border {
            color: BORDER_SUBTLE,
            width: 1.0,
            radius: 6.0.into(),
        },
        ..Default::default()
    }
}

pub fn console_container(_: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BG_CONSOLE)),
        ..Default::default()
    }
}

pub fn popup_card(_: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BG_POPUP)),
        border: Border {
            color: BORDER,
            width: 1.0,
            radius: 10.0.into(),
        },
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, 0.55),
            offset: Vector::new(0.0, 6.0),
            blur_radius: 18.0,
        },
        ..Default::default()
    }
}

pub fn modal_backdrop(_: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.55))),
        ..Default::default()
    }
}

pub fn status_bar_container(_: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BG_TOOLBAR)),
        border: Border {
            color: BORDER_SUBTLE,
            width: 1.0,
            radius: 0.0.into(),
        },
        ..Default::default()
    }
}

pub fn badge_container(bg: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(bg)),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 4.0.into(),
        },
        ..Default::default()
    }
}

pub fn selector_pill_button(_: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered | button::Status::Pressed => BG_HOVER,
        _ => Color::from_rgb(0.212, 0.220, 0.235),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: TEXT_PRIMARY,
        border: Border {
            color: BORDER,
            width: 1.0,
            radius: 6.0.into(),
        },
        ..Default::default()
    }
}

pub fn ghost_button(_: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered => Some(Background::Color(BG_HOVER)),
        button::Status::Pressed => Some(Background::Color(BORDER)),
        _ => None,
    };
    button::Style {
        background: bg,
        text_color: TEXT_PRIMARY,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 6.0.into(),
        },
        ..Default::default()
    }
}

pub fn menu_row_button(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let (bg, text_color) = if selected {
            (Some(Background::Color(ACCENT_BLUE)), TEXT_WHITE)
        } else {
            match status {
                button::Status::Hovered | button::Status::Pressed => {
                    (Some(Background::Color(ACCENT_BLUE)), TEXT_WHITE)
                }
                _ => (None, TEXT_PRIMARY),
            }
        };
        button::Style {
            background: bg,
            text_color,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 6.0.into(),
            },
            ..Default::default()
        }
    }
}

pub fn primary_blue_button(_: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered => ACCENT_BLUE_HOVER,
        button::Status::Pressed => ACCENT_BLUE,
        button::Status::Disabled => BG_HOVER,
        _ => ACCENT_BLUE,
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: TEXT_WHITE,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 6.0.into(),
        },
        ..Default::default()
    }
}

pub fn run_action_button(_: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered => Color::from_rgb(0.192, 0.345, 0.235),
        button::Status::Pressed => Color::from_rgb(0.141, 0.251, 0.173),
        button::Status::Disabled => BG_SURFACE,
        _ => RUN_GREEN_BG,
    };
    let tc = match status {
        button::Status::Disabled => TEXT_MUTED,
        _ => RUN_GREEN,
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: tc,
        border: Border {
            color: if matches!(status, button::Status::Disabled) {
                BORDER_SUBTLE
            } else {
                Color::from_rgba(0.349, 0.659, 0.412, 0.45)
            },
            width: 1.0,
            radius: 6.0.into(),
        },
        ..Default::default()
    }
}

pub fn stop_action_button(_: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered => Color::from_rgb(0.412, 0.192, 0.212),
        button::Status::Disabled => BG_SURFACE,
        _ => STOP_RED_BG,
    };
    let tc = match status {
        button::Status::Disabled => TEXT_MUTED,
        _ => STOP_RED,
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: tc,
        border: Border {
            color: if matches!(status, button::Status::Disabled) {
                BORDER_SUBTLE
            } else {
                Color::from_rgba(0.859, 0.345, 0.376, 0.45)
            },
            width: 1.0,
            radius: 6.0.into(),
        },
        ..Default::default()
    }
}

pub fn reload_action_button(_: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered => Color::from_rgb(0.322, 0.271, 0.149),
        button::Status::Disabled => BG_SURFACE,
        _ => Color::from_rgb(0.243, 0.208, 0.125),
    };
    let tc = match status {
        button::Status::Disabled => TEXT_MUTED,
        _ => WARN_AMBER,
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: tc,
        border: Border {
            color: if matches!(status, button::Status::Disabled) {
                BORDER_SUBTLE
            } else {
                Color::from_rgba(0.902, 0.729, 0.341, 0.4)
            },
            width: 1.0,
            radius: 6.0.into(),
        },
        ..Default::default()
    }
}

pub fn tab_button(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = if active {
            BG_CONSOLE
        } else {
            match status {
                button::Status::Hovered => BG_HOVER,
                _ => BG_TOOLBAR,
            }
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: if active { TEXT_WHITE } else { TEXT_SECONDARY },
            border: Border {
                color: if active { ACCENT_BLUE } else { BORDER_SUBTLE },
                width: if active { 1.5 } else { 1.0 },
                radius: 6.0.into(),
            },
            ..Default::default()
        }
    }
}

pub fn filter_chip_button(active: bool, accent: Color) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = if active {
            Color::from_rgba(accent.r, accent.g, accent.b, 0.22)
        } else if matches!(status, button::Status::Hovered) {
            BG_HOVER
        } else {
            BG_SURFACE
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: if active { accent } else { TEXT_MUTED },
            border: Border {
                color: if active {
                    Color::from_rgba(accent.r, accent.g, accent.b, 0.55)
                } else {
                    BORDER_SUBTLE
                },
                width: 1.0,
                radius: 5.0.into(),
            },
            ..Default::default()
        }
    }
}

pub fn dark_text_input(_: &Theme, status: text_input::Status) -> text_input::Style {
    let border_color = match status {
        text_input::Status::Focused => ACCENT_BLUE,
        text_input::Status::Hovered => BORDER,
        _ => BORDER_SUBTLE,
    };
    text_input::Style {
        background: Background::Color(BG_CONSOLE),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 6.0.into(),
        },
        icon: TEXT_SECONDARY,
        placeholder: TEXT_MUTED,
        value: TEXT_PRIMARY,
        selection: ACCENT_BLUE,
    }
}

pub fn dark_scrollable(_: &Theme, status: scrollable::Status) -> scrollable::Style {
    let scroller_color = match status {
        scrollable::Status::Hovered { .. } | scrollable::Status::Dragged { .. } => {
            Color::from_rgba(0.65, 0.68, 0.74, 0.55)
        }
        _ => Color::from_rgba(0.5, 0.53, 0.58, 0.3),
    };
    let rail = scrollable::Rail {
        background: Some(Background::Color(Color::TRANSPARENT)),
        border: Border::default(),
        scroller: scrollable::Scroller {
            color: scroller_color,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 4.0.into(),
            },
        },
    };
    scrollable::Style {
        container: container::Style::default(),
        vertical_rail: rail,
        horizontal_rail: rail,
        gap: None,
    }
}
