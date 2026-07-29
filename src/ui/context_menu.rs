//! Right-click context menu chrome — icon-led, short labels, pop animation.

use iced::{
    Background, Color, Element, Fill, Padding, Point, Size,
    widget::{Space, column, container, float, mouse_area, stack},
};

use crate::{
    app::{ExportSource, Message},
    catalog::PhotoId,
    ui::{
        icons::{self, Icon},
        motion::Frame,
        style,
    },
};

const MENU_WIDTH: f32 = 200.0;
const APPROX_MENU_HEIGHT: f32 = 300.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhotoContext {
    pub photo_id: PhotoId,
    /// Index into the current display order when known (library open).
    pub index: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContextMenuState {
    pub photo: PhotoContext,
    pub at: Point,
}

#[allow(clippy::too_many_arguments)]
pub fn view<'a>(
    state: ContextMenuState,
    window: Size,
    starred: bool,
    hidden: bool,
    in_tray: bool,
    has_album_target: bool,
    in_selected_album: bool,
    frame: Frame,
) -> Element<'a, Message> {
    let id = state.photo.photo_id;
    let index = state.photo.index;
    let t = frame.context_t;
    let scale = frame.pop_scale(t);
    let scrim_a = frame.scrim_alpha(t) * 0.55;

    let mut items = column![].spacing(2).width(Fill);

    if let Some(index) = index {
        items = items.push(icons::menu_row(Icon::Image, "Open", Message::OpenPhoto(index)));
    }

    items = items
        .push(icons::menu_row(Icon::Copy, "Copy", Message::CopyPhotoFile(id)))
        .push(icons::menu_row(Icon::Link, "Copy Path", Message::CopyPhotoPath(id)))
        .push(icons::menu_row(
            Icon::FileText,
            "Copy Name",
            Message::CopyPhotoFilename(id),
        ))
        .push(menu_separator())
        .push(icons::menu_row(
            if starred { Icon::StarFilled } else { Icon::Star },
            if starred { "Unstar" } else { "Star" },
            Message::TogglePhotoStar(id),
        ))
        .push(icons::menu_row(
            if hidden { Icon::Eye } else { Icon::EyeOff },
            if hidden { "Show" } else { "Hide" },
            Message::TogglePhotoHidden(id),
        ))
        .push(icons::menu_row(
            Icon::SquareCheck,
            if in_tray { "Deselect" } else { "Select" },
            Message::TogglePhotoTray(id),
        ));

    if in_selected_album {
        items = items.push(icons::menu_row(
            Icon::X,
            "Remove from Album",
            Message::RemovePhotoFromSelectedAlbum(id),
        ));
    } else if has_album_target {
        items = items.push(icons::menu_row(
            Icon::Album,
            "Add to Album",
            Message::AddPhotoToTargetAlbum(id),
        ));
    }

    items = items
        .push(menu_separator())
        .push(icons::menu_row(
            Icon::FolderOpen,
            "Reveal",
            Message::RevealPhoto(id),
        ))
        .push(icons::menu_row(
            Icon::Download,
            "Export",
            Message::ChooseExport(ExportSource::Current(id)),
        ));

    let menu = container(items)
        .width(MENU_WIDTH)
        .padding(style::SPACE_XS as u16)
        .style(style::context_menu);

    let (left, top) = clamp_position(state.at, window);
    let popped = float(menu).scale(scale);

    let scrim = mouse_area(
        container(Space::new().width(Fill).height(Fill))
            .width(Fill)
            .height(Fill)
            .style(move |_theme| container::Style {
                background: Some(Background::Color(Color {
                    a: scrim_a,
                    ..Color::BLACK
                })),
                ..container::Style::default()
            }),
    )
    .on_press(Message::DismissContextMenu)
    .on_right_press(Message::DismissContextMenu);

    let positioned = container(
        container(popped).padding(Padding {
            top,
            right: 0.0,
            bottom: 0.0,
            left,
        }),
    )
    .width(Fill)
    .height(Fill);

    stack![scrim, positioned].width(Fill).height(Fill).into()
}

fn menu_separator() -> Element<'static, Message> {
    container(
        container(Space::new().width(Fill).height(1))
            .width(Fill)
            .height(1)
            .style(|_theme| container::Style {
                background: Some(Background::Color(style::LINE)),
                ..container::Style::default()
            }),
    )
    .width(Fill)
    .padding([style::SPACE_XS as u16, style::SPACE_SM as u16])
    .into()
}

fn clamp_position(at: Point, window: Size) -> (f32, f32) {
    let max_x = (window.width - MENU_WIDTH - 8.0).max(8.0);
    let max_y = (window.height - APPROX_MENU_HEIGHT - 8.0).max(8.0);
    (at.x.clamp(8.0, max_x), at.y.clamp(8.0, max_y))
}
