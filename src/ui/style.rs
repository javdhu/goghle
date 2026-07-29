//! Goghle visual system: a warm, dim gallery where photographs own the canvas.
//!
//! Design principles (Picasa spirit, macOS manners):
//! - **Photos first** — chrome floats over the grid as translucent glass and
//!   gradient scrims; nothing is docked that can hover instead
//! - **Warmth** — umber darks and honey/gold accents instead of neutral
//!   greys and SaaS violet; favorites literally get gold stars
//! - **Depth** — soft shadows and translucency create hierarchy; hairline
//!   borders are reserved for true separators
//!
//! Controls aim for ~28–32pt minimum hit targets and continuous corner radii.

use iced::{
    Background, Border, Color, Font, Gradient, Shadow, Theme, Vector,
    border::Radius,
    color,
    font::{Family, Weight},
    gradient::Linear,
    theme::{Palette, palette::Extended},
    widget::{button, container, text_input},
};

// ── Palette ──────────────────────────────────────────────────────────────────

/// Honey amber — selection, focus, and primary actions.
pub const ACCENT: Color = color!(0xe8a33d);

/// Gold used exclusively for stars / favorites.
pub const STAR_GOLD: Color = color!(0xf7c948);

/// Pure warm black for the stage / deepest chrome.
pub const VOID: Color = color!(0x0b0908);

/// App canvas behind the photo grid — warm, not neutral.
pub const PAPER: Color = color!(0x151110);

/// Raised surface (sidebar, shelves, docks).
pub const SURFACE: Color = color!(0x201a16);

/// Elevated / hover wash.
pub const SURFACE_HOVER: Color = color!(0x2b231d);

/// Active control fill (toggle on, list selection).
pub const SURFACE_ACTIVE: Color = color!(0x372c23);

/// Hairline separators (used sparingly; shadows carry most depth now).
pub const LINE: Color = color!(0x3d332a);

/// Primary label.
pub const INK: Color = color!(0xf9f4ec);

/// Secondary / meta label.
pub const MUTED: Color = color!(0xb3a695);

/// Tertiary / placeholder.
pub const TERTIARY: Color = color!(0x77695a);

/// Destructive.
pub const DANGER: Color = color!(0xff5f52);

pub const STAGE: Color = VOID;
pub const TILE_PLACEHOLDER: Color = color!(0x241d18);
pub const ACCENT_WASH: Color = Color { a: 0.16, ..ACCENT };

/// Label color on amber fills (accent is light, so ink must be dark).
pub const ON_ACCENT: Color = color!(0x2b1c09);

// ── Type scale (macOS-adjacent points) ───────────────────────────────────────

pub const TYPE_WORDMARK: f32 = 17.0;
pub const TYPE_TITLE: f32 = 22.0;
pub const TYPE_HEADLINE: f32 = 16.0;
pub const TYPE_BODY: f32 = 13.0;
pub const TYPE_CALLOUT: f32 = 12.0;
pub const TYPE_META: f32 = 12.0;
pub const TYPE_EYEBROW: f32 = 11.0;

// ── Spacing (8pt grid) ───────────────────────────────────────────────────────

pub const SPACE_XS: u32 = 4;
pub const SPACE_SM: u32 = 8;
pub const SPACE_MD: u32 = 12;
pub const SPACE_LG: u32 = 16;
pub const SPACE_XL: u32 = 20;
pub const SPACE_XXL: u32 = 24;

/// Comfortable control padding: vertical ≈ 6–8, horizontal ≈ 10–14.
pub const PAD_CONTROL_Y: u16 = 7;
pub const PAD_CONTROL_X: u16 = 12;
pub const PAD_CHIP_Y: u16 = 6;
pub const PAD_CHIP_X: u16 = 10;

// ── Radii (continuous, HIG-friendly) ─────────────────────────────────────────

pub const RADIUS_CONTROL: f32 = 10.0;
pub const RADIUS_TILE: f32 = 8.0;
pub const RADIUS_SHEET: f32 = 16.0;
pub const RADIUS_PILL: f32 = 12.0;
pub const RADIUS_SHELF: f32 = 20.0;

pub const WORDMARK_FONT: Font = Font {
    family: Family::SansSerif,
    weight: Weight::Semibold,
    ..Font::DEFAULT
};

pub fn theme() -> Theme {
    Theme::custom_with_fn(
        "Goghle".to_owned(),
        Palette {
            background: PAPER,
            text: INK,
            primary: ACCENT,
            success: color!(0x57c26a),
            warning: color!(0xffd60a),
            danger: DANGER,
        },
        Extended::generate,
    )
}

// ── Depth helpers ────────────────────────────────────────────────────────────

/// Soft ambient shadow for floating glass (panels, shelves, menus).
pub fn soft_shadow() -> Shadow {
    Shadow {
        color: Color {
            a: 0.45,
            ..Color::BLACK
        },
        offset: Vector::new(0.0, 10.0),
        blur_radius: 30.0,
    }
}

/// Tighter shadow for small floating elements (pills, menus, popped tiles).
pub fn crisp_shadow() -> Shadow {
    Shadow {
        color: Color {
            a: 0.38,
            ..Color::BLACK
        },
        offset: Vector::new(0.0, 5.0),
        blur_radius: 14.0,
    }
}

fn vertical_gradient(top: Color, bottom: Color) -> Background {
    Background::Gradient(Gradient::Linear(
        Linear::new(std::f32::consts::PI)
            .add_stop(0.0, top)
            .add_stop(1.0, bottom),
    ))
}

// ── Surfaces ─────────────────────────────────────────────────────────────────

/// Floating toolbar veil: photos scroll beneath and dissolve into chrome.
/// The veil stays near-solid through the title zone, then falls away.
pub fn toolbar(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Gradient(Gradient::Linear(
            Linear::new(std::f32::consts::PI)
                .add_stop(0.0, Color { a: 0.98, ..PAPER })
                .add_stop(0.62, Color { a: 0.9, ..PAPER })
                .add_stop(1.0, Color { a: 0.0, ..PAPER }),
        ))),
        text_color: Some(INK),
        ..container::Style::default()
    }
}

/// Filter / secondary chrome under the title bar.
pub fn filter_bar(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(SURFACE)),
        text_color: Some(INK),
        ..container::Style::default()
    }
}

/// Sidebar glass — slightly translucent so desktop light breathes through
/// the transparent, blurred window.
pub fn sidebar(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color { a: 0.88, ..SURFACE })),
        text_color: Some(INK),
        ..container::Style::default()
    }
}

/// Opaque canvas behind the photo grid.
pub fn canvas(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(PAPER)),
        text_color: Some(INK),
        ..container::Style::default()
    }
}

/// Canvas with a whisper of the visible photos' average color blended in —
/// the room takes on the light of what hangs in it.
pub fn canvas_tinted(ambient: Color) -> impl Fn(&Theme) -> container::Style {
    let blend = 0.08;
    let mixed = Color::from_rgb(
        PAPER.r + (ambient.r - PAPER.r) * blend,
        PAPER.g + (ambient.g - PAPER.g) * blend,
        PAPER.b + (ambient.b - PAPER.b) * blend,
    );
    move |_theme| container::Style {
        background: Some(Background::Color(mixed)),
        text_color: Some(INK),
        ..container::Style::default()
    }
}

/// Transient scan/status pill floating over the canvas.
pub fn scan_pill(error: bool) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        text_color: Some(if error { color!(0xffd1ce) } else { MUTED }),
        background: Some(Background::Color(Color {
            a: 0.95,
            ..if error { color!(0x3a1512) } else { SURFACE }
        })),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: Radius::from(999.0),
        },
        shadow: crisp_shadow(),
        ..container::Style::default()
    }
}

/// Floating selection shelf (the Picasa tray, reborn).
pub fn shelf(_theme: &Theme) -> container::Style {
    container::Style {
        text_color: Some(INK),
        background: Some(Background::Color(Color { a: 0.95, ..SURFACE })),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: Radius::from(RADIUS_SHELF),
        },
        shadow: soft_shadow(),
        ..container::Style::default()
    }
}

/// Dimmed full-window scrim behind modal sheets.
pub fn modal_scrim(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color {
            a: 0.55,
            ..Color::BLACK
        })),
        ..container::Style::default()
    }
}

/// Centered sheet card (help, confirmations).
pub fn sheet(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(color!(0x241d18))),
        text_color: Some(INK),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: Radius::from(RADIUS_SHEET),
        },
        shadow: soft_shadow(),
        ..container::Style::default()
    }
}

/// @deprecated alias — prefer [`sheet`].
pub fn help_overlay(theme: &Theme) -> container::Style {
    sheet(theme)
}

pub fn thumb_tile(selected: bool) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(TILE_PLACEHOLDER)),
        border: Border {
            color: if selected { ACCENT } else { Color::TRANSPARENT },
            width: if selected { 2.0 } else { 0.0 },
            radius: Radius::from(RADIUS_TILE),
        },
        ..container::Style::default()
    }
}

/// Hovered / focused tile: lifted with a shadow instead of an outline.
pub fn thumb_tile_lifted(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(TILE_PLACEHOLDER)),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: Radius::from(RADIUS_TILE),
        },
        shadow: crisp_shadow(),
        ..container::Style::default()
    }
}

/// Tiny dark disc behind the gold star badge on tiles.
pub fn star_badge(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color { a: 0.55, ..VOID })),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: Radius::from(999.0),
        },
        ..container::Style::default()
    }
}

/// Floating library controls and viewer inspectors — glass with a shadow.
pub fn floating_panel(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color { a: 0.95, ..SURFACE })),
        text_color: Some(INK),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: Radius::from(RADIUS_SHEET),
        },
        shadow: soft_shadow(),
        ..container::Style::default()
    }
}

pub fn focus_ring(focused: bool) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        border: Border {
            color: if focused { ACCENT } else { Color::TRANSPARENT },
            width: if focused { 2.0 } else { 0.0 },
            radius: Radius::from(RADIUS_PILL + 2.0),
        },
        ..container::Style::default()
    }
}

pub fn tile_footer(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(vertical_gradient(
            Color { a: 0.0, ..VOID },
            Color { a: 0.82, ..VOID },
        )),
        text_color: Some(INK),
        ..container::Style::default()
    }
}

// ── Buttons ──────────────────────────────────────────────────────────────────

/// Quiet toolbar / secondary control (no chrome until hover).
pub fn tool_button(_theme: &Theme, status: button::Status) -> button::Style {
    let base = button::Style {
        background: None,
        text_color: MUTED,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: Radius::from(RADIUS_CONTROL),
        },
        ..button::Style::default()
    };

    match status {
        button::Status::Hovered => button::Style {
            background: Some(Background::Color(SURFACE_HOVER)),
            text_color: INK,
            ..base
        },
        button::Status::Pressed => button::Style {
            background: Some(Background::Color(SURFACE_ACTIVE)),
            text_color: INK,
            ..base
        },
        button::Status::Disabled => button::Style {
            text_color: Color {
                a: 0.35,
                ..base.text_color
            },
            ..base
        },
        button::Status::Active => base,
    }
}

/// Filter / chip toggle — filled when selected.
pub fn toggle_button(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        if selected {
            let base = button::Style {
                background: Some(Background::Color(SURFACE_ACTIVE)),
                text_color: INK,
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: Radius::from(RADIUS_PILL),
                },
                ..button::Style::default()
            };
            match status {
                button::Status::Hovered | button::Status::Pressed => button::Style {
                    background: Some(Background::Color(color!(0x453728))),
                    ..base
                },
                button::Status::Disabled => button::Style {
                    text_color: Color {
                        a: 0.45,
                        ..base.text_color
                    },
                    ..base
                },
                button::Status::Active => base,
            }
        } else {
            tool_button(_theme, status)
        }
    }
}

/// Prominent CTA — honey fill, dark label.
pub fn primary_button(_theme: &Theme, status: button::Status) -> button::Style {
    let base = button::Style {
        background: Some(Background::Color(ACCENT)),
        text_color: ON_ACCENT,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: Radius::from(RADIUS_CONTROL),
        },
        shadow: Shadow {
            color: Color { a: 0.35, ..ACCENT },
            offset: Vector::new(0.0, 3.0),
            blur_radius: 10.0,
        },
        ..button::Style::default()
    };

    match status {
        button::Status::Hovered | button::Status::Pressed => button::Style {
            background: Some(Background::Color(color!(0xf7bb5a))),
            ..base
        },
        button::Status::Disabled => button::Style {
            background: Some(Background::Color(Color { a: 0.22, ..ACCENT })),
            text_color: Color { a: 0.5, ..INK },
            shadow: Shadow::default(),
            ..base
        },
        button::Status::Active => base,
    }
}

/// Secondary filled control.
pub fn secondary_button(_theme: &Theme, status: button::Status) -> button::Style {
    let base = button::Style {
        background: Some(Background::Color(SURFACE_ACTIVE)),
        text_color: INK,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: Radius::from(RADIUS_CONTROL),
        },
        ..button::Style::default()
    };

    match status {
        button::Status::Hovered | button::Status::Pressed => button::Style {
            background: Some(Background::Color(color!(0x453728))),
            ..base
        },
        button::Status::Disabled => button::Style {
            text_color: Color {
                a: 0.4,
                ..base.text_color
            },
            ..base
        },
        button::Status::Active => base,
    }
}

/// Destructive text-style control.
pub fn destructive_button(_theme: &Theme, status: button::Status) -> button::Style {
    let base = button::Style {
        background: None,
        text_color: DANGER,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: Radius::from(RADIUS_CONTROL),
        },
        ..button::Style::default()
    };
    match status {
        button::Status::Hovered | button::Status::Pressed => button::Style {
            background: Some(Background::Color(Color { a: 0.14, ..DANGER })),
            ..base
        },
        button::Status::Disabled => button::Style {
            text_color: Color {
                a: 0.35,
                ..base.text_color
            },
            ..base
        },
        button::Status::Active => base,
    }
}

/// Destructive confirmation action with an explicit filled treatment.
pub fn danger_button(_theme: &Theme, status: button::Status) -> button::Style {
    let base = button::Style {
        background: Some(Background::Color(DANGER)),
        text_color: INK,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: Radius::from(RADIUS_CONTROL),
        },
        ..button::Style::default()
    };
    match status {
        button::Status::Hovered | button::Status::Pressed => button::Style {
            background: Some(Background::Color(color!(0xff7f74))),
            ..base
        },
        button::Status::Disabled => button::Style {
            background: Some(Background::Color(Color { a: 0.35, ..DANGER })),
            ..base
        },
        button::Status::Active => base,
    }
}

/// Glass control for the dark viewer stage and tile overlays.
pub fn overlay_button(_theme: &Theme, status: button::Status) -> button::Style {
    let base = button::Style {
        background: Some(Background::Color(Color {
            a: 0.40,
            ..Color::BLACK
        })),
        text_color: INK,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: Radius::from(RADIUS_CONTROL),
        },
        ..button::Style::default()
    };

    match status {
        button::Status::Hovered | button::Status::Pressed => button::Style {
            background: Some(Background::Color(Color {
                a: 0.66,
                ..Color::BLACK
            })),
            text_color: ACCENT,
            ..base
        },
        button::Status::Disabled => button::Style {
            text_color: Color {
                a: 0.35,
                ..base.text_color
            },
            ..base
        },
        button::Status::Active => base,
    }
}

pub fn overlay_primary(_theme: &Theme, status: button::Status) -> button::Style {
    primary_button(_theme, status)
}

/// Sidebar list row — filled selection, no outline rail.
pub fn source_button(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let mut style = button::Style {
            background: None,
            text_color: if selected { INK } else { MUTED },
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: Radius::from(RADIUS_CONTROL),
            },
            ..button::Style::default()
        };

        if selected {
            style.background = Some(Background::Color(ACCENT_WASH));
            style.text_color = INK;
        } else if matches!(status, button::Status::Hovered | button::Status::Pressed) {
            style.background = Some(Background::Color(SURFACE_HOVER));
            style.text_color = INK;
        }

        style
    }
}

pub fn stage(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(STAGE)),
        text_color: Some(INK),
        ..container::Style::default()
    }
}

/// Floating glass dock in the viewer — shadowed, borderless.
pub fn viewer_dock(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color { a: 0.72, ..SURFACE })),
        text_color: Some(INK),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: Radius::from(RADIUS_SHEET),
        },
        shadow: crisp_shadow(),
        ..container::Style::default()
    }
}

/// Full-width scrim that melts viewer chrome into the stage (top edge).
pub fn viewer_scrim_top(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(vertical_gradient(
            Color { a: 0.62, ..VOID },
            Color { a: 0.0, ..VOID },
        )),
        ..container::Style::default()
    }
}

/// Full-width scrim that melts viewer chrome into the stage (bottom edge).
pub fn viewer_scrim_bottom(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(vertical_gradient(
            Color { a: 0.0, ..VOID },
            Color { a: 0.62, ..VOID },
        )),
        ..container::Style::default()
    }
}

/// Search field chrome — subtle inset surface.
pub fn search_input(_theme: &Theme, status: text_input::Status) -> text_input::Style {
    let base = text_input::Style {
        background: Background::Color(Color {
            a: 0.9,
            ..SURFACE_ACTIVE
        }),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: Radius::from(RADIUS_PILL),
        },
        icon: MUTED,
        placeholder: TERTIARY,
        value: INK,
        selection: Color { a: 0.35, ..ACCENT },
    };
    match status {
        text_input::Status::Focused { .. } | text_input::Status::Hovered => text_input::Style {
            border: Border {
                color: Color { a: 0.45, ..ACCENT },
                width: 1.0,
                radius: Radius::from(RADIUS_PILL),
            },
            ..base
        },
        text_input::Status::Disabled => text_input::Style {
            value: TERTIARY,
            ..base
        },
        text_input::Status::Active => base,
    }
}

/// Compact field used in sidebar album editor.
pub fn field_input(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let mut style = search_input(theme, status);
    style.border.radius = Radius::from(RADIUS_CONTROL);
    style
}

/// Floating context menu panel.
pub fn context_menu(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color {
            a: 0.96,
            ..color!(0x241d18)
        })),
        text_color: Some(INK),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: Radius::from(RADIUS_CONTROL + 2.0),
        },
        shadow: soft_shadow(),
        ..container::Style::default()
    }
}

/// Single row inside a context menu.
pub fn menu_item(_theme: &Theme, status: button::Status) -> button::Style {
    let base = button::Style {
        background: None,
        text_color: INK,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: Radius::from(RADIUS_CONTROL - 1.0),
        },
        ..button::Style::default()
    };
    match status {
        button::Status::Hovered | button::Status::Pressed => button::Style {
            background: Some(Background::Color(SURFACE_ACTIVE)),
            ..base
        },
        button::Status::Disabled => button::Style {
            text_color: TERTIARY,
            ..base
        },
        button::Status::Active => base,
    }
}

/// Destructive menu row (e.g. Hide).
pub fn menu_item_destructive(_theme: &Theme, status: button::Status) -> button::Style {
    let base = button::Style {
        background: None,
        text_color: DANGER,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: Radius::from(RADIUS_CONTROL - 1.0),
        },
        ..button::Style::default()
    };
    match status {
        button::Status::Hovered | button::Status::Pressed => button::Style {
            background: Some(Background::Color(Color { a: 0.14, ..DANGER })),
            ..base
        },
        button::Status::Disabled => button::Style {
            text_color: Color {
                a: 0.4,
                ..base.text_color
            },
            ..base
        },
        button::Status::Active => base,
    }
}
