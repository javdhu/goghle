use iced::{
    Background, Center, Color, Element, Fill, Length, Padding, Rectangle, Size, Vector,
    widget::{Space, column, container, float, mouse_area, row, slider, stack, text, text_input},
};

use crate::{
    app::{ExportSource, Message},
    catalog::{AlbumId, PhotoRecord},
    edits::EditRecipe,
    library_model::photo_date,
    ui::{
        icons::{self, Icon},
        motion::Frame,
        style,
    },
};

use iced::widget::{image, image::Allocation};

pub struct ViewerProps<'a> {
    pub record: Option<&'a PhotoRecord>,
    pub allocation: Option<&'a Allocation>,
    pub image_opacity: f32,
    pub failed: bool,
    pub zoom: f32,
    pub pan: Vector,
    /// Available stage size (window minus chrome) for below-fit zoom.
    pub stage_size: Size,
    pub index: usize,
    pub total: usize,
    pub fullscreen: bool,
    pub in_tray: bool,
    pub album_target_name: Option<&'a str>,
    pub selected_album: Option<AlbumId>,
    pub caption_draft: &'a str,
    pub inspector_open: bool,
    pub window_width: f32,
    pub edit_mode: bool,
    pub edit_recipe: &'a EditRecipe,
    pub edit_is_draft: bool,
    pub chrome_visible: bool,
    pub help_visible: bool,
    /// True while the grid→viewer zoom (either direction) is interpolating.
    pub transitional: bool,
    /// Grid tile the photo flies from / returns to, in window coordinates.
    pub transition_rect: Option<Rectangle>,
    pub motion: Frame,
}

pub fn view<'a>(props: ViewerProps<'a>) -> Element<'a, Message> {
    if props.transitional {
        return transition_stage(&props);
    }
    let stage_content: Element<'_, Message> = match (props.record, props.allocation) {
        (Some(_), Some(allocation)) => stage_image(
            allocation,
            props.zoom,
            props.pan,
            props.stage_size,
            props.image_opacity * props.motion.content_opacity().max(0.15),
        ),
        (Some(_), None) if props.failed => text("Can’t display")
            .size(style::TYPE_BODY)
            .color(style::MUTED)
            .into(),
        (Some(_), None) => column![
            icons::glyph(Icon::Image, 40.0, style::MUTED),
            text("Loading").size(style::TYPE_META).color(style::MUTED),
        ]
        .spacing(style::SPACE_SM)
        .align_x(iced::Center)
        .into(),
        (None, _) => text("—").size(style::TYPE_BODY).color(style::MUTED).into(),
    };

    let panel_width = inspector_width(props.window_width);
    let right_inset = if props.edit_mode || props.inspector_open {
        panel_width + 32.0
    } else {
        24.0
    };
    let foreground = container(stage_content)
        .width(Fill)
        .height(Fill)
        .padding(Padding {
            top: 24.0,
            right: right_inset,
            bottom: 24.0,
            left: 24.0,
        })
        .center(Fill);

    // A pure-black, color-critical canvas keeps the photograph authoritative.
    let stage_visual: Element<'_, Message> = foreground.into();

    let stage: Element<'_, Message> =
        mouse_area(container(stage_visual).center(Fill).style(style::stage))
            .on_scroll(Message::ViewerWheel)
            .on_press(Message::ViewerDragStart)
            .on_move(Message::ViewerDragTo)
            .on_release(Message::ViewerDragEnd)
            .on_right_press(Message::ViewerRightClick)
            .on_double_click(if props.zoom > 1.001 {
                Message::ViewerFit
            } else {
                Message::ViewerActualSize
            })
            .into();

    // Chrome fades with idle; edit mode always shows docks.
    let chrome_t = if props.edit_mode {
        1.0
    } else {
        props.motion.chrome_opacity()
    };

    let layers: Element<'_, Message> = if chrome_t > 0.02 || props.edit_mode {
        let bottom: Element<'_, Message> = if props.edit_mode {
            Space::new().into()
        } else {
            curation_bar(&props)
        };
        let chrome = column![
            fade_dock(top_bar(&props), chrome_t),
            Space::new().height(Fill),
            fade_dock(bottom, chrome_t),
        ]
        .width(Fill)
        .height(Fill);

        let mut composed = stack![stage, chrome].width(Fill).height(Fill);
        if props.edit_mode {
            composed = composed.push(side_panel(edit_inspector(&props)));
        } else if props.inspector_open {
            composed = composed.push(side_panel(caption_inspector(&props)));
        }
        composed.into()
    } else {
        stage
    };

    if props.motion.help_t > 0.01 {
        stack![layers, help_overlay(props.motion)]
            .width(Fill)
            .height(Fill)
            .into()
    } else {
        layers
    }
}

/// The Picasa moment: the clicked tile flies up into the stage (and back).
///
/// The image keeps `Cover` fit for the whole flight; because the destination
/// rectangle has the photo's exact aspect ratio, the crop dissolves into the
/// full picture as it lands. The stage darkens with the same clock.
fn transition_stage<'a>(props: &ViewerProps<'a>) -> Element<'a, Message> {
    let t = props.motion.viewer_t.clamp(0.0, 1.0);
    let stage = props.stage_size;

    // Destination: aspect-fit within the padded stage.
    let (source_w, source_h) = props
        .allocation
        .map(|allocation| {
            let size = allocation.size();
            (size.width as f32, size.height as f32)
        })
        .filter(|(w, h)| *w > 0.0 && *h > 0.0)
        .or_else(|| {
            props
                .record
                .filter(|photo| photo.width > 0 && photo.height > 0)
                .map(|photo| (photo.width as f32, photo.height as f32))
        })
        .unwrap_or((4.0, 3.0));
    let available = Size::new((stage.width - 48.0).max(1.0), (stage.height - 48.0).max(1.0));
    let fit = (available.width / source_w).min(available.height / source_h);
    let target = Rectangle {
        x: 24.0 + (available.width - source_w * fit) / 2.0,
        y: 24.0 + (available.height - source_h * fit) / 2.0,
        width: source_w * fit,
        height: source_h * fit,
    };

    // Origin: the grid tile, or a gentle center-shrink when it is offscreen.
    let origin = props.transition_rect.map_or_else(
        || Rectangle {
            x: target.x + target.width * 0.04,
            y: target.y + target.height * 0.04,
            width: target.width * 0.92,
            height: target.height * 0.92,
        },
        |rect| Rectangle {
            // Container padding cannot go negative; clamping the origin keeps
            // partially-hidden tiles close enough for a 300ms flight.
            x: rect.x.max(0.0),
            y: rect.y.max(0.0),
            width: rect.width.max(1.0),
            height: rect.height.max(1.0),
        },
    );

    let rect = Rectangle {
        x: origin.x + (target.x - origin.x) * t,
        y: origin.y + (target.y - origin.y) * t,
        width: origin.width + (target.width - origin.width) * t,
        height: origin.height + (target.height - origin.height) * t,
    };

    let photo: Element<'_, Message> = match props.allocation {
        Some(allocation) => image(allocation.handle().clone())
            .width(Length::Fixed(rect.width))
            .height(Length::Fixed(rect.height))
            .content_fit(iced::ContentFit::Cover)
            .into(),
        None => Space::new().width(rect.width).height(rect.height).into(),
    };
    let flying = container(photo)
        .width(Length::Fixed(rect.width))
        .height(Length::Fixed(rect.height))
        .clip(true)
        .style(move |_theme| container::Style {
            background: Some(Background::Color(style::TILE_PLACEHOLDER)),
            border: iced::Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: iced::border::Radius::from(style::RADIUS_TILE * (1.0 - t)),
            },
            shadow: style::soft_shadow(),
            ..container::Style::default()
        });

    container(
        container(flying)
            .width(Fill)
            .height(Fill)
            .padding(Padding {
                top: rect.y.max(0.0),
                right: 0.0,
                bottom: 0.0,
                left: rect.x.max(0.0),
            }),
    )
    .width(Fill)
    .height(Fill)
    .style(move |_theme| container::Style {
        background: Some(Background::Color(Color {
            a: t,
            ..style::STAGE
        })),
        ..container::Style::default()
    })
    .into()
}

fn inspector_width(window_width: f32) -> f32 {
    if window_width < 1_000.0 { 276.0 } else { 308.0 }
}

fn side_panel<'a>(content: Element<'a, Message>) -> Element<'a, Message> {
    container(content)
        .width(Fill)
        .height(Fill)
        .padding(Padding {
            top: 84.0,
            right: 16.0,
            bottom: 20.0,
            left: 0.0,
        })
        .align_x(iced::Right)
        .align_y(iced::Center)
        .into()
}

/// Soften chrome docks with a translucent veil proportional to fade-out.
fn fade_dock<'a>(content: Element<'a, Message>, t: f32) -> Element<'a, Message> {
    let veil = (1.0 - t).clamp(0.0, 1.0);
    if veil < 0.02 {
        return content;
    }
    stack![
        content,
        container(Space::new().width(Fill).height(Fill))
            .width(Fill)
            .height(Fill)
            .style(move |_theme| container::Style {
                background: Some(Background::Color(Color {
                    a: veil * 0.85,
                    ..style::VOID
                })),
                ..container::Style::default()
            }),
    ]
    .into()
}

fn curation_bar<'a>(props: &ViewerProps<'a>) -> Element<'a, Message> {
    let Some(photo) = props.record else {
        return Space::new().into();
    };

    let album = if props.selected_album.is_some() {
        icons::overlay_button_labeled(
            Icon::X,
            "Remove from selected album",
            Message::RemovePhotoFromSelectedAlbum(photo.id),
        )
    } else {
        icons::overlay_button_labeled(
            Icon::Album,
            "Add to target album",
            Message::AddPhotoToTargetAlbum(photo.id),
        )
    };

    let dock = container(
        row![
            icons::overlay_button_labeled(
                if photo.curation.starred {
                    Icon::StarFilled
                } else {
                    Icon::Star
                },
                if photo.curation.starred {
                    "Unstar photo"
                } else {
                    "Star photo"
                },
                Message::TogglePhotoStar(photo.id),
            ),
            icons::overlay_button_labeled(
                if photo.curation.hidden {
                    Icon::Eye
                } else {
                    Icon::EyeOff
                },
                if photo.curation.hidden {
                    "Show photo"
                } else {
                    "Hide photo"
                },
                Message::TogglePhotoHidden(photo.id),
            ),
            icons::overlay_button_labeled(
                if props.in_tray {
                    Icon::SquareCheck
                } else {
                    Icon::Plus
                },
                if props.in_tray {
                    "Remove from selection"
                } else {
                    "Add to selection"
                },
                Message::TogglePhotoTray(photo.id),
            ),
            album,
            icons::overlay_toggle(
                Icon::FileText,
                props.inspector_open,
                Message::ToggleViewerInspector,
            ),
            icons::overlay_button_labeled(
                Icon::Download,
                "Export this photo",
                Message::ChooseExport(ExportSource::Current(photo.id)),
            ),
            icons::overlay_button_labeled(Icon::Pencil, "Edit photo", Message::ToggleEditMode),
        ]
        .spacing(style::SPACE_SM)
        .align_y(Center),
    )
    .padding([style::SPACE_SM as u16, style::SPACE_MD as u16])
    .style(style::viewer_dock);

    // A gradient scrim melts the dock into the stage instead of floating a
    // hard-edged card over the photograph.
    container(dock)
        .width(Fill)
        .padding(Padding {
            top: 40.0,
            right: 0.0,
            bottom: style::SPACE_XL as f32,
            left: 0.0,
        })
        .align_x(Center)
        .style(style::viewer_scrim_bottom)
        .into()
}

fn caption_inspector<'a>(props: &ViewerProps<'a>) -> Element<'a, Message> {
    let Some(photo) = props.record else {
        return Space::new().into();
    };
    let name = photo
        .path
        .file_name()
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_default();
    let dimensions = if photo.width > 0 && photo.height > 0 {
        format!("{} × {} pixels", photo.width, photo.height)
    } else {
        "Dimensions unavailable".to_owned()
    };
    let captured = photo_date(photo).label();
    let file_size = format_file_size(photo.file_size);
    let location = photo
        .path
        .parent()
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Unknown location".to_owned());
    let caption_dirty =
        photo.curation.caption.as_deref().unwrap_or_default() != props.caption_draft;

    container(
        column![
            row![
                icons::glyph(Icon::FileText, icons::SIZE_MD, style::ACCENT),
                text("Details")
                    .size(style::TYPE_HEADLINE)
                    .font(style::WORDMARK_FONT),
                Space::new().width(Fill),
                icons::tool_button(Icon::X, Message::ToggleViewerInspector),
            ]
            .spacing(style::SPACE_SM)
            .align_y(Center),
            column![
                text(name).size(style::TYPE_BODY).color(style::INK),
                text(dimensions).size(style::TYPE_META).color(style::MUTED),
            ]
            .spacing(style::SPACE_XS),
            column![
                metadata_row("Captured", captured),
                metadata_row("File size", file_size),
                metadata_row("Location", location),
            ]
            .spacing(style::SPACE_MD),
            text("Caption")
                .size(style::TYPE_EYEBROW)
                .color(style::MUTED),
            text_input("Add a caption…", props.caption_draft)
                .on_input(Message::CaptionChanged)
                .on_submit(Message::SaveCaption)
                .padding([style::PAD_CONTROL_Y + 2, style::PAD_CONTROL_X])
                .width(Fill)
                .style(style::field_input),
            row![
                props.album_target_name.map_or_else(
                    || text("No target album")
                        .size(style::TYPE_META)
                        .color(style::MUTED),
                    |album| text(format!("Target: {album}"))
                        .size(style::TYPE_META)
                        .color(style::MUTED),
                ),
                Space::new().width(Fill),
                text(if caption_dirty { "Unsaved" } else { "Saved" })
                    .size(style::TYPE_META)
                    .color(if caption_dirty {
                        style::ACCENT
                    } else {
                        style::MUTED
                    }),
                icons::primary_labeled(
                    Icon::Check,
                    "Save".to_owned(),
                    "Save caption",
                    Message::SaveCaption,
                ),
            ]
            .align_y(Center),
        ]
        .spacing(style::SPACE_LG),
    )
    .width(Length::Fixed(inspector_width(props.window_width)))
    .padding(style::SPACE_LG as u16)
    .style(style::floating_panel)
    .into()
}

fn metadata_row(label: &'static str, value: String) -> Element<'static, Message> {
    column![
        text(label).size(style::TYPE_EYEBROW).color(style::MUTED),
        text(value)
            .size(style::TYPE_META)
            .color(style::INK)
            .width(Fill),
    ]
    .spacing(style::SPACE_XS)
    .into()
}

fn format_file_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

fn edit_inspector<'a>(props: &ViewerProps<'a>) -> Element<'a, Message> {
    let recipe = props.edit_recipe;

    let adjustment = |label: &'static str,
                      icon: Icon,
                      range: std::ops::RangeInclusive<f32>,
                      value: f32,
                      step: f32,
                      message: fn(f32) -> Message,
                      reset_label: &'static str,
                      reset_message: Message| {
        let reset: Element<'_, Message> = if value.abs() > f32::EPSILON {
            icons::tool_button_labeled(Icon::Undo, reset_label, reset_message)
        } else {
            Space::new().width(29).into()
        };
        column![
            row![
                icons::glyph(icon, icons::SIZE_SM, style::MUTED),
                text(label).size(style::TYPE_BODY).color(style::INK),
                Space::new().width(Fill),
                text(if step < 1.0 {
                    format!("{value:+.1}")
                } else {
                    format!("{value:+.0}")
                })
                .size(style::TYPE_META)
                .color(style::MUTED),
                reset,
            ]
            .spacing(style::SPACE_SM)
            .align_y(Center),
            slider(range, value, message).step(step).width(Fill)
        ]
        .spacing(style::SPACE_SM)
    };

    container(
        column![
            row![
                icons::glyph(Icon::Pencil, icons::SIZE_MD, style::ACCENT),
                text("Edit")
                    .size(style::TYPE_HEADLINE)
                    .font(style::WORDMARK_FONT),
                text(if props.edit_is_draft {
                    "Draft"
                } else {
                    "Saved"
                })
                .size(style::TYPE_META)
                .color(style::MUTED),
                Space::new().width(Fill),
            ]
            .spacing(style::SPACE_SM)
            .align_y(Center),
            text("Tools").size(style::TYPE_EYEBROW).color(style::MUTED),
            row![
                icons::overlay_button_labeled(
                    Icon::RotateCcw,
                    "Rotate left",
                    Message::EditRotateLeft,
                ),
                icons::overlay_button_labeled(
                    Icon::RotateCw,
                    "Rotate right",
                    Message::EditRotateRight,
                ),
                icons::overlay_button_labeled(
                    Icon::Crop,
                    "Crop square",
                    Message::EditCropSquare,
                ),
                icons::overlay_button_labeled(
                    Icon::Focus,
                    "Clear crop",
                    Message::EditClearCrop,
                ),
            ]
            .spacing(style::SPACE_SM)
            .align_y(Center),
            text("Adjustments")
                .size(style::TYPE_EYEBROW)
                .color(style::MUTED),
            adjustment(
                "Exposure",
                Icon::Sun,
                -2.0..=2.0,
                recipe.exposure,
                0.1,
                Message::EditExposure,
                "Reset exposure",
                Message::EditResetExposure,
            ),
            adjustment(
                "Contrast",
                Icon::Contrast,
                -100.0..=100.0,
                recipe.contrast,
                1.0,
                Message::EditContrast,
                "Reset contrast",
                Message::EditResetContrast,
            ),
            adjustment(
                "Warmth",
                Icon::Sun,
                -100.0..=100.0,
                recipe.warmth,
                1.0,
                Message::EditWarmth,
                "Reset warmth",
                Message::EditResetWarmth,
            ),
            adjustment(
                "Saturation",
                Icon::Sparkles,
                -100.0..=100.0,
                recipe.saturation,
                1.0,
                Message::EditSaturation,
                "Reset saturation",
                Message::EditResetSaturation,
            ),
            row![
                icons::secondary_labeled(
                    Icon::Sparkles,
                    "Auto",
                    "Auto enhance",
                    Message::EditToggleAutoFix,
                ),
                icons::tool_button_labeled(
                    Icon::Undo,
                    "Reset all adjustments",
                    Message::EditReset,
                ),
                icons::tool_button_labeled(
                    Icon::History,
                    "Revert to original",
                    Message::EditRevertOriginal,
                ),
            ]
            .spacing(style::SPACE_SM)
            .align_y(Center),
            row![
                icons::secondary_labeled(
                    Icon::X,
                    "Cancel",
                    "Discard edit draft",
                    Message::ToggleEditMode,
                ),
                Space::new().width(Fill),
                icons::primary_labeled(
                    Icon::Check,
                    "Apply".to_owned(),
                    "Apply edits",
                    Message::EditApply,
                ),
            ]
            .align_y(Center),
        ]
        .spacing(style::SPACE_LG),
    )
    .width(Length::Fixed(inspector_width(props.window_width)))
    .padding(style::SPACE_LG as u16)
    .style(style::floating_panel)
    .into()
}

fn top_bar<'a>(props: &ViewerProps<'a>) -> Element<'a, Message> {
    let name = props
        .record
        .and_then(|photo| photo.path.file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();

    let position = if props.total > 0 {
        format!("{} / {}", props.index + 1, props.total)
    } else {
        String::new()
    };

    let meta = props
        .record
        .map(|photo| {
            let (w, h) = if photo.width > 0 && photo.height > 0 {
                (photo.width, photo.height)
            } else {
                props
                    .allocation
                    .map(|allocation| {
                        let size = allocation.size();
                        (size.width, size.height)
                    })
                    .unwrap_or((0, 0))
            };
            let zoom = (props.zoom * 100.0).round() as i32;
            if w > 0 && h > 0 {
                format!("{w}×{h}  ·  {zoom}%")
            } else {
                format!("{zoom}%")
            }
        })
        .unwrap_or_default();

    let prev = (props.index > 0).then_some(Message::ViewerPrev);
    let next = (props.index + 1 < props.total).then_some(Message::ViewerNext);

    let identity = container(
        row![
            icons::overlay_button(Icon::ArrowLeft, Message::ViewerBack),
            icons::overlay_button_maybe(Icon::ChevronLeft, prev),
            icons::overlay_button_maybe(Icon::ChevronRight, next),
            column![
                text(name)
                    .size(style::TYPE_BODY)
                    .color(style::INK)
                    .font(style::WORDMARK_FONT),
                text(meta).size(style::TYPE_META).color(style::MUTED),
            ]
            .spacing(1),
        ]
        .spacing(style::SPACE_SM)
        .align_y(Center),
    )
    .padding(style::SPACE_XS as u16)
    .style(style::viewer_dock);

    let tools = container(
        row![
            text(position).size(style::TYPE_META).color(style::MUTED),
            icons::overlay_button(Icon::ZoomOut, Message::ViewerZoom(1.0 / 1.25)),
            icons::overlay_button(Icon::Focus, Message::ViewerFit),
            icons::overlay_button(Icon::ZoomIn, Message::ViewerZoom(1.25)),
            icons::overlay_button(Icon::FolderOpen, Message::RevealCurrent),
            icons::overlay_button(
                if props.fullscreen {
                    Icon::Minimize
                } else {
                    Icon::Maximize
                },
                Message::ToggleFullScreen,
            ),
        ]
        .spacing(style::SPACE_SM)
        .align_y(Center),
    )
    .padding(style::SPACE_XS as u16)
    .style(style::viewer_dock);

    container(row![identity, Space::new().width(Fill), tools])
        .width(Fill)
        .padding(Padding {
            top: style::SPACE_MD as f32,
            // Keep clear of the traffic lights on the merged titlebar.
            left: 84.0,
            right: style::SPACE_LG as f32,
            bottom: 34.0,
        })
        .style(style::viewer_scrim_top)
        .into()
}

fn help_overlay<'a>(frame: Frame) -> Element<'a, Message> {
    let group = |title: &'static str, lines: &[&'static str]| {
        let mut col = column![
            text(title)
                .size(style::TYPE_META)
                .color(style::MUTED)
                .font(style::WORDMARK_FONT)
        ]
        .spacing(style::SPACE_SM);
        for line in lines {
            col = col.push(text(*line).size(style::TYPE_BODY).color(style::INK));
        }
        col
    };

    let t = frame.help_t;
    let scale = frame.pop_scale(t);
    let scrim_a = frame.scrim_alpha(t);

    let sheet = container(
        column![
            row![
                icons::glyph(Icon::Help, icons::SIZE_LG, style::MUTED),
                text("Viewer")
                    .size(style::TYPE_TITLE)
                    .font(style::WORDMARK_FONT)
                    .color(style::INK),
            ]
            .spacing(style::SPACE_SM)
            .align_y(iced::Center),
            Space::new().height(style::SPACE_SM),
            group(
                "NAVIGATE",
                &[
                    "← → ↑ ↓   Previous / next",
                    "Space      Next",
                    "Esc        Leave",
                ],
            ),
            group(
                "VIEW",
                &[
                    "+ −        Zoom  ·  0 Fit  ·  1 Actual",
                    "S X T      Star · hide · select",
                    "E I        Edit · details",
                    "F R        Fullscreen · reveal",
                ],
            ),
            Space::new().height(style::SPACE_MD),
            icons::overlay_primary(Icon::Check, Message::ToggleHelp),
        ]
        .spacing(style::SPACE_MD)
        .align_x(iced::Center),
    )
    .padding(style::SPACE_XXL as u16)
    .width(400)
    .style(style::sheet);

    let popped = float(sheet).scale(scale);

    container(popped)
        .width(Fill)
        .height(Fill)
        .center_x(Fill)
        .center_y(Fill)
        .style(move |_theme| container::Style {
            background: Some(Background::Color(Color {
                a: scrim_a,
                ..Color::BLACK
            })),
            ..container::Style::default()
        })
        .into()
}

/// Renders the stage image with unbounded zoom (above and below fit).
fn stage_image<'a>(
    allocation: &'a Allocation,
    zoom: f32,
    pan: Vector,
    stage: Size,
    opacity: f32,
) -> Element<'a, Message> {
    if zoom < 0.999 {
        let size = allocation.size();
        let (iw, ih) = (size.width as f32, size.height as f32);
        if iw > 0.0 && ih > 0.0 && stage.width > 0.0 && stage.height > 0.0 {
            let fit = (stage.width / iw).min(stage.height / ih);
            let width = (iw * fit * zoom).max(1.0);
            let height = (ih * fit * zoom).max(1.0);
            return image(allocation.handle().clone())
                .width(Length::Fixed(width))
                .height(Length::Fixed(height))
                .content_fit(iced::ContentFit::Contain)
                .opacity(opacity)
                .into();
        }
    }

    let crop = crop_region(allocation, zoom, pan);
    let mut widget = image(allocation.handle().clone())
        .width(Fill)
        .height(Fill)
        .content_fit(iced::ContentFit::Contain)
        .opacity(opacity);
    if let Some(region) = crop {
        widget = widget.crop(region);
    }
    widget.into()
}

fn crop_region(allocation: &Allocation, zoom: f32, pan: Vector) -> Option<Rectangle<u32>> {
    if zoom <= 1.001 {
        return None;
    }

    let size = allocation.size();
    let (w, h) = (size.width as f32, size.height as f32);
    if w <= 0.0 || h <= 0.0 {
        return None;
    }

    let region_w = (w / zoom).round().clamp(1.0, w);
    let region_h = (h / zoom).round().clamp(1.0, h);
    let max_x = (w - region_w).max(0.0);
    let max_y = (h - region_h).max(0.0);

    let x = (pan.x * w - region_w / 2.0).clamp(0.0, max_x);
    let y = (pan.y * h - region_h / 2.0).clamp(0.0, max_y);

    Some(Rectangle {
        x: x as u32,
        y: y as u32,
        width: region_w as u32,
        height: region_h as u32,
    })
}
