//! Lucide icon pack (ISC) — monochrome stroke glyphs for Goghle chrome.
//!
//! Icons are embedded as SVG and recolored via iced’s SVG color filter so they
//! track the design system (ink / muted / accent / danger).

use std::time::Duration;

use iced::{
    Color, Element, Fill, Length,
    widget::{Svg, button, container, row, svg, text, tooltip},
};

use crate::{app::Message, ui::style};

/// Logical size of standard toolbar icons.
pub const SIZE_SM: f32 = 14.0;
pub const SIZE_MD: f32 = 17.0;
pub const SIZE_LG: f32 = 20.0;

/// Named Lucide glyphs used across the product.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Icon {
    PanelLeft,
    PanelLeftClose,
    PanelLeftOpen,
    Search,
    Help,
    Star,
    StarFilled,
    Eye,
    EyeOff,
    Folder,
    FolderPlus,
    FolderOpen,
    Images,
    Layers,
    Download,
    Settings,
    Plus,
    Minus,
    ChevronLeft,
    ChevronRight,
    ArrowLeft,
    ArrowRight,
    ZoomIn,
    ZoomOut,
    Maximize,
    Minimize,
    Copy,
    FileText,
    Link,
    ExternalLink,
    Trash,
    Pencil,
    Check,
    X,
    Grid,
    Calendar,
    Image,
    SquareCheck,
    RotateCcw,
    RotateCw,
    Crop,
    Sparkles,
    Undo,
    Sun,
    Contrast,
    Focus,
    Share,
    Sliders,
    Filter,
    House,
    Clock,
    History,
    Album,
    LayoutGrid,
    Ellipsis,
}

impl Icon {
    fn label(self) -> &'static str {
        match self {
            Self::PanelLeftClose => "Hide sidebar",
            Self::PanelLeftOpen => "Show sidebar",
            Self::PanelLeft => "Sidebar",
            Self::Search => "Search",
            Self::Help => "Keyboard shortcuts",
            Self::Star => "Star",
            Self::StarFilled => "Unstar",
            Self::Eye => "Show photo",
            Self::EyeOff => "Hide photo",
            Self::FolderPlus => "Add folders",
            Self::FolderOpen => "Reveal in Finder",
            Self::Folder => "Folder",
            Self::Images => "Library",
            Self::Layers => "Preserve layers",
            Self::Download => "Export",
            Self::Settings => "Settings",
            Self::Plus => "Add",
            Self::Minus => "Remove",
            Self::ChevronLeft => "Previous photo",
            Self::ChevronRight => "Next photo",
            Self::ArrowLeft => "Back to library",
            Self::ArrowRight => "Forward",
            Self::ZoomIn => "Zoom in",
            Self::ZoomOut => "Zoom out",
            Self::Maximize => "Full screen",
            Self::Minimize => "Exit full screen",
            Self::FileText => "Photo details",
            Self::Copy => "Copy",
            Self::Link => "Copy path",
            Self::ExternalLink => "Open externally",
            Self::Trash => "Delete",
            Self::Pencil => "Edit photo",
            Self::Check => "Apply",
            Self::X => "Close",
            Self::Grid => "Grid",
            Self::Calendar => "Timeline",
            Self::Image => "Photo",
            Self::SquareCheck => "Selected",
            Self::RotateCcw => "Rotate left",
            Self::RotateCw => "Rotate right",
            Self::Crop => "Crop square",
            Self::Sparkles => "Auto enhance",
            Self::Undo => "Reset adjustments",
            Self::Sun => "Exposure",
            Self::Contrast => "Contrast",
            Self::Focus => "Fit to window",
            Self::Share => "Share",
            Self::Sliders => "View and filters",
            Self::Filter => "Filter",
            Self::House => "Home",
            Self::Clock => "Recent",
            Self::History => "Revert to original",
            Self::Album => "Add to album",
            Self::LayoutGrid => "Gallery",
            Self::Ellipsis => "More actions",
        }
    }

    fn bytes(self) -> &'static [u8] {
        match self {
            Self::PanelLeft => include_bytes!("../../assets/icons/panel-left.svg"),
            Self::PanelLeftClose => include_bytes!("../../assets/icons/panel-left-close.svg"),
            Self::PanelLeftOpen => include_bytes!("../../assets/icons/panel-left-open.svg"),
            Self::Search => include_bytes!("../../assets/icons/search.svg"),
            Self::Help => include_bytes!("../../assets/icons/circle-help.svg"),
            Self::Star => include_bytes!("../../assets/icons/star.svg"),
            Self::StarFilled => include_bytes!("../../assets/icons/star-filled.svg"),
            Self::Eye => include_bytes!("../../assets/icons/eye.svg"),
            Self::EyeOff => include_bytes!("../../assets/icons/eye-off.svg"),
            Self::Folder => include_bytes!("../../assets/icons/folder.svg"),
            Self::FolderPlus => include_bytes!("../../assets/icons/folder-plus.svg"),
            Self::FolderOpen => include_bytes!("../../assets/icons/folder-open.svg"),
            Self::Images => include_bytes!("../../assets/icons/images.svg"),
            Self::Layers => include_bytes!("../../assets/icons/layers.svg"),
            Self::Download => include_bytes!("../../assets/icons/download.svg"),
            Self::Settings => include_bytes!("../../assets/icons/settings-2.svg"),
            Self::Plus => include_bytes!("../../assets/icons/plus.svg"),
            Self::Minus => include_bytes!("../../assets/icons/minus.svg"),
            Self::ChevronLeft => include_bytes!("../../assets/icons/chevron-left.svg"),
            Self::ChevronRight => include_bytes!("../../assets/icons/chevron-right.svg"),
            Self::ArrowLeft => include_bytes!("../../assets/icons/arrow-left.svg"),
            Self::ArrowRight => include_bytes!("../../assets/icons/arrow-right.svg"),
            Self::ZoomIn => include_bytes!("../../assets/icons/zoom-in.svg"),
            Self::ZoomOut => include_bytes!("../../assets/icons/zoom-out.svg"),
            Self::Maximize => include_bytes!("../../assets/icons/maximize.svg"),
            Self::Minimize => include_bytes!("../../assets/icons/minimize.svg"),
            Self::Copy => include_bytes!("../../assets/icons/copy.svg"),
            Self::FileText => include_bytes!("../../assets/icons/file-text.svg"),
            Self::Link => include_bytes!("../../assets/icons/link.svg"),
            Self::ExternalLink => include_bytes!("../../assets/icons/external-link.svg"),
            Self::Trash => include_bytes!("../../assets/icons/trash-2.svg"),
            Self::Pencil => include_bytes!("../../assets/icons/pencil.svg"),
            Self::Check => include_bytes!("../../assets/icons/check.svg"),
            Self::X => include_bytes!("../../assets/icons/x.svg"),
            Self::Grid => include_bytes!("../../assets/icons/grid-2x2.svg"),
            Self::Calendar => include_bytes!("../../assets/icons/calendar.svg"),
            Self::Image => include_bytes!("../../assets/icons/image.svg"),
            Self::SquareCheck => include_bytes!("../../assets/icons/square-check.svg"),
            Self::RotateCcw => include_bytes!("../../assets/icons/rotate-ccw.svg"),
            Self::RotateCw => include_bytes!("../../assets/icons/rotate-cw.svg"),
            Self::Crop => include_bytes!("../../assets/icons/crop.svg"),
            Self::Sparkles => include_bytes!("../../assets/icons/sparkles.svg"),
            Self::Undo => include_bytes!("../../assets/icons/undo.svg"),
            Self::Sun => include_bytes!("../../assets/icons/sun.svg"),
            Self::Contrast => include_bytes!("../../assets/icons/contrast.svg"),
            Self::Focus => include_bytes!("../../assets/icons/focus.svg"),
            Self::Share => include_bytes!("../../assets/icons/share.svg"),
            Self::Sliders => include_bytes!("../../assets/icons/sliders-horizontal.svg"),
            Self::Filter => include_bytes!("../../assets/icons/filter.svg"),
            Self::House => include_bytes!("../../assets/icons/house.svg"),
            Self::Clock => include_bytes!("../../assets/icons/clock.svg"),
            Self::History => include_bytes!("../../assets/icons/history.svg"),
            Self::Album => include_bytes!("../../assets/icons/album.svg"),
            Self::LayoutGrid => include_bytes!("../../assets/icons/layout-grid.svg"),
            Self::Ellipsis => include_bytes!("../../assets/icons/ellipsis.svg"),
        }
    }

    pub fn handle(self) -> svg::Handle {
        thread_local! {
            static HANDLES: std::cell::RefCell<std::collections::HashMap<Icon, svg::Handle>> =
                std::cell::RefCell::new(std::collections::HashMap::new());
        }
        // Handles hash their payload on construction; views rebuild on every
        // message, so build each glyph handle once and clone the cheap id.
        HANDLES.with(|handles| {
            handles
                .borrow_mut()
                .entry(self)
                .or_insert_with(|| svg::Handle::from_memory(self.bytes()))
                .clone()
        })
    }
}

fn hint<'a>(content: impl Into<Element<'a, Message>>, icon: Icon) -> Element<'a, Message> {
    hint_with_label(content, icon.label())
}

fn hint_with_label<'a>(
    content: impl Into<Element<'a, Message>>,
    label: &'static str,
) -> Element<'a, Message> {
    tooltip(
        content,
        container(text(label).size(style::TYPE_META).color(style::INK))
            .padding([style::SPACE_XS as u16, style::SPACE_SM as u16])
            .style(style::floating_panel),
        tooltip::Position::FollowCursor,
    )
    .gap(8.0)
    .delay(Duration::from_millis(450))
    .into()
}

pub fn tool_button_labeled<'a>(
    icon: Icon,
    label: &'static str,
    message: Message,
) -> Element<'a, Message> {
    hint_with_label(
        button(glyph(icon, SIZE_MD, style::MUTED))
            .padding(style::PAD_CHIP_Y)
            .style(style::tool_button)
            .on_press(message),
        label,
    )
}

pub fn toggle_button_labeled<'a>(
    icon: Icon,
    selected: bool,
    label: &'static str,
    message: Message,
) -> Element<'a, Message> {
    hint_with_label(
        button(glyph(
            icon,
            SIZE_MD,
            if selected {
                style::ACCENT
            } else {
                style::MUTED
            },
        ))
        .padding(style::PAD_CHIP_Y)
        .style(style::toggle_button(selected))
        .on_press(message),
        label,
    )
}

pub fn overlay_button_labeled<'a>(
    icon: Icon,
    label: &'static str,
    message: Message,
) -> Element<'a, Message> {
    hint_with_label(
        button(glyph(icon, SIZE_MD, style::INK))
            .padding(style::PAD_CONTROL_Y)
            .style(style::overlay_button)
            .on_press(message),
        label,
    )
}

pub fn primary_labeled<'a>(
    icon: Icon,
    label: String,
    hint_label: &'static str,
    message: Message,
) -> Element<'a, Message> {
    hint_with_label(
        button(
            row![
                glyph(icon, SIZE_MD, style::INK),
                text(label).size(style::TYPE_BODY).color(style::INK),
            ]
            .spacing(style::SPACE_SM)
            .align_y(iced::Center),
        )
        .padding([style::PAD_CHIP_Y, style::PAD_CONTROL_X])
        .style(style::primary_button)
        .on_press(message),
        hint_label,
    )
}

pub fn secondary_labeled<'a>(
    icon: Icon,
    label: &'static str,
    hint_label: &'static str,
    message: Message,
) -> Element<'a, Message> {
    hint_with_label(
        button(
            row![
                glyph(icon, SIZE_MD, style::INK),
                text(label).size(style::TYPE_BODY).color(style::INK),
            ]
            .spacing(style::SPACE_SM)
            .align_y(iced::Center),
        )
        .padding([style::PAD_CHIP_Y, style::PAD_CONTROL_X])
        .style(style::secondary_button)
        .on_press(message),
        hint_label,
    )
}

/// Colored monochrome SVG glyph.
pub fn glyph(icon: Icon, size: f32, color: Color) -> Svg<'static> {
    svg(icon.handle())
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .style(move |_theme, _status| svg::Style { color: Some(color) })
}

/// Icon-only toolbar / secondary control.
pub fn tool_button<'a>(icon: Icon, message: Message) -> Element<'a, Message> {
    hint(
        button(glyph(icon, SIZE_MD, style::MUTED))
            .padding(style::PAD_CHIP_Y)
            .style(style::tool_button)
            .on_press(message),
        icon,
    )
}

/// Icon-only control that reflects a selected / active state.
pub fn toggle_button<'a>(icon: Icon, selected: bool, message: Message) -> Element<'a, Message> {
    let color = if selected {
        style::ACCENT
    } else {
        style::MUTED
    };
    hint(
        button(glyph(icon, SIZE_MD, color))
            .padding(style::PAD_CHIP_Y)
            .style(style::toggle_button(selected))
            .on_press(message),
        icon,
    )
}

/// Primary filled icon button (e.g. export).
pub fn primary_button<'a>(icon: Icon, message: Message) -> Element<'a, Message> {
    hint(
        button(glyph(icon, SIZE_MD, style::INK))
            .padding([style::PAD_CHIP_Y, style::PAD_CONTROL_X])
            .style(style::primary_button)
            .on_press(message),
        icon,
    )
}

/// Secondary filled icon button.
pub fn secondary_button<'a>(icon: Icon, message: Message) -> Element<'a, Message> {
    hint(
        button(glyph(icon, SIZE_MD, style::INK))
            .padding([style::PAD_CHIP_Y, style::PAD_CONTROL_X])
            .style(style::secondary_button)
            .on_press(message),
        icon,
    )
}

/// Overlay control for the dark viewer stage.
pub fn overlay_button<'a>(icon: Icon, message: Message) -> Element<'a, Message> {
    hint(
        button(glyph(icon, SIZE_MD, style::INK))
            .padding(style::PAD_CONTROL_Y)
            .style(style::overlay_button)
            .on_press(message),
        icon,
    )
}

pub fn overlay_button_maybe<'a>(icon: Icon, message: Option<Message>) -> Element<'a, Message> {
    hint(
        button(glyph(icon, SIZE_MD, style::INK))
            .padding(style::PAD_CONTROL_Y)
            .style(style::overlay_button)
            .on_press_maybe(message),
        icon,
    )
}

pub fn overlay_primary<'a>(icon: Icon, message: Message) -> Element<'a, Message> {
    hint(
        button(glyph(icon, SIZE_MD, style::INK))
            .padding([style::PAD_CONTROL_Y, style::PAD_CONTROL_X])
            .style(style::overlay_primary)
            .on_press(message),
        icon,
    )
}

pub fn overlay_toggle<'a>(icon: Icon, selected: bool, message: Message) -> Element<'a, Message> {
    hint(
        button(glyph(
            icon,
            SIZE_MD,
            if selected { style::ACCENT } else { style::INK },
        ))
        .padding(style::PAD_CONTROL_Y)
        .style(style::toggle_button(selected))
        .on_press(message),
        icon,
    )
}

/// Sidebar nav row: icon + short label.
pub fn nav_row<'a>(
    icon: Icon,
    label: &'static str,
    selected: bool,
    message: Message,
) -> Element<'a, Message> {
    let color = if selected { style::INK } else { style::MUTED };
    button(
        row![
            glyph(icon, SIZE_MD, color),
            text(label).size(style::TYPE_BODY).color(color),
        ]
        .spacing(style::SPACE_SM)
        .align_y(iced::Center),
    )
    .width(Fill)
    .padding([style::PAD_CONTROL_Y, style::PAD_CONTROL_X])
    .style(style::source_button(selected))
    .on_press(message)
    .into()
}

/// Context menu row: leading icon + label.
pub fn menu_row<'a>(icon: Icon, label: &'static str, message: Message) -> Element<'a, Message> {
    button(
        row![
            glyph(icon, SIZE_SM, style::MUTED),
            text(label).size(style::TYPE_BODY).color(style::INK),
        ]
        .spacing(style::SPACE_MD)
        .align_y(iced::Center),
    )
    .width(Fill)
    .padding([style::PAD_CONTROL_Y, style::PAD_CONTROL_X])
    .style(style::menu_item)
    .on_press(message)
    .into()
}

/// Compact section label with optional leading icon (sidebar headers).
pub fn section_label<'a>(icon: Icon, label: &'static str) -> Element<'a, Message> {
    container(
        row![
            glyph(icon, SIZE_SM, style::TERTIARY),
            text(label)
                .size(style::TYPE_META)
                .color(style::MUTED)
                .font(style::WORDMARK_FONT),
        ]
        .spacing(style::SPACE_SM)
        .align_y(iced::Center),
    )
    .padding(iced::Padding {
        top: style::SPACE_SM as f32,
        right: style::SPACE_SM as f32,
        bottom: style::SPACE_XS as f32,
        left: style::SPACE_SM as f32,
    })
    .into()
}
