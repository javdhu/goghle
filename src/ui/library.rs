use std::{collections::HashMap, sync::Arc, time::Duration};

use iced::{
    Background, Center, Color, Element, Fill, Length, Padding,
    time::Instant,
    widget::{
        Column, Row, Space, button, column, container, float, mouse_area, pick_list, row,
        scrollable, slider, stack, text, text_input, tooltip,
    },
};

use crate::{
    app::{Confirmation, ExportSource, LibraryKeyboardFocus, LibrarySection, Message, SortOrder},
    catalog::{AlbumId, AlbumRecord, PhotoId, PhotoRecord, WatchedRoot},
    export::{ExportMode, ExportOptions, ResizePreset},
    library_model::{
        GalleryLayout, LibraryFilter, MomentLayout, MomentRow, PhotoType, StarFilter, month_name,
    },
    ui::{
        grid::{CONTENT_PADDING, CONTENT_TOP_PADDING, GridMetrics, TOOLBAR_HEIGHT, TRAY_VISIBLE},
        icons::{self, Icon},
        motion::{self, Frame},
        style,
    },
};

use iced::widget::{image, image::Allocation};

pub const SEARCH_INPUT_ID: &str = "library-search";

/// Logical width reserved for macOS traffic lights when they float over the
/// canvas (sidebar collapsed).
const TRAFFIC_LIGHTS: f32 = 84.0;

pub struct LibraryProps<'a> {
    pub roots: &'a [WatchedRoot],
    pub albums: &'a [AlbumRecord],
    pub selected_root: Option<i64>,
    pub selected_album: Option<AlbumId>,
    pub album_target: Option<AlbumId>,
    pub album_name_draft: &'a str,
    pub selected_section: LibrarySection,
    pub display: &'a [PhotoId],
    pub records: &'a HashMap<PhotoId, PhotoRecord>,
    pub gpu: &'a HashMap<PhotoId, Allocation>,
    pub image_appeared: &'a HashMap<PhotoId, Instant>,
    pub tray: &'a [PhotoId],
    pub hovered_photo: Option<PhotoId>,
    pub metrics: GridMetrics,
    pub scroll: f32,
    pub sidebar_collapsed: bool,
    pub scan_status: &'a str,
    pub activity_visible: bool,
    pub activity_error: bool,
    pub total_photos: usize,
    pub thumbnail_size: f32,
    pub sort_order: SortOrder,
    pub search_query: &'a str,
    pub filter: &'a LibraryFilter,
    pub gallery: Option<Arc<GalleryLayout>>,
    pub moments: Option<Arc<MomentLayout>>,
    pub window_width: f32,
    pub keyboard_focus: LibraryKeyboardFocus,
    pub focused_photo: Option<PhotoId>,
    pub confirmation: Option<&'a Confirmation>,
    pub export_options: &'a ExportOptions,
    pub export_panel_open: bool,
    pub filter_panel_open: bool,
    pub help_visible: bool,
    pub canvas_tint: Color,
    /// True while the viewer overlay covers the grid (during the zoom flight).
    /// Tile hover chrome pops above overlays, so it must stand down.
    pub beneath_viewer: bool,
    pub motion: Frame,
}

pub fn view<'a>(props: LibraryProps<'a>) -> Element<'a, Message> {
    // The grid owns the canvas; every piece of chrome floats above it.
    let mut canvas = stack![
        container(grid(&props))
            .width(Fill)
            .height(Fill)
            .style(style::canvas_tinted(props.canvas_tint)),
        toolbar(&props),
    ]
    .width(Fill)
    .height(Fill);

    canvas = canvas.push(filter_panel_overlay(&props));
    if props.motion.activity_t > 0.01 {
        canvas = canvas.push(scan_pill(&props));
    }
    if props.motion.tray_t > 0.01 {
        canvas = canvas.push(tray_shelf(&props));
    }

    let mut body = Row::new().height(Fill);
    // Sidebar slides by animated width (clip when nearly closed).
    if props.motion.sidebar_width > 0.5 {
        body = body.push(sidebar(&props));
    }
    body = body.push(canvas);

    let root: Element<'_, Message> = body.width(Fill).height(Fill).into();

    // Boot fade via translucent veil that lifts off.
    let boot_veil = (1.0 - props.motion.content_opacity()).clamp(0.0, 1.0);
    let rooted: Element<'_, Message> = if boot_veil > 0.01 {
        stack![
            root,
            container(Space::new().width(Fill).height(Fill))
                .width(Fill)
                .height(Fill)
                .style(move |_theme| container::Style {
                    background: Some(Background::Color(Color {
                        a: boot_veil,
                        ..style::VOID
                    })),
                    ..container::Style::default()
                }),
        ]
        .width(Fill)
        .height(Fill)
        .into()
    } else {
        root
    };

    let with_confirmation: Element<'_, Message> = if let Some(confirmation) = props.confirmation {
        stack![rooted, confirmation_overlay(confirmation)]
            .width(Fill)
            .height(Fill)
            .into()
    } else {
        rooted
    };

    if props.motion.help_t > 0.01 {
        stack![with_confirmation, help_overlay(props.motion)]
            .width(Fill)
            .height(Fill)
            .into()
    } else {
        with_confirmation
    }
}

/// Floating title chrome: photos dissolve into a gradient veil as they scroll
/// beneath the scope title, search, and the two quiet controls.
fn toolbar<'a>(props: &LibraryProps<'a>) -> Element<'a, Message> {
    let compact = props.window_width < 980.0;

    // When the sidebar is collapsed the macOS traffic lights float over the
    // canvas, so the first control keeps clear of them.
    let left_inset = if props.motion.sidebar_width > 0.5 {
        style::SPACE_MD as f32
    } else {
        TRAFFIC_LIGHTS
    };

    let count_label = if props.display.len() == props.total_photos {
        format!("· {}", props.total_photos)
    } else {
        format!("· {} of {}", props.display.len(), props.total_photos)
    };

    let title = row![
        text(scope_label(props))
            .size(style::TYPE_TITLE)
            .color(style::INK)
            .font(style::WORDMARK_FONT),
        text(count_label).size(style::TYPE_BODY).color(style::MUTED),
    ]
    .spacing(style::SPACE_SM)
    .align_y(iced::Bottom);

    let search = text_input("Search", props.search_query)
        .id(iced::widget::Id::new(SEARCH_INPUT_ID))
        .on_input(Message::SearchChanged)
        .padding([style::PAD_CONTROL_Y, style::PAD_CONTROL_X])
        .width(Length::Fixed(if compact { 200.0 } else { 280.0 }))
        .style(style::search_input);

    let search = focus_control(
        search.into(),
        props.keyboard_focus == LibraryKeyboardFocus::Search,
    );
    let filters = focus_control(
        icons::toggle_button_labeled(
            Icon::Sliders,
            props.filter_panel_open || !props.filter.is_empty(),
            "View, filters & export",
            Message::ToggleLibraryFilters,
        ),
        props.keyboard_focus == LibraryKeyboardFocus::Filters,
    );
    let help = focus_control(
        icons::tool_button_labeled(Icon::Help, "Keyboard shortcuts", Message::ToggleHelp),
        props.keyboard_focus == LibraryKeyboardFocus::Help,
    );

    let bar = row![
        icons::tool_button(
            if props.sidebar_collapsed {
                Icon::PanelLeftOpen
            } else {
                Icon::PanelLeftClose
            },
            Message::ToggleSidebar,
        ),
        title,
        Space::new().width(Fill),
        search,
        filters,
        help,
    ]
    .spacing(style::SPACE_SM)
    .align_y(Center);

    container(
        container(bar)
            .width(Fill)
            .height(TOOLBAR_HEIGHT)
            .align_y(Center)
            .padding(Padding {
                top: 6.0,
                right: CONTENT_PADDING,
                bottom: 0.0,
                left: left_inset,
            }),
    )
    .width(Fill)
    .height(TOOLBAR_HEIGHT + 34.0)
    .align_y(iced::Top)
    .style(style::toolbar)
    .into()
}

fn focus_control<'a>(content: Element<'a, Message>, focused: bool) -> Element<'a, Message> {
    container(content)
        .padding(2)
        .style(style::focus_ring(focused))
        .into()
}

fn filter_panel_overlay<'a>(props: &LibraryProps<'a>) -> Element<'a, Message> {
    let clipped = container(filter_panel(props))
        .height(if props.filter_panel_open {
            Length::Shrink
        } else {
            Length::Fixed(0.0)
        })
        .clip(true);

    container(clipped)
        .width(Fill)
        .height(Length::Shrink)
        .padding(Padding {
            top: TOOLBAR_HEIGHT + style::SPACE_SM as f32,
            right: CONTENT_PADDING,
            bottom: 0.0,
            left: 0.0,
        })
        .align_x(iced::Right)
        .into()
}

/// Floating view / filter / export controls, revealed on demand.
fn filter_panel<'a>(props: &LibraryProps<'a>) -> Element<'a, Message> {
    let starred_on = props.filter.star == Some(StarFilter::Starred);
    let unstarred_on = props.filter.star == Some(StarFilter::Unstarred);

    let type_chip: Element<'_, Message> = props.filter.photo_type.map_or_else(
        || Space::new().width(0).into(),
        |photo_type| {
            button(
                row![
                    text(format!("{photo_type}")).size(style::TYPE_META),
                    icons::glyph(Icon::X, icons::SIZE_SM, style::MUTED),
                ]
                .spacing(4)
                .align_y(Center),
            )
            .padding([style::PAD_CHIP_Y, style::PAD_CHIP_X])
            .style(style::toggle_button(true))
            .on_press(Message::ClearPhotoType)
            .into()
        },
    );

    let section = |label: &'static str| text(label).size(style::TYPE_META).color(style::TERTIARY);

    container(
        column![
            row![
                icons::glyph(Icon::Sliders, icons::SIZE_MD, style::ACCENT),
                text("View & export")
                    .size(style::TYPE_HEADLINE)
                    .font(style::WORDMARK_FONT),
                Space::new().width(Fill),
                icons::tool_button(Icon::X, Message::ToggleLibraryFilters),
            ]
            .spacing(style::SPACE_SM)
            .align_y(Center),
            section("Rating"),
            row![
                icons::toggle_button(
                    if starred_on {
                        Icon::StarFilled
                    } else {
                        Icon::Star
                    },
                    starred_on,
                    Message::ToggleStarFilter(StarFilter::Starred),
                ),
                text("Starred").size(style::TYPE_BODY),
                icons::toggle_button(
                    Icon::Star,
                    unstarred_on,
                    Message::ToggleStarFilter(StarFilter::Unstarred),
                ),
                text("Unstarred").size(style::TYPE_BODY),
            ]
            .spacing(style::SPACE_SM)
            .align_y(Center),
            section("Format"),
            row![
                pick_list(
                    PhotoType::ALL,
                    props.filter.photo_type,
                    Message::SetPhotoType
                )
                .placeholder("All formats")
                .text_size(style::TYPE_BODY),
                type_chip,
            ]
            .spacing(style::SPACE_SM)
            .align_y(Center),
            section("Gallery size"),
            row![
                icons::tool_button(
                    Icon::Minus,
                    Message::SetThumbnailSize(props.thumbnail_size / 1.25),
                ),
                slider(
                    crate::ui::grid::MIN_THUMB..=crate::ui::grid::SLIDER_MAX_THUMB,
                    props.thumbnail_size.clamp(
                        crate::ui::grid::MIN_THUMB,
                        crate::ui::grid::SLIDER_MAX_THUMB,
                    ),
                    Message::SetThumbnailSize,
                )
                .step(4.0)
                .width(180),
                icons::tool_button(
                    Icon::Plus,
                    Message::SetThumbnailSize(props.thumbnail_size * 1.25),
                ),
            ]
            .spacing(style::SPACE_SM)
            .align_y(Center),
            section("Order"),
            row![
                pick_list(
                    SortOrder::ALL,
                    Some(props.sort_order),
                    Message::SetSortOrder
                )
                .text_size(style::TYPE_BODY),
                icons::glyph(
                    if props.moments.is_some() {
                        Icon::Calendar
                    } else {
                        Icon::LayoutGrid
                    },
                    icons::SIZE_MD,
                    style::MUTED,
                ),
            ]
            .spacing(style::SPACE_SM)
            .align_y(Center),
            section("Export"),
            row![
                pick_list(
                    ExportMode::ALL,
                    Some(props.export_options.mode),
                    Message::SetExportMode,
                )
                .text_size(style::TYPE_META),
                pick_list(
                    ResizePreset::ALL,
                    Some(props.export_options.resize),
                    Message::SetExportResize,
                )
                .text_size(style::TYPE_META),
            ]
            .spacing(style::SPACE_SM)
            .align_y(Center),
            row![
                text(format!("Q{}", props.export_options.jpeg_quality))
                    .size(style::TYPE_META)
                    .color(style::MUTED),
                slider(
                    40.0..=100.0,
                    props.export_options.jpeg_quality as f32,
                    Message::SetExportQuality,
                )
                .step(1.0)
                .width(120),
                icons::toggle_button_labeled(
                    Icon::FileText,
                    props.export_options.preserve_metadata,
                    "Preserve metadata",
                    Message::ToggleExportMetadata,
                ),
                icons::toggle_button_labeled(
                    Icon::Layers,
                    props.export_options.ordered_numbering,
                    "Number exported files",
                    Message::ToggleExportNumbering,
                ),
            ]
            .spacing(style::SPACE_SM)
            .align_y(Center),
            icons::primary_labeled(
                Icon::Download,
                format!("Export {} photos", props.display.len()),
                "Export everything currently shown",
                Message::ChooseExport(ExportSource::Visible),
            ),
        ]
        .spacing(style::SPACE_MD),
    )
    .width(Length::Fixed(330.0))
    .padding(style::SPACE_LG as u16)
    .style(style::floating_panel)
    .into()
}

fn confirmation_overlay(confirmation: &Confirmation) -> Element<'_, Message> {
    let (icon, title, detail, action) = match confirmation {
        Confirmation::RemoveRoot(path) => {
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string());
            (
                Icon::Folder,
                "Remove folder from Goghle?",
                format!(
                    "“{name}” will disappear from this library. Original photos will not be deleted."
                ),
                "Remove Folder",
            )
        }
        Confirmation::DeleteAlbum { name, .. } => (
            Icon::Album,
            "Delete album?",
            format!(
                "“{name}” and its organization will be removed. Original photos will not be deleted."
            ),
            "Delete Album",
        ),
    };

    let sheet = container(
        column![
            icons::glyph(icon, 28.0, style::ACCENT),
            text(title)
                .size(style::TYPE_TITLE)
                .font(style::WORDMARK_FONT)
                .color(style::INK),
            text(detail)
                .size(style::TYPE_BODY)
                .color(style::MUTED)
                .width(Length::Fixed(360.0)),
            row![
                Space::new().width(Fill),
                button(text("Cancel").size(style::TYPE_BODY))
                    .padding([style::PAD_CONTROL_Y, style::PAD_CONTROL_X])
                    .style(style::secondary_button)
                    .on_press(Message::DismissConfirmation),
                button(text(action).size(style::TYPE_BODY))
                    .padding([style::PAD_CONTROL_Y, style::PAD_CONTROL_X])
                    .style(style::danger_button)
                    .on_press(Message::ConfirmPendingAction),
            ]
            .spacing(style::SPACE_SM),
        ]
        .spacing(style::SPACE_LG),
    )
    .padding(style::SPACE_XXL as u16)
    .width(Length::Fixed(430.0))
    .style(style::sheet);

    container(sheet)
        .width(Fill)
        .height(Fill)
        .center(Fill)
        .style(style::modal_scrim)
        .into()
}

fn sidebar<'a>(props: &LibraryProps<'a>) -> Element<'a, Message> {
    let nav = |icon: Icon, label: &'static str, value: LibrarySection| {
        icons::nav_row(
            icon,
            label,
            props.selected_root.is_none()
                && props.selected_album.is_none()
                && props.selected_section == value,
            Message::SelectLibrarySection(value),
        )
    };

    let mut folders = Column::new().spacing(style::SPACE_XS).width(Fill);
    for root in props.roots {
        let name = root
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| root.path.to_string_lossy().into_owned());
        let selected = props.selected_root == Some(root.id);
        let color = if selected { style::INK } else { style::MUTED };

        let display_name = truncate_middle(&name, 27);
        let select_button = button(
            row![
                icons::glyph(Icon::Folder, icons::SIZE_MD, color),
                text(display_name)
                    .size(style::TYPE_BODY)
                    .color(color)
                    .wrapping(iced::widget::text::Wrapping::None),
            ]
            .spacing(style::SPACE_SM)
            .align_y(Center),
        )
        .width(Fill)
        .padding([style::PAD_CONTROL_Y, style::PAD_CONTROL_X])
        .style(style::source_button(selected))
        .on_press(Message::SelectRoot(Some(root.id)));
        let select = labeled_hint(select_button, name);

        if selected {
            folders = folders.push(
                row![
                    select,
                    icons::tool_button_labeled(
                        Icon::Trash,
                        "Remove folder from Goghle",
                        Message::RequestRemoveLibraryRoot(root.path.clone()),
                    ),
                ]
                .spacing(style::SPACE_XS)
                .align_y(Center),
            );
        } else {
            folders = folders.push(select);
        }
    }

    let add = button(
        row![
            icons::glyph(Icon::FolderPlus, icons::SIZE_MD, style::INK),
            text("Add").size(style::TYPE_BODY).color(style::INK),
        ]
        .spacing(style::SPACE_SM)
        .align_y(Center),
    )
    .width(Fill)
    .padding([style::PAD_CONTROL_Y, style::PAD_CONTROL_X])
    .style(style::secondary_button)
    .on_press(Message::ChooseLibraryFolder);

    let mut albums = Column::new().spacing(style::SPACE_XS).width(Fill);
    for album in props.albums {
        let selected = props.selected_album == Some(album.id);
        let is_target = props.album_target == Some(album.id);
        let color = if selected { style::INK } else { style::MUTED };
        let short_name = truncate_middle(&album.name, 20);
        let label = if is_target {
            format!("{short_name} ·")
        } else {
            format!("{short_name}  {}", album.photo_ids.len())
        };

        albums = albums.push(labeled_hint(
            button(
                row![
                    icons::glyph(
                        if is_target {
                            Icon::SquareCheck
                        } else {
                            Icon::Album
                        },
                        icons::SIZE_MD,
                        color,
                    ),
                    text(label).size(style::TYPE_BODY).color(color),
                ]
                .spacing(style::SPACE_SM)
                .align_y(Center),
            )
            .width(Fill)
            .padding([style::PAD_CONTROL_Y, style::PAD_CONTROL_X])
            .style(style::source_button(selected))
            .on_press(Message::SelectAlbum(album.id)),
            album.name.clone(),
        ));
    }

    let album_editor: Element<'_, Message> = if let Some(album_id) = props.selected_album {
        column![
            text_input("Name", props.album_name_draft)
                .on_input(Message::AlbumNameChanged)
                .on_submit(Message::RenameSelectedAlbum)
                .padding([style::PAD_CHIP_Y, style::PAD_CHIP_X])
                .style(style::field_input),
            row![
                icons::tool_button(Icon::Check, Message::RenameSelectedAlbum),
                icons::tool_button_labeled(
                    Icon::ChevronLeft,
                    "Move album earlier",
                    Message::MoveSelectedAlbum(-1),
                ),
                icons::tool_button_labeled(
                    Icon::ChevronRight,
                    "Move album later",
                    Message::MoveSelectedAlbum(1),
                ),
                icons::toggle_button(
                    Icon::Focus,
                    props.album_target == Some(album_id),
                    Message::SetAlbumTarget(album_id),
                ),
                icons::tool_button(
                    Icon::Download,
                    Message::ChooseExport(ExportSource::Album(album_id)),
                ),
                icons::tool_button_labeled(
                    Icon::Trash,
                    "Delete album",
                    Message::RequestDeleteSelectedAlbum,
                ),
            ]
            .spacing(style::SPACE_XS)
            .align_y(Center),
        ]
        .spacing(style::SPACE_SM)
        .into()
    } else {
        row![
            text_input("New album", props.album_name_draft)
                .on_input(Message::AlbumNameChanged)
                .on_submit(Message::CreateAlbum)
                .padding([style::PAD_CHIP_Y, style::PAD_CHIP_X])
                .style(style::field_input),
            icons::secondary_button(Icon::Plus, Message::CreateAlbum),
        ]
        .spacing(style::SPACE_SM)
        .align_y(Center)
        .into()
    };

    let sources = column![
        icons::section_label(Icon::Folder, "Folders"),
        folders,
        add,
        Space::new().height(style::SPACE_MD),
        icons::section_label(Icon::Album, "Albums"),
        albums,
        album_editor,
    ]
    .spacing(style::SPACE_SM);

    container(
        column![
            icons::section_label(Icon::Images, "Library"),
            nav(Icon::Images, "All", LibrarySection::AllPhotos),
            nav(Icon::Clock, "Recent", LibrarySection::RecentlyAdded),
            nav(Icon::Star, "Starred", LibrarySection::Starred),
            nav(Icon::EyeOff, "Hidden", LibrarySection::Hidden),
            Space::new().height(style::SPACE_SM),
            scrollable(sources).height(Fill),
        ]
        .spacing(style::SPACE_XS)
        .height(Fill),
    )
    .width(props.motion.sidebar_width.max(1.0))
    .height(Fill)
    // Top inset keeps clear of the traffic lights on the merged titlebar.
    .padding(Padding {
        top: 46.0,
        right: style::SPACE_SM as f32,
        bottom: style::SPACE_SM as f32,
        left: style::SPACE_SM as f32,
    })
    .style(style::sidebar)
    .into()
}

fn truncate_middle(value: &str, maximum: usize) -> String {
    let chars = value.chars().collect::<Vec<_>>();
    if chars.len() <= maximum || maximum < 5 {
        return value.to_owned();
    }
    let left = (maximum - 1) / 2;
    let right = maximum - left - 1;
    format!(
        "{}…{}",
        chars[..left].iter().collect::<String>(),
        chars[chars.len() - right..].iter().collect::<String>()
    )
}

fn labeled_hint<'a>(
    content: impl Into<Element<'a, Message>>,
    label: String,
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

/// Scroll padding: photos start below the floating toolbar and, when the
/// shelf is up, the last row can rise above it.
fn content_padding(props: &LibraryProps<'_>) -> Padding {
    Padding {
        top: CONTENT_TOP_PADDING,
        right: CONTENT_PADDING,
        bottom: CONTENT_PADDING + props.motion.tray_height * 1.4,
        left: CONTENT_PADDING,
    }
}

fn grid<'a>(props: &LibraryProps<'a>) -> Element<'a, Message> {
    if props.display.is_empty() {
        return empty_state(props);
    }

    match props.moments.as_deref() {
        Some(layout) => moment_grid(props, layout),
        None => flat_grid(props),
    }
}

fn empty_state<'a>(props: &LibraryProps<'a>) -> Element<'a, Message> {
    let has_projection = !props.search_query.trim().is_empty() || !props.filter.is_empty();
    let (title, detail, show_add) = if has_projection {
        ("No Results", "Try a different search or clear filters.", false)
    } else if props.selected_album.is_some() {
        (
            "Empty Album",
            "Set a target album, then add photos from the grid.",
            false,
        )
    } else if props.roots.is_empty() {
        (
            "Goghle",
            "Add folders. Photos stay where they live.",
            true,
        )
    } else {
        ("Indexing", "Photos will appear as they’re found.", false)
    };

    // A little fanned stack of photo cards — warmth instead of a lone icon.
    let card = |color: Color, top: f32, left: f32| {
        container(
            container(Space::new().width(84).height(60))
                .style(move |_theme: &iced::Theme| container::Style {
                    background: Some(Background::Color(color)),
                    border: iced::Border {
                        color: Color {
                            a: 0.35,
                            ..style::VOID
                        },
                        width: 1.0,
                        radius: iced::border::Radius::from(10.0),
                    },
                    shadow: style::crisp_shadow(),
                    ..container::Style::default()
                }),
        )
        .padding(Padding {
            top,
            right: 0.0,
            bottom: 0.0,
            left,
        })
    };
    let fan = stack![
        card(iced::color!(0x2a9d8f), 14.0, 0.0),
        card(iced::color!(0xe76f51), 4.0, 46.0),
        card(style::ACCENT, 18.0, 92.0),
    ]
    .width(180)
    .height(92);

    let mut content = column![
        fan,
        text(title)
            .size(style::TYPE_TITLE)
            .color(style::INK)
            .font(style::WORDMARK_FONT),
        text(detail).size(style::TYPE_BODY).color(style::MUTED),
    ]
    .spacing(style::SPACE_SM)
    .align_x(Center)
    .max_width(320);

    if show_add {
        content = content.push(Space::new().height(style::SPACE_MD)).push(
            button(
                row![
                    icons::glyph(Icon::FolderPlus, icons::SIZE_MD, style::ON_ACCENT),
                    text("Add Folders")
                        .size(style::TYPE_BODY)
                        .color(style::ON_ACCENT),
                ]
                .spacing(style::SPACE_SM)
                .align_y(Center),
            )
            .padding([style::PAD_CONTROL_Y + 2, style::SPACE_XL as u16])
            .style(style::primary_button)
            .on_press(Message::ChooseLibraryFolder),
        );
    }

    container(content).center(Fill).into()
}

fn flat_grid<'a>(props: &LibraryProps<'a>) -> Element<'a, Message> {
    let layout = props
        .gallery
        .as_deref()
        .expect("flat gallery layout must be available without Moments");
    let range = layout.visible_rows(props.scroll, props.metrics.viewport_height);

    let mut content = Column::new().width(Fill);

    if let Some((first, last)) = range {
        content = content.push(Space::new().height(layout.top_padding(first)));

        for gallery_row in &layout.rows[first..=last] {
            let mut cells = Row::new().spacing(layout.gap());
            for (offset, width) in gallery_row.widths.iter().enumerate() {
                cells = cells.push(cell(
                    props,
                    gallery_row.start + offset,
                    *width,
                    gallery_row.height,
                ));
            }
            content = content.push(
                container(cells)
                    .width(Fill)
                    .height(gallery_row.height + layout.gap())
                    .align_y(iced::Top),
            );
        }

        content = content.push(Space::new().height(layout.bottom_padding(last)));
    }

    scrollable(container(content).padding(content_padding(props)))
        .id("library-grid")
        .width(Fill)
        .height(Fill)
        .on_scroll(|viewport| Message::LibraryScrolled(viewport.absolute_offset().y))
        .into()
}

fn moment_grid<'a>(props: &LibraryProps<'a>, layout: &MomentLayout) -> Element<'a, Message> {
    let metrics = &props.metrics;
    let mut content = Column::new().width(Fill);
    if let Some((first, last)) = layout.visible_rows(props.scroll, metrics.viewport_height) {
        content = content.push(Space::new().height(layout.top_padding(first)));
        for row_index in first..=last {
            match &layout.rows[row_index] {
                MomentRow::Header(group_index) => {
                    let group = &layout.groups[*group_index];
                    content = content.push(
                        container(
                            row![
                                text(group.label.clone())
                                    .size(style::TYPE_HEADLINE)
                                    .font(style::WORDMARK_FONT)
                                    .color(style::INK),
                                text(format!("· {}", group.len))
                                    .size(style::TYPE_META)
                                    .color(style::TERTIARY),
                            ]
                            .spacing(style::SPACE_SM)
                            .align_y(Center),
                        )
                        .width(Fill)
                        .height(layout.row_height(row_index))
                        .align_y(iced::Bottom)
                        .padding(Padding {
                            top: 0.0,
                            right: 0.0,
                            bottom: style::SPACE_XS as f32,
                            left: 0.0,
                        }),
                    );
                }
                MomentRow::Photos(gallery_row) => {
                    let mut cells = Row::new().spacing(layout.gap());
                    for (offset, width) in gallery_row.widths.iter().enumerate() {
                        cells = cells.push(cell(
                            props,
                            gallery_row.start + offset,
                            *width,
                            gallery_row.height,
                        ));
                    }
                    content = content.push(
                        container(cells)
                            .width(Fill)
                            .height(layout.row_height(row_index) + layout.gap())
                            .align_y(iced::Top),
                    );
                }
            }
        }
        content = content.push(Space::new().height(layout.bottom_padding(last)));
    }

    let timeline = scrollable(container(content).padding(content_padding(props)))
        .id("library-grid")
        .width(Fill)
        .height(Fill)
        .on_scroll(|viewport| Message::LibraryScrolled(viewport.absolute_offset().y));

    let mut scrubber = Column::new().spacing(2).width(52).align_x(Center);
    let mut previous_month = None;
    for group_index in layout.scrubber_groups(36) {
        let group = &layout.groups[group_index];
        let month = (group.key.year, group.key.month);
        if previous_month == Some(month) {
            continue;
        }
        previous_month = Some(month);
        let label = format!(
            "{} {:02}",
            month_abbreviation(group.key.month),
            group.key.year.rem_euclid(100)
        );
        // A date lens pops beside the scrubber while hovering, so skimming a
        // decade of months stays legible.
        let lens = container(
            text(format!("{} {}", month_name(group.key.month), group.key.year))
                .size(style::TYPE_HEADLINE)
                .font(style::WORDMARK_FONT)
                .color(style::INK),
        )
        .padding([style::SPACE_SM as u16, style::SPACE_LG as u16])
        .style(style::floating_panel);
        scrubber = scrubber.push(
            tooltip(
                button(
                    text(label)
                        .size(style::TYPE_EYEBROW)
                        .color(style::TERTIARY),
                )
                .padding([2, 5])
                .style(style::tool_button)
                .on_press(Message::JumpToMoment(
                    layout.group_scroll_fraction(group_index, metrics.viewport_height),
                )),
                lens,
                tooltip::Position::Left,
            )
            .gap(12.0),
        );
    }

    stack![
        timeline,
        container(scrubber)
            .width(Fill)
            .height(Fill)
            .align_x(iced::Right)
            .align_y(Center)
            .padding(Padding {
                top: TOOLBAR_HEIGHT,
                right: 2.0,
                bottom: style::SPACE_LG as f32,
                left: 0.0,
            }),
    ]
    .width(Fill)
    .height(Fill)
    .into()
}

fn month_abbreviation(month: u8) -> &'static str {
    const MONTHS: [&str; 12] = [
        "JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC",
    ];
    MONTHS
        .get(month.saturating_sub(1) as usize)
        .copied()
        .unwrap_or("—")
}

fn cell<'a>(
    props: &LibraryProps<'a>,
    index: usize,
    width: f32,
    height: f32,
) -> Element<'a, Message> {
    let id = props.display[index];
    let record = props.records.get(&id);
    let in_tray = props.tray.contains(&id);
    let hovered = props.hovered_photo == Some(id);
    let keyboard_focused =
        props.keyboard_focus == LibraryKeyboardFocus::Gallery && props.focused_photo == Some(id);
    let active = (hovered || keyboard_focused) && !props.beneath_viewer;
    let starred = record.is_some_and(|photo| photo.curation.starred);

    // Skip opacity math once the appear fade has settled — avoids per-cell
    // work on every scroll frame for already-loaded tiles.
    let opacity = props.image_appeared.get(&id).map_or(1.0, |at| {
        if motion::appear_still_fading(*at, props.motion.now) {
            motion::appear_opacity(*at, props.motion.now)
        } else {
            1.0
        }
    });

    let inner: Element<'_, Message> = match props.gpu.get(&id) {
        Some(allocation) => {
            let mut img = image(allocation.handle().clone())
                .width(Fill)
                .height(Fill)
                .content_fit(iced::ContentFit::Cover);
            if opacity < 0.999 {
                img = img.opacity(opacity);
                // Newly arrived photos rise a few pixels as they fade in.
                let rise = (1.0 - opacity) * 10.0;
                container(img)
                    .width(Fill)
                    .height(Fill)
                    .padding(Padding {
                        top: rise,
                        ..Padding::from(0)
                    })
                    .into()
            } else {
                img.into()
            }
        }
        None => container(Space::new().width(Fill).height(Fill))
            .width(Fill)
            .height(Fill)
            .style(style::thumb_tile(false))
            .into(),
    };

    let tile = container(inner)
        .width(width)
        .height(height)
        .style(if active && !in_tray {
            style::thumb_tile_lifted as fn(&iced::Theme) -> container::Style
        } else if in_tray {
            // Selection keeps its honey outline.
            |theme: &iced::Theme| style::thumb_tile(true)(theme)
        } else {
            |theme: &iced::Theme| style::thumb_tile(false)(theme)
        })
        .center_x(width)
        .center_y(height);

    let open = mouse_area(tile)
        .on_press(Message::OpenPhoto(index))
        .on_right_press(Message::ShowPhotoContextMenu(id, Some(index)))
        .on_enter(Message::PhotoHovered(Some(id)))
        .on_exit(Message::PhotoHovered(None))
        .interaction(iced::mouse::Interaction::Pointer);

    let mut layers = stack![open];

    // Favorites wear their gold star all the time, Picasa-style.
    if starred {
        layers = layers.push(
            container(
                container(icons::glyph(Icon::StarFilled, 11.0, style::STAR_GOLD))
                    .padding(4)
                    .style(style::star_badge),
            )
            .width(Fill)
            .height(Fill)
            .align_x(iced::Right)
            .align_y(iced::Top)
            .padding(7),
        );
    }

    if active {
        let name = record
            .and_then(|photo| photo.path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let footer = container(
            row![
                text(name)
                    .size(style::TYPE_META)
                    .color(style::INK)
                    .width(Fill),
                icons::overlay_button_labeled(
                    if starred {
                        Icon::StarFilled
                    } else {
                        Icon::Star
                    },
                    if starred {
                        "Unstar photo"
                    } else {
                        "Star photo"
                    },
                    Message::TogglePhotoStar(id),
                ),
                icons::overlay_button_labeled(
                    Icon::Ellipsis,
                    "More photo actions",
                    Message::ShowPhotoContextMenu(id, Some(index)),
                ),
            ]
            .spacing(style::SPACE_XS)
            .align_y(Center),
        )
        .width(Fill)
        .padding(Padding {
            top: 18.0,
            right: style::SPACE_SM as f32,
            bottom: style::SPACE_XS as f32,
            left: style::SPACE_SM as f32,
        })
        .style(style::tile_footer);

        layers = layers.push(
            container(footer)
                .width(Fill)
                .height(Fill)
                .align_y(iced::Bottom),
        );
    }

    if active {
        // The hovered tile pops above its neighbors.
        float(layers).scale(1.03).into()
    } else {
        layers.into()
    }
}

/// Transient scan status, floating bottom-left like a whispered aside.
fn scan_pill<'a>(props: &LibraryProps<'a>) -> Element<'a, Message> {
    let t = props.motion.activity_t.clamp(0.0, 1.0);
    let pill = container(
        row![
            icons::glyph(
                if props.activity_error {
                    Icon::X
                } else {
                    Icon::History
                },
                icons::SIZE_SM,
                if props.activity_error {
                    style::DANGER
                } else {
                    style::MUTED
                },
            ),
            text(props.scan_status)
                .size(style::TYPE_META)
                .color(if props.activity_error {
                    style::INK
                } else {
                    style::MUTED
                }),
        ]
        .spacing(style::SPACE_SM)
        .align_y(Center),
    )
    .padding([style::SPACE_SM as u16, style::SPACE_LG as u16])
    .style(style::scan_pill(props.activity_error));

    container(float(pill).scale(0.9 + 0.1 * Frame::ease(t)))
        .width(Fill)
        .height(Fill)
        .align_x(iced::Left)
        .align_y(iced::Bottom)
        .padding(Padding {
            top: 0.0,
            right: 0.0,
            bottom: (style::SPACE_XL as f32) * t,
            left: style::SPACE_XL as f32,
        })
        .into()
}

/// The Picasa tray, reborn as a floating shelf: selected photos sit on it,
/// and the things you do to a selection live right next to them.
fn tray_shelf<'a>(props: &LibraryProps<'a>) -> Element<'a, Message> {
    let t = props.motion.tray_t.clamp(0.0, 1.0);

    let target_chip: Element<'_, Message> = props
        .album_target
        .and_then(|album_id| {
            props
                .albums
                .iter()
                .find(|album| album.id == album_id)
                .map(|album| {
                    row![
                        icons::glyph(Icon::Focus, icons::SIZE_SM, style::MUTED),
                        text(album.name.as_str())
                            .size(style::TYPE_META)
                            .color(style::MUTED),
                    ]
                    .spacing(4)
                    .align_y(Center)
                    .into()
                })
        })
        .unwrap_or_else(|| Space::new().width(0).into());

    let visible = props.tray.len().min(TRAY_VISIBLE);
    let mut strip = Row::new().spacing(style::SPACE_SM).align_y(Center);
    for id in props.tray.iter().take(visible) {
        let thumb: Element<'_, Message> = match props.gpu.get(id) {
            Some(allocation) => image(allocation.handle().clone())
                .width(52)
                .height(52)
                .content_fit(iced::ContentFit::Cover)
                .into(),
            None => Space::new().width(52).height(52).into(),
        };
        strip = strip.push(
            container(thumb)
                .width(52)
                .height(52)
                .style(style::thumb_tile(true)),
        );
    }
    if props.tray.len() > TRAY_VISIBLE {
        strip = strip.push(
            text(format!("+{}", props.tray.len() - TRAY_VISIBLE))
                .size(style::TYPE_META)
                .color(style::MUTED),
        );
    }

    let shelf = container(
        column![
            row![
                icons::glyph(Icon::SquareCheck, icons::SIZE_SM, style::ACCENT),
                text(format!("{} selected", props.tray.len()))
                    .size(style::TYPE_BODY)
                    .color(style::INK)
                    .font(style::WORDMARK_FONT),
                target_chip,
                Space::new().width(style::SPACE_LG),
                icons::secondary_button(Icon::Album, Message::AddTrayToTargetAlbum),
                icons::primary_button(Icon::Download, Message::ChooseExport(ExportSource::Tray)),
                icons::tool_button(Icon::X, Message::ClearTray),
            ]
            .spacing(style::SPACE_SM)
            .align_y(Center),
            strip,
        ]
        .spacing(style::SPACE_SM),
    )
    .padding([style::SPACE_MD as u16, style::SPACE_LG as u16])
    .style(style::shelf);

    container(float(shelf).scale(0.92 + 0.08 * Frame::ease(t)))
        .width(Fill)
        .height(Fill)
        .align_x(Center)
        .align_y(iced::Bottom)
        .padding(Padding {
            top: 0.0,
            right: 0.0,
            bottom: (style::SPACE_XL as f32) * t,
            left: 0.0,
        })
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
                text("Shortcuts")
                    .size(style::TYPE_TITLE)
                    .font(style::WORDMARK_FONT)
                    .color(style::INK),
            ]
            .spacing(style::SPACE_SM)
            .align_y(Center),
            Space::new().height(style::SPACE_SM),
            row![
                group(
                    "LIBRARY",
                    &[
                        "/  ⌘F     Search",
                        "Tab       Cycle controls",
                        "← → ↑ ↓   Move gallery focus",
                        "S X T     Star · hide · select",
                        "Return    Open",
                        "Right-click  Menu",
                    ],
                )
                .width(Fill),
                group(
                    "VIEWER",
                    &[
                        "← →       Navigate",
                        "Wheel     Zoom",
                        "E F R     Edit · full · reveal",
                        "Esc       Back",
                    ],
                )
                .width(Fill),
            ]
            .spacing(style::SPACE_XXL),
            Space::new().height(style::SPACE_LG),
            icons::primary_button(Icon::Check, Message::ToggleHelp),
        ]
        .spacing(style::SPACE_SM)
        .align_x(Center),
    )
    .padding(style::SPACE_XXL as u16)
    .width(480)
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

fn scope_label(props: &LibraryProps<'_>) -> String {
    if let Some(album_id) = props.selected_album {
        return props
            .albums
            .iter()
            .find(|album| album.id == album_id)
            .map(|album| album.name.clone())
            .unwrap_or_else(|| "Album".to_owned());
    }
    match props.selected_root {
        None => match props.selected_section {
            LibrarySection::AllPhotos => "All Photos",
            LibrarySection::RecentlyAdded => "Recently Added",
            LibrarySection::Starred => "Starred",
            LibrarySection::Hidden => "Hidden",
        }
        .to_owned(),
        Some(id) => props
            .roots
            .iter()
            .find(|root| root.id == id)
            .and_then(|root| root.path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Folder".to_owned()),
    }
}
