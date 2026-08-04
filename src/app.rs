use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    fmt,
    path::PathBuf,
    process::Command,
    sync::Arc,
    time::Duration,
};

use iced::{
    Color, Element, Event, Point, Rectangle, Size, Subscription, Task, Theme, Vector, event,
    keyboard, mouse, time,
    time::Instant,
    widget::{
        image::Allocation,
        operation::{self, RelativeOffset},
    },
    window,
};
use tracing::{debug, error};

use crate::{
    PRODUCT_NAME,
    catalog::{
        AlbumId, CatalogCommand, CatalogEvent, CatalogSnapshot, CatalogWorker, PhotoCuration,
        PhotoId, PhotoRecord, WatchedRoot,
    },
    edits::{EditRecipe, NormalizedCrop},
    export::{ExportItem, ExportMode, ExportOptions, ExportSummary, ResizePreset, export_photos},
    image_pipeline::{
        GpuImageResult, ImagePipeline, ImagePipelineConfig, ImagePipelineEvent, ImageRequest,
        LoadPriority, Pipeline,
    },
    library_model::{
        GalleryLayout, LibraryFilter, MomentLayout, PhotoType, StarFilter, blob_matches,
        search_blob,
    },
    scanner::{ScanEvent, ScannerEvents, ScannerWorker},
    settings::{SettingsStore, UserSettings},
    ui::{self, grid::GridMetrics},
};

/// Fit-relative zoom floor (can zoom out well below “fit”).
const MIN_ZOOM: f32 = 0.05;
/// Soft ceiling only — effectively unbounded for interactive zoom.
const MAX_ZOOM: f32 = 1_000.0;
/// Zoom factor of 1.0 means the image fits the stage.
const FIT_ZOOM: f32 = 1.0;
const RECENT_DAYS: i64 = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryKeyboardFocus {
    Search,
    Gallery,
    Filters,
    ExportOptions,
    Export,
    Help,
}

impl LibraryKeyboardFocus {
    const ORDER: [Self; 4] = [Self::Search, Self::Gallery, Self::Filters, Self::Help];

    fn step(self, backwards: bool) -> Self {
        let index = Self::ORDER
            .iter()
            .position(|target| *target == self)
            .unwrap_or_default();
        let next = if backwards {
            index.checked_sub(1).unwrap_or(Self::ORDER.len() - 1)
        } else {
            (index + 1) % Self::ORDER.len()
        };
        Self::ORDER[next]
    }
}

#[derive(Debug, Clone)]
pub enum Confirmation {
    RemoveRoot(PathBuf),
    DeleteAlbum { album_id: AlbumId, name: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LayoutKey {
    revision: u64,
    width_bits: u32,
    target_bits: u32,
}

#[derive(Default)]
struct LayoutCache {
    gallery: Option<(LayoutKey, Arc<GalleryLayout>)>,
    moments: Option<(LayoutKey, Arc<MomentLayout>)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibrarySection {
    AllPhotos,
    RecentlyAdded,
    Starred,
    Hidden,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportSource {
    Album(AlbumId),
    Tray,
    Current(PhotoId),
    Visible,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortOrder {
    CaptureDate,
    RecentlyAdded,
    Filename,
    FolderOrder,
}

impl SortOrder {
    pub const ALL: [Self; 4] = [
        Self::CaptureDate,
        Self::RecentlyAdded,
        Self::Filename,
        Self::FolderOrder,
    ];
}

impl fmt::Display for SortOrder {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::CaptureDate => "Capture date",
            Self::RecentlyAdded => "Recently added",
            Self::Filename => "Filename",
            Self::FolderOrder => "Folder order",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Screen {
    Library,
    Viewer,
}

#[derive(Debug, Clone)]
pub enum Message {
    // Library sources.
    ChooseLibraryFolder,
    FoldersChosen(Option<Vec<PathBuf>>),
    RootsAdded {
        added: Vec<WatchedRoot>,
        errors: Vec<String>,
    },
    RequestRemoveLibraryRoot(PathBuf),
    RemoveLibraryRoot(PathBuf),
    RootRemoved(Result<PathBuf, String>),
    SelectRoot(Option<i64>),
    SelectLibrarySection(LibrarySection),
    SelectAlbum(AlbumId),
    SetAlbumTarget(AlbumId),
    ToggleSidebar,
    AlbumNameChanged(String),
    CreateAlbum,
    RenameSelectedAlbum,
    RequestDeleteSelectedAlbum,
    DeleteSelectedAlbum,
    MoveSelectedAlbum(i32),
    AddPhotoToTargetAlbum(PhotoId),
    AddTrayToTargetAlbum,
    RemovePhotoFromSelectedAlbum(PhotoId),
    AlbumMutationFinished(Result<String, String>),
    ChooseExport(ExportSource),
    ExportFolderChosen(ExportSource, Option<PathBuf>),
    ExportFinished(Result<ExportSummary, String>),
    SetExportMode(ExportMode),
    SetExportResize(ResizePreset),
    SetExportQuality(f32),
    ToggleExportMetadata,
    ToggleExportNumbering,
    ToggleExportPanel,
    ToggleLibraryFilters,
    ConfirmPendingAction,
    DismissConfirmation,
    ToggleHelp,
    PhotoHovered(Option<PhotoId>),
    FocusSearch,
    // Catalog + background workers.
    CatalogLoaded(Result<CatalogSnapshot, String>),
    PollScanner,
    // Grid virtualization.
    LibraryScrolled(f32),
    OpenPhoto(usize),
    SetThumbnailSize(f32),
    SetSortOrder(SortOrder),
    SearchChanged(String),
    ToggleStarFilter(StarFilter),
    SetPhotoType(PhotoType),
    ClearPhotoType,
    JumpToMoment(f32),
    TogglePhotoStar(PhotoId),
    TogglePhotoHidden(PhotoId),
    TogglePhotoTray(PhotoId),
    ClearTray,
    CurationSaved(Result<(PhotoId, PhotoCuration), String>),
    // Context menu + clipboard.
    ShowPhotoContextMenu(PhotoId, Option<usize>),
    DismissContextMenu,
    CopyPhotoPath(PhotoId),
    CopyPhotoFilename(PhotoId),
    CopyPhotoFile(PhotoId),
    RevealPhoto(PhotoId),
    // Viewer.
    ViewerBack,
    ViewerNext,
    ViewerPrev,
    ViewerZoom(f32),
    ViewerFit,
    ViewerActualSize,
    ViewerWheel(mouse::ScrollDelta),
    ViewerDragStart,
    ViewerDragTo(Point),
    ViewerDragEnd,
    ViewerRightClick,
    ToggleFullScreen,
    RevealCurrent,
    CaptionChanged(String),
    SaveCaption,
    ToggleViewerInspector,
    ToggleEditMode,
    EditRotateLeft,
    EditRotateRight,
    EditCropSquare,
    EditClearCrop,
    EditExposure(f32),
    EditResetExposure,
    EditContrast(f32),
    EditResetContrast,
    EditWarmth(f32),
    EditResetWarmth,
    EditSaturation(f32),
    EditResetSaturation,
    EditToggleAutoFix,
    EditReset,
    EditApply,
    EditRevertOriginal,
    EditSaved(Result<(PhotoId, EditRecipe), String>),
    // Image pipeline.
    PollImagePipeline,
    ImageAllocated(GpuImageResult),
    // Window lifecycle.
    WindowReady(Option<window::Id>),
    WindowResizedTo(window::Id, Size),
    WindowEvent(Event),
    CloseRequested(window::Id),
    CloseWithState {
        id: window::Id,
        maximized: bool,
    },
    /// Animation frame tick while motion is in progress.
    Tick(Instant),
}

pub struct App {
    screen: Screen,
    settings: UserSettings,
    settings_store: SettingsStore,
    catalog: CatalogWorker,
    scanner: ScannerWorker,
    scanner_events: ScannerEvents,
    snapshot: CatalogSnapshot,
    scan_status: String,
    scan_active: bool,
    scan_error: bool,
    image_pipeline: Option<Pipeline>,
    gpu_images: HashMap<PhotoId, Allocation>,
    /// Photos indexed by id for O(1) metadata lookups by the views.
    photos_by_id: HashMap<PhotoId, PhotoRecord>,
    /// Precomputed lowercase search text per photo (path, caption, date,
    /// albums), so live search only substring-matches.
    search_blobs: HashMap<PhotoId, String>,
    /// Ordered ids currently shown, after applying the active source filter.
    display_order: Vec<PhotoId>,
    /// Currently requested photo -> target size, used to diff loads/unloads.
    requested: HashMap<PhotoId, [u32; 2]>,
    /// Photos whose most recent decode failed, so the UI can surface it instead
    /// of showing an indefinite loading state.
    failed: HashSet<PhotoId>,
    selected_root: Option<i64>,
    selected_album: Option<AlbumId>,
    album_target: Option<AlbumId>,
    album_name_draft: String,
    library_section: LibrarySection,
    sidebar_collapsed: bool,
    thumbnail_size: f32,
    sort_order: SortOrder,
    search_query: String,
    library_filter: LibraryFilter,
    library_keyboard_focus: LibraryKeyboardFocus,
    tray: Vec<PhotoId>,
    window_size: Size,
    window_id: Option<window::Id>,
    fullscreen: bool,
    library_scroll: f32,
    viewer_index: usize,
    viewer_zoom: f32,
    /// Normalized center of the visible region while zoomed, in `[0, 1]`.
    viewer_pan: Vector,
    viewer_dragging: bool,
    viewer_last_drag: Option<Point>,
    caption_draft: String,
    edit_mode: bool,
    edit_draft: EditRecipe,
    export_options: ExportOptions,
    export_panel_open: bool,
    filter_panel_open: bool,
    viewer_inspector_open: bool,
    confirmation: Option<Confirmation>,
    help_visible: bool,
    hovered_photo: Option<PhotoId>,
    library_focus: Option<PhotoId>,
    last_interaction: std::time::Instant,
    cursor: Point,
    context_menu: Option<ui::context_menu::ContextMenuState>,
    /// Last menu payload retained so the dismiss animation can finish.
    context_menu_last: Option<ui::context_menu::ContextMenuState>,
    /// Chrome / overlay motion.
    motion: ui::motion::Motion,
    /// When each GPU image first became available (fade-in).
    image_appeared: HashMap<PhotoId, Instant>,
    layout_revision: u64,
    layout_cache: RefCell<LayoutCache>,
    /// Grid tile the current viewer photo flies from / returns to.
    transition_rect: Option<Rectangle>,
    /// Average color per resident thumbnail, for the ambient canvas tint.
    ambient_colors: HashMap<PhotoId, Color>,
    /// Slewed ambient tint blended into the library canvas.
    canvas_tint: Color,
}

impl App {
    pub fn new(
        settings: UserSettings,
        settings_store: SettingsStore,
        cache_dir: PathBuf,
        catalog: CatalogWorker,
        scanner: ScannerWorker,
        scanner_events: ScannerEvents,
    ) -> (Self, Task<Message>) {
        let image_pipeline = match Pipeline::new(ImagePipelineConfig::new(cache_dir)) {
            Ok(pipeline) => Some(pipeline),
            Err(error) => {
                error!(%error, "could not start image pipeline");
                None
            }
        };

        let roots = settings.library_roots.clone();
        let load_catalog = catalog.clone();
        let window_size = Size::new(settings.window.width, settings.window.height);

        (
            Self {
                screen: Screen::Library,
                settings,
                settings_store,
                catalog,
                scanner,
                scanner_events,
                snapshot: CatalogSnapshot::default(),
                scan_status: "Loading catalog…".to_owned(),
                scan_active: true,
                scan_error: false,
                image_pipeline,
                gpu_images: HashMap::new(),
                photos_by_id: HashMap::new(),
                search_blobs: HashMap::new(),
                display_order: Vec::new(),
                requested: HashMap::new(),
                failed: HashSet::new(),
                selected_root: None,
                selected_album: None,
                album_target: None,
                album_name_draft: String::new(),
                library_section: LibrarySection::AllPhotos,
                sidebar_collapsed: false,
                thumbnail_size: ui::grid::THUMB,
                sort_order: SortOrder::CaptureDate,
                search_query: String::new(),
                library_filter: LibraryFilter::default(),
                library_keyboard_focus: LibraryKeyboardFocus::Gallery,
                tray: Vec::new(),
                window_size,
                window_id: None,
                fullscreen: false,
                library_scroll: 0.0,
                viewer_index: 0,
                viewer_zoom: MIN_ZOOM,
                viewer_pan: Vector::new(0.5, 0.5),
                viewer_dragging: false,
                viewer_last_drag: None,
                caption_draft: String::new(),
                edit_mode: false,
                edit_draft: EditRecipe::default(),
                export_options: ExportOptions::default(),
                export_panel_open: false,
                filter_panel_open: false,
                viewer_inspector_open: false,
                confirmation: None,
                help_visible: false,
                hovered_photo: None,
                library_focus: None,
                last_interaction: std::time::Instant::now(),
                cursor: Point::ORIGIN,
                context_menu: None,
                context_menu_last: None,
                motion: ui::motion::Motion::default(),
                image_appeared: HashMap::new(),
                layout_revision: 0,
                layout_cache: RefCell::new(LayoutCache::default()),
                transition_rect: None,
                ambient_colors: HashMap::new(),
                canvas_tint: ui::style::PAPER,
            },
            Task::batch([
                Task::perform(
                    async move { initialize_catalog(load_catalog, roots) },
                    Message::CatalogLoaded,
                ),
                window::latest().map(Message::WindowReady),
            ]),
        )
    }

    pub fn title(&self) -> String {
        match self.screen {
            Screen::Viewer => self
                .current_photo()
                .and_then(|photo| photo.path.file_name())
                .map(|name| format!("{} — {PRODUCT_NAME}", name.to_string_lossy()))
                .unwrap_or_else(|| PRODUCT_NAME.to_owned()),
            Screen::Library => PRODUCT_NAME.to_owned(),
        }
    }

    pub fn theme(&self) -> Theme {
        ui::style::theme()
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let mut subs = vec![
            event::listen().map(Message::WindowEvent),
            window::close_requests().map(Message::CloseRequested),
            window::resize_events().map(|(id, size)| Message::WindowResizedTo(id, size)),
        ];
        // Poll the decode pipeline only while a requested image has not yet
        // arrived (or failed). An idle library costs zero wakeups.
        if self.has_pending_images() {
            subs.push(
                time::every(Duration::from_millis(48)).map(|_| Message::PollImagePipeline),
            );
        }
        // Scan status updates matter at 250ms only while a scan is running;
        // otherwise a slow heartbeat is enough to notice watcher-triggered
        // scans starting.
        let scanner_poll = if self.scan_active { 250 } else { 1_500 };
        subs.push(time::every(Duration::from_millis(scanner_poll)).map(|_| Message::PollScanner));
        // Animation ticks only while chrome/overlay/fade-ins are live — never a
        // permanent 60Hz loop (that made scrolling crawl).
        if self.needs_animation_frames() {
            subs.push(
                time::every(Duration::from_millis(16)).map(|_| Message::Tick(Instant::now())),
            );
        } else if self.awaiting_chrome_idle() {
            // Coarse tick so the viewer notices the 3s idle threshold and can
            // start fading its chrome even when no other messages arrive.
            subs.push(
                time::every(Duration::from_millis(250)).map(|_| Message::Tick(Instant::now())),
            );
        }
        Subscription::batch(subs)
    }

    /// True while any requested image is still being decoded or uploaded.
    fn has_pending_images(&self) -> bool {
        self.requested
            .keys()
            .any(|id| !self.gpu_images.contains_key(id) && !self.failed.contains(id))
    }

    /// Viewer chrome auto-hides after idle; while it is up we need a coarse
    /// clock to observe the timeout.
    fn awaiting_chrome_idle(&self) -> bool {
        self.screen == Screen::Viewer
            && !self.edit_mode
            && !self.help_visible
            && self.context_menu.is_none()
            && self.motion.chrome.value()
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        let now = Instant::now();
        let task = self.update_inner(message);
        self.sync_motion(now);
        self.slew_ambient();
        task
    }

    /// Eases the canvas tint toward the average color of the photos on
    /// screen. Runs on every message, so the room drifts rather than snaps.
    fn slew_ambient(&mut self) {
        let mut sum = (0.0_f32, 0.0_f32, 0.0_f32);
        let mut count = 0.0_f32;
        for id in self.requested.keys() {
            if let Some(color) = self.ambient_colors.get(id) {
                sum = (sum.0 + color.r, sum.1 + color.g, sum.2 + color.b);
                count += 1.0;
            }
        }
        let target = if count > 0.0 {
            Color::from_rgb(sum.0 / count, sum.1 / count, sum.2 / count)
        } else {
            ui::style::PAPER
        };
        let mix = 0.10;
        self.canvas_tint = Color::from_rgb(
            self.canvas_tint.r + (target.r - self.canvas_tint.r) * mix,
            self.canvas_tint.g + (target.g - self.canvas_tint.g) * mix,
            self.canvas_tint.b + (target.b - self.canvas_tint.b) * mix,
        );
    }

    fn update_inner(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::ChooseLibraryFolder => {
                return Task::perform(
                    async {
                        rfd::AsyncFileDialog::new()
                            .set_title("Add photo folders")
                            .pick_folders()
                            .await
                            .map(|folders| {
                                folders
                                    .into_iter()
                                    .map(|folder| folder.path().to_owned())
                                    .collect::<Vec<_>>()
                            })
                    },
                    Message::FoldersChosen,
                );
            }
            Message::FoldersChosen(Some(paths)) if !paths.is_empty() => {
                let catalog = self.catalog.clone();
                return Task::perform(
                    async move {
                        let mut added = Vec::new();
                        let mut errors = Vec::new();
                        for path in paths {
                            match catalog.execute(CatalogCommand::AddRoot(path.clone())) {
                                Ok(CatalogEvent::RootAdded(root)) => added.push(root),
                                Ok(_) => errors.push(format!(
                                    "{}: catalog returned an unexpected response",
                                    path.display()
                                )),
                                Err(error) => {
                                    errors.push(format!("{}: {error}", path.display()));
                                }
                            }
                        }
                        (added, errors)
                    },
                    |(added, errors)| Message::RootsAdded { added, errors },
                );
            }
            Message::FoldersChosen(None) | Message::FoldersChosen(Some(_)) => {}
            Message::RootsAdded { added, errors } => {
                let mut watch_errors = Vec::new();
                for root in &added {
                    if !self
                        .snapshot
                        .roots
                        .iter()
                        .any(|existing| existing.id == root.id)
                    {
                        self.snapshot.roots.push(root.clone());
                    }
                    if let Err(error) = self.scanner.watch(root.path.clone()) {
                        watch_errors
                            .push(format!("Could not watch {}: {error}", root.path.display()));
                    }
                }
                self.sync_root_settings();

                let mut all_errors = errors;
                all_errors.extend(watch_errors);

                if added.is_empty() {
                    let detail = if all_errors.is_empty() {
                        "No folders were added".to_owned()
                    } else {
                        format!("Could not add folders: {}", all_errors.join("; "))
                    };
                    self.scan_status = detail;
                    self.scan_active = false;
                    self.scan_error = true;
                    for error in &all_errors {
                        error!(%error, "could not add catalog root");
                    }
                } else if all_errors.is_empty() {
                    self.scan_status = if added.len() == 1 {
                        format!("Scanning {}", added[0].path.display())
                    } else {
                        format!("Scanning {} folders", added.len())
                    };
                    self.scan_active = true;
                    self.scan_error = false;
                } else {
                    self.scan_status = format!(
                        "Added {} folder{}; {}",
                        added.len(),
                        if added.len() == 1 { "" } else { "s" },
                        all_errors.join("; ")
                    );
                    self.scan_active = true;
                    self.scan_error = true;
                    for error in &all_errors {
                        error!(%error, "partial failure adding catalog roots");
                    }
                }
            }
            Message::RequestRemoveLibraryRoot(path) => {
                self.confirmation = Some(Confirmation::RemoveRoot(path));
            }
            Message::RemoveLibraryRoot(path) => {
                if let Err(error) = self.scanner.unwatch(path.clone()) {
                    error!(%error, "could not stop folder watcher");
                }
                let catalog = self.catalog.clone();
                return Task::perform(
                    async move {
                        match catalog.execute(CatalogCommand::RemoveRoot(path)) {
                            Ok(CatalogEvent::RootRemoved(path)) => Ok(path),
                            Ok(_) => Err("catalog returned an unexpected response".to_owned()),
                            Err(error) => Err(error.to_string()),
                        }
                    },
                    Message::RootRemoved,
                );
            }
            Message::RootRemoved(Ok(path)) => {
                let removed_root_id = self
                    .snapshot
                    .roots
                    .iter()
                    .find(|root| root.path == path)
                    .map(|root| root.id);
                self.snapshot.roots.retain(|root| root.path != path);
                if let Some(root_id) = removed_root_id {
                    self.snapshot
                        .photos
                        .retain(|photo| photo.root_id != root_id);
                    if self.selected_root == Some(root_id) {
                        self.selected_root = None;
                    }
                }
                self.sync_root_settings();
                self.rebuild_index();
                self.scan_status = format!("Removed {}", path.display());
                self.scan_active = false;
                self.scan_error = false;
                return self.refresh_images();
            }
            Message::RootRemoved(Err(error)) => {
                self.scan_status = format!("Could not remove folder: {error}");
                self.scan_active = false;
                self.scan_error = true;
                error!(%error, "could not remove catalog root");
                return self.reload_catalog();
            }
            Message::SelectRoot(root_id) => {
                self.selected_root = root_id;
                self.selected_album = None;
                self.album_name_draft.clear();
                if root_id.is_none() {
                    self.library_section = LibrarySection::AllPhotos;
                }
                self.library_scroll = 0.0;
                self.rebuild_display();
                return self.refresh_images();
            }
            Message::SelectLibrarySection(section) => {
                self.selected_root = None;
                self.selected_album = None;
                self.album_name_draft.clear();
                self.library_section = section;
                self.library_scroll = 0.0;
                self.rebuild_display();
                return self.refresh_images();
            }
            Message::SelectAlbum(album_id) => {
                self.selected_root = None;
                self.selected_album = Some(album_id);
                self.album_target = Some(album_id);
                self.album_name_draft = self
                    .snapshot
                    .albums
                    .iter()
                    .find(|album| album.id == album_id)
                    .map(|album| album.name.clone())
                    .unwrap_or_default();
                self.library_scroll = 0.0;
                self.rebuild_display();
                return self.refresh_images();
            }
            Message::SetAlbumTarget(album_id) => {
                self.album_target = Some(album_id);
            }
            Message::AlbumNameChanged(name) => {
                self.album_name_draft = name;
            }
            Message::CreateAlbum => {
                let name = self.album_name_draft.clone();
                return self.mutate_album(CatalogCommand::CreateAlbum { name });
            }
            Message::RenameSelectedAlbum => {
                let Some(album_id) = self.selected_album else {
                    return Task::none();
                };
                let name = self.album_name_draft.clone();
                return self.mutate_album(CatalogCommand::RenameAlbum { album_id, name });
            }
            Message::RequestDeleteSelectedAlbum => {
                if let Some(album_id) = self.selected_album {
                    let name = self
                        .snapshot
                        .albums
                        .iter()
                        .find(|album| album.id == album_id)
                        .map(|album| album.name.clone())
                        .unwrap_or_else(|| "this album".to_owned());
                    self.confirmation = Some(Confirmation::DeleteAlbum { album_id, name });
                }
            }
            Message::DeleteSelectedAlbum => {
                let Some(album_id) = self.selected_album else {
                    return Task::none();
                };
                self.selected_album = None;
                if self.album_target == Some(album_id) {
                    self.album_target = None;
                }
                return self.mutate_album(CatalogCommand::DeleteAlbum { album_id });
            }
            Message::MoveSelectedAlbum(direction) => {
                let Some(album_id) = self.selected_album else {
                    return Task::none();
                };
                let mut album_ids = self
                    .snapshot
                    .albums
                    .iter()
                    .map(|album| album.id)
                    .collect::<Vec<_>>();
                let Some(index) = album_ids.iter().position(|id| *id == album_id) else {
                    return Task::none();
                };
                let destination = if direction < 0 {
                    index.saturating_sub(1)
                } else {
                    (index + 1).min(album_ids.len().saturating_sub(1))
                };
                if index != destination {
                    album_ids.swap(index, destination);
                    return self.mutate_album(CatalogCommand::ReorderAlbums { album_ids });
                }
            }
            Message::AddPhotoToTargetAlbum(photo_id) => {
                self.context_menu = None;
                let Some(album_id) = self.album_target else {
                    self.scan_status = "Choose an album target in the sidebar first".to_owned();
                    return Task::none();
                };
                return self.mutate_album(CatalogCommand::AddPhotosToAlbum {
                    album_id,
                    photo_ids: vec![photo_id],
                });
            }
            Message::AddTrayToTargetAlbum => {
                let Some(album_id) = self.album_target else {
                    self.scan_status = "Choose an album target in the sidebar first".to_owned();
                    return Task::none();
                };
                return self.mutate_album(CatalogCommand::AddPhotosToAlbum {
                    album_id,
                    photo_ids: self.tray.clone(),
                });
            }
            Message::RemovePhotoFromSelectedAlbum(photo_id) => {
                self.context_menu = None;
                let Some(album_id) = self.selected_album else {
                    return Task::none();
                };
                return self.mutate_album(CatalogCommand::RemovePhotosFromAlbum {
                    album_id,
                    photo_ids: vec![photo_id],
                });
            }
            Message::AlbumMutationFinished(Ok(status)) => {
                self.scan_status = status;
                self.album_name_draft.clear();
                return self.reload_catalog();
            }
            Message::AlbumMutationFinished(Err(error)) => {
                self.scan_status = format!("Could not update album: {error}");
                self.scan_error = true;
            }
            Message::ChooseExport(source) => {
                self.context_menu = None;
                return Task::perform(
                    async move {
                        (
                            source,
                            rfd::AsyncFileDialog::new()
                                .set_title("Export copies to folder")
                                .pick_folder()
                                .await
                                .map(|folder| folder.path().to_owned()),
                        )
                    },
                    |(source, folder)| Message::ExportFolderChosen(source, folder),
                );
            }
            Message::ExportFolderChosen(source, Some(destination)) => {
                let items = self.export_items(&source);
                if items.is_empty() {
                    self.scan_status = "There are no photos to export".to_owned();
                    return Task::none();
                }
                let options = self.export_options.clone();
                return Task::perform(
                    async move {
                        export_photos(&items, &destination, &options)
                            .map_err(|error| error.to_string())
                    },
                    Message::ExportFinished,
                );
            }
            Message::ExportFolderChosen(_, None) => {}
            Message::ExportFinished(Ok(summary)) => {
                self.scan_status = format!(
                    "Exported {} photos to {}",
                    summary.copied,
                    summary.destination.display()
                );
                self.scan_error = false;
            }
            Message::ExportFinished(Err(error)) => {
                self.scan_status = format!("Export failed: {error}");
                self.scan_error = true;
            }
            Message::SetExportMode(mode) => self.export_options.mode = mode,
            Message::SetExportResize(resize) => self.export_options.resize = resize,
            Message::SetExportQuality(quality) => {
                self.export_options.jpeg_quality = quality.round().clamp(1.0, 100.0) as u8;
            }
            Message::ToggleExportMetadata => {
                self.export_options.preserve_metadata = !self.export_options.preserve_metadata;
            }
            Message::ToggleExportNumbering => {
                self.export_options.ordered_numbering = !self.export_options.ordered_numbering;
            }
            Message::ToggleExportPanel => {
                self.export_panel_open = !self.export_panel_open;
            }
            Message::ToggleLibraryFilters => {
                self.filter_panel_open = !self.filter_panel_open;
            }
            Message::ConfirmPendingAction => {
                let Some(confirmation) = self.confirmation.take() else {
                    return Task::none();
                };
                return match confirmation {
                    Confirmation::RemoveRoot(path) => {
                        self.update_inner(Message::RemoveLibraryRoot(path))
                    }
                    Confirmation::DeleteAlbum { album_id, .. } => {
                        if self.selected_album != Some(album_id) {
                            self.selected_album = Some(album_id);
                        }
                        self.update_inner(Message::DeleteSelectedAlbum)
                    }
                };
            }
            Message::DismissConfirmation => {
                self.confirmation = None;
            }
            Message::ToggleHelp => {
                self.help_visible = !self.help_visible;
            }
            Message::PhotoHovered(photo_id) => {
                self.hovered_photo = photo_id;
                if let Some(id) = photo_id {
                    self.library_focus = Some(id);
                }
            }
            Message::FocusSearch => {
                return iced::widget::operation::focus(iced::widget::Id::new(
                    ui::library::SEARCH_INPUT_ID,
                ));
            }
            Message::ToggleSidebar => {
                self.sidebar_collapsed = !self.sidebar_collapsed;
                return self.refresh_images();
            }
            Message::CatalogLoaded(Ok(snapshot)) => {
                self.snapshot = snapshot;
                if self
                    .selected_album
                    .is_some_and(|id| !self.snapshot.albums.iter().any(|album| album.id == id))
                {
                    self.selected_album = None;
                }
                if self
                    .album_target
                    .is_some_and(|id| !self.snapshot.albums.iter().any(|album| album.id == id))
                {
                    self.album_target = None;
                }
                if let Some(album_id) = self.selected_album
                    && let Some(album) = self
                        .snapshot
                        .albums
                        .iter()
                        .find(|album| album.id == album_id)
                {
                    self.album_name_draft = album.name.clone();
                }
                self.sync_root_settings();
                self.rebuild_index();
                for root in &self.snapshot.roots {
                    if let Err(error) = self.scanner.watch(root.path.clone()) {
                        error!(path = %root.path.display(), %error, "could not watch catalog root");
                    }
                }
                self.scan_status = if self.snapshot.roots.is_empty() {
                    "Add folders to begin".to_owned()
                } else if self.display_order.is_empty() {
                    "Reconciling library folders…".to_owned()
                } else {
                    format!("{} photos", self.display_order.len())
                };
                self.scan_active = !self.snapshot.roots.is_empty() && self.display_order.is_empty();
                self.scan_error = false;
                return self.refresh_images();
            }
            Message::CatalogLoaded(Err(error)) => {
                self.scan_status = format!("Could not load catalog: {error}");
                self.scan_active = false;
                self.scan_error = true;
                error!(%error, "could not load catalog");
            }
            Message::PollScanner => {
                let mut reload = false;
                for event in self.scanner_events.drain() {
                    match event {
                        ScanEvent::Started { root } => {
                            self.scan_status = format!("Scanning {}", root.display());
                            self.scan_active = true;
                            self.scan_error = false;
                        }
                        ScanEvent::BatchIndexed { root, indexed } => {
                            self.scan_status =
                                format!("Indexed {indexed} more from {}", root.display());
                            self.scan_active = true;
                        }
                        ScanEvent::Finished {
                            root,
                            indexed,
                            removed,
                        } => {
                            self.scan_status = format!(
                                "Indexed {indexed} photos in {} ({removed} stale removed)",
                                root.display()
                            );
                            self.scan_active = false;
                            self.scan_error = false;
                            reload = true;
                        }
                        ScanEvent::Failed { root, error } => {
                            self.scan_status =
                                format!("Scan failed for {}: {error}", root.display());
                            self.scan_active = false;
                            self.scan_error = true;
                            error!(path = %root.display(), %error, "folder scan failed");
                        }
                    }
                }
                if reload {
                    return self.reload_catalog();
                }
            }
            Message::LibraryScrolled(offset) => {
                self.library_scroll = offset;
                return self.refresh_images();
            }
            Message::SetThumbnailSize(size) => {
                // Unbounded upward; only a small floor for usability.
                self.thumbnail_size = size.max(ui::grid::MIN_THUMB);
                self.library_scroll = 0.0;
                return self.refresh_images();
            }
            Message::SetSortOrder(order) => {
                self.sort_order = order;
                self.library_scroll = 0.0;
                self.rebuild_display();
                return self.refresh_images();
            }
            Message::SearchChanged(query) => {
                self.search_query = query;
                self.library_scroll = 0.0;
                self.rebuild_display();
                return self.refresh_images();
            }
            Message::ToggleStarFilter(filter) => {
                self.library_filter.star =
                    (self.library_filter.star != Some(filter)).then_some(filter);
                self.library_scroll = 0.0;
                self.rebuild_display();
                return self.refresh_images();
            }
            Message::SetPhotoType(photo_type) => {
                self.library_filter.photo_type = Some(photo_type);
                self.library_scroll = 0.0;
                self.rebuild_display();
                return self.refresh_images();
            }
            Message::ClearPhotoType => {
                self.library_filter.photo_type = None;
                self.library_scroll = 0.0;
                self.rebuild_display();
                return self.refresh_images();
            }
            Message::JumpToMoment(fraction) => {
                let fraction = fraction.clamp(0.0, 1.0);
                if let Some(layout) = self.moment_layout() {
                    self.library_scroll = fraction
                        * (layout.total_height - self.grid_metrics().viewport_height).max(0.0);
                }
                return Task::batch([
                    operation::snap_to(
                        "library-grid",
                        RelativeOffset {
                            x: None,
                            y: Some(fraction),
                        },
                    ),
                    self.refresh_images(),
                ]);
            }
            Message::TogglePhotoStar(id) => {
                self.context_menu = None;
                let Some(photo) = self.photos_by_id.get(&id) else {
                    return Task::none();
                };
                return self.save_curation(CatalogCommand::SetStarred {
                    photo_id: id,
                    starred: !photo.curation.starred,
                });
            }
            Message::TogglePhotoHidden(id) => {
                self.context_menu = None;
                let Some(photo) = self.photos_by_id.get(&id) else {
                    return Task::none();
                };
                return self.save_curation(CatalogCommand::SetHidden {
                    photo_id: id,
                    hidden: !photo.curation.hidden,
                });
            }
            Message::TogglePhotoTray(id) => {
                self.context_menu = None;
                if let Some(index) = self.tray.iter().position(|tray_id| *tray_id == id) {
                    self.tray.remove(index);
                } else if self.photos_by_id.contains_key(&id) {
                    self.tray.push(id);
                }
            }
            Message::ClearTray => {
                self.tray.clear();
            }
            Message::ShowPhotoContextMenu(photo_id, index) => {
                if self.photos_by_id.contains_key(&photo_id) {
                    let menu = ui::context_menu::ContextMenuState {
                        photo: ui::context_menu::PhotoContext { photo_id, index },
                        at: self.cursor,
                    };
                    self.context_menu = Some(menu);
                    self.context_menu_last = Some(menu);
                    self.library_focus = Some(photo_id);
                    self.note_interaction();
                }
            }
            Message::DismissContextMenu => {
                self.context_menu = None;
            }
            Message::CopyPhotoPath(id) => {
                self.context_menu = None;
                if let Some(photo) = self.photos_by_id.get(&id) {
                    let path = photo.path.display().to_string();
                    self.scan_status = "Copied path".to_owned();
                    self.scan_error = false;
                    return iced::clipboard::write(path);
                }
            }
            Message::CopyPhotoFilename(id) => {
                self.context_menu = None;
                if let Some(photo) = self.photos_by_id.get(&id) {
                    let name = photo
                        .path
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_else(|| photo.path.display().to_string());
                    self.scan_status = "Copied filename".to_owned();
                    self.scan_error = false;
                    return iced::clipboard::write(name);
                }
            }
            Message::CopyPhotoFile(id) => {
                self.context_menu = None;
                if let Some(photo) = self.photos_by_id.get(&id) {
                    let path = photo.path.clone();
                    match copy_photo_to_clipboard(&path) {
                        Ok(status) => {
                            self.scan_status = status;
                            self.scan_error = false;
                            // macOS already placed a file reference via osascript.
                            // Elsewhere, fall back to a plain path string.
                            if cfg!(target_os = "macos") {
                                return Task::none();
                            }
                            return iced::clipboard::write(path.display().to_string());
                        }
                        Err(error) => {
                            self.scan_status =
                                "Could not copy file; copied path instead".to_owned();
                            self.scan_error = true;
                            debug!(%error, "file clipboard copy failed");
                            return iced::clipboard::write(path.display().to_string());
                        }
                    }
                }
            }
            Message::RevealPhoto(id) => {
                self.context_menu = None;
                if let Some(photo) = self.photos_by_id.get(&id) {
                    reveal_in_file_manager(&photo.path);
                }
            }
            Message::CurationSaved(Ok((id, curation))) => {
                if let Some(photo) = self.snapshot.photos.iter_mut().find(|photo| photo.id == id) {
                    photo.curation = curation;
                }
                self.patch_record(id);
                self.rebuild_display();
                if self.screen == Screen::Viewer && self.display_order.is_empty() {
                    self.screen = Screen::Library;
                }
                self.sync_caption_draft();
                return self.refresh_images();
            }
            Message::CurationSaved(Err(error)) => {
                self.scan_status = format!("Could not save curation: {error}");
                self.scan_error = true;
                return self.reload_catalog();
            }
            Message::OpenPhoto(index) => {
                self.context_menu = None;
                if index < self.display_order.len() {
                    // The clicked tile is where the photo flies up from.
                    self.transition_rect = if self.screen == Screen::Library {
                        self.tile_rect(index)
                    } else {
                        None
                    };
                    self.library_focus = Some(self.display_order[index]);
                    self.hovered_photo = None;
                    self.screen = Screen::Viewer;
                    self.filter_panel_open = false;
                    self.viewer_index = index;
                    self.note_interaction();
                    self.reset_view();
                    self.sync_caption_draft();
                    self.sync_edit_draft();
                    return self.refresh_images();
                }
            }
            Message::ViewerBack => {
                // Fly back into the tile when it is on screen; otherwise bring
                // it into view and settle with a plain fade.
                let index = self.viewer_index;
                self.transition_rect = self.tile_rect(index).filter(|rect| {
                    rect.y + rect.height > 0.0 && rect.y < self.window_size.height
                });
                let reveal = if self.transition_rect.is_none() {
                    self.reveal_index_in_library(index)
                } else {
                    Task::none()
                };
                self.library_focus = self.display_order.get(index).copied();
                self.screen = Screen::Library;
                self.viewer_inspector_open = false;
                // Leaving the viewer should not strand the window in full screen,
                // since the library has no control to exit it.
                let exit_fullscreen = if self.fullscreen {
                    self.toggle_fullscreen()
                } else {
                    Task::none()
                };
                return Task::batch([self.refresh_images(), exit_fullscreen, reveal]);
            }
            Message::ViewerNext => {
                if self.viewer_index + 1 < self.display_order.len() {
                    self.viewer_index += 1;
                    self.reset_view();
                    self.sync_caption_draft();
                    self.sync_edit_draft();
                    return self.refresh_images();
                }
            }
            Message::ViewerPrev => {
                if self.viewer_index > 0 {
                    self.viewer_index -= 1;
                    self.reset_view();
                    self.sync_caption_draft();
                    self.sync_edit_draft();
                    return self.refresh_images();
                }
            }
            Message::ViewerZoom(factor) => {
                self.apply_zoom(factor);
                return self.refresh_images();
            }
            Message::ViewerFit => {
                self.reset_view();
                return self.refresh_images();
            }
            Message::ViewerActualSize => {
                self.apply_actual_size();
                return self.refresh_images();
            }
            Message::ViewerWheel(delta) => {
                let steps = match delta {
                    mouse::ScrollDelta::Lines { y, .. } => y,
                    mouse::ScrollDelta::Pixels { y, .. } => y / 40.0,
                };
                if steps.abs() > f32::EPSILON {
                    self.apply_zoom(1.15_f32.powf(steps));
                    return self.refresh_images();
                }
            }
            Message::ViewerRightClick => {
                if let Some(photo) = self.current_photo() {
                    let id = photo.id;
                    let menu = ui::context_menu::ContextMenuState {
                        photo: ui::context_menu::PhotoContext {
                            photo_id: id,
                            index: Some(self.viewer_index),
                        },
                        at: self.cursor,
                    };
                    self.context_menu = Some(menu);
                    self.context_menu_last = Some(menu);
                    self.note_interaction();
                }
            }
            Message::ViewerDragStart => {
                self.context_menu = None;
                self.viewer_dragging = true;
                self.viewer_last_drag = None;
            }
            Message::ViewerDragTo(point) => {
                if self.viewer_dragging {
                    if let Some(previous) = self.viewer_last_drag {
                        let delta = Vector::new(point.x - previous.x, point.y - previous.y);
                        self.apply_pan(delta);
                    }
                    self.viewer_last_drag = Some(point);
                }
            }
            Message::ViewerDragEnd => {
                self.viewer_dragging = false;
                self.viewer_last_drag = None;
            }
            Message::ToggleFullScreen => {
                return self.toggle_fullscreen();
            }
            Message::RevealCurrent => {
                if let Some(photo) = self.current_photo() {
                    reveal_in_file_manager(&photo.path);
                }
            }
            Message::CaptionChanged(caption) => {
                self.caption_draft = caption;
            }
            Message::SaveCaption => {
                let Some(id) = self.current_photo().map(|photo| photo.id) else {
                    return Task::none();
                };
                let caption = Some(self.caption_draft.clone());
                return self.save_curation(CatalogCommand::SetCaption {
                    photo_id: id,
                    caption,
                });
            }
            Message::ToggleViewerInspector => {
                self.viewer_inspector_open = !self.viewer_inspector_open;
            }
            Message::ToggleEditMode => {
                self.edit_mode = !self.edit_mode;
                if self.edit_mode {
                    self.viewer_inspector_open = false;
                }
                self.sync_edit_draft();
                return self.preview_edit();
            }
            Message::EditRotateLeft => {
                self.edit_draft.rotate_left();
                return self.preview_edit();
            }
            Message::EditRotateRight => {
                self.edit_draft.rotate_right();
                return self.preview_edit();
            }
            Message::EditCropSquare => {
                self.edit_draft.crop = Some(NormalizedCrop {
                    x: 0.125,
                    y: 0.125,
                    width: 0.75,
                    height: 0.75,
                });
                return self.preview_edit();
            }
            Message::EditClearCrop => {
                self.edit_draft.crop = None;
                return self.preview_edit();
            }
            Message::EditExposure(value) => {
                self.edit_draft.exposure = value;
                return self.preview_edit();
            }
            Message::EditResetExposure => {
                self.edit_draft.exposure = 0.0;
                return self.preview_edit();
            }
            Message::EditContrast(value) => {
                self.edit_draft.contrast = value;
                return self.preview_edit();
            }
            Message::EditResetContrast => {
                self.edit_draft.contrast = 0.0;
                return self.preview_edit();
            }
            Message::EditWarmth(value) => {
                self.edit_draft.warmth = value;
                return self.preview_edit();
            }
            Message::EditResetWarmth => {
                self.edit_draft.warmth = 0.0;
                return self.preview_edit();
            }
            Message::EditSaturation(value) => {
                self.edit_draft.saturation = value;
                return self.preview_edit();
            }
            Message::EditResetSaturation => {
                self.edit_draft.saturation = 0.0;
                return self.preview_edit();
            }
            Message::EditToggleAutoFix => {
                self.edit_draft.auto_fix = !self.edit_draft.auto_fix;
                return self.preview_edit();
            }
            Message::EditReset => {
                self.edit_draft = EditRecipe::default();
                return self.preview_edit();
            }
            Message::EditApply => {
                let Some(photo_id) = self.current_photo().map(|photo| photo.id) else {
                    return Task::none();
                };
                return self.save_edit(CatalogCommand::SetEditRecipe {
                    photo_id,
                    recipe: self.edit_draft.clone(),
                });
            }
            Message::EditRevertOriginal => {
                let Some(photo_id) = self.current_photo().map(|photo| photo.id) else {
                    return Task::none();
                };
                self.edit_draft = EditRecipe::default();
                return self.save_edit(CatalogCommand::RevertEditRecipe { photo_id });
            }
            Message::EditSaved(Ok((photo_id, recipe))) => {
                if let Some(photo) = self
                    .snapshot
                    .photos
                    .iter_mut()
                    .find(|photo| photo.id == photo_id)
                {
                    photo.edit_recipe = recipe;
                }
                self.patch_record(photo_id);
                self.rebuild_display();
                self.scan_status = "Saved non-destructive edit recipe".to_owned();
                return self.preview_edit();
            }
            Message::EditSaved(Err(error)) => {
                self.scan_status = format!("Could not save edits: {error}");
                self.scan_error = true;
                self.sync_edit_draft();
                return self.preview_edit();
            }
            Message::PollImagePipeline => {
                let mut uploads = Vec::new();
                if let Some(pipeline) = &self.image_pipeline {
                    while uploads.len() < 16 {
                        match pipeline.try_next() {
                            Some(ImagePipelineEvent::Ready(image)) => {
                                if self.requested.contains_key(&image.photo_id) {
                                    self.ambient_colors
                                        .insert(image.photo_id, average_color(&image.rgba));
                                }
                                uploads.push(image.allocate().map(Message::ImageAllocated));
                            }
                            Some(ImagePipelineEvent::Failed { photo_id, error }) => {
                                debug!(?photo_id, %error, "image load failed");
                                if self.requested.contains_key(&photo_id) {
                                    self.failed.insert(photo_id);
                                }
                            }
                            None => break,
                        }
                    }
                }
                return Task::batch(uploads);
            }
            Message::ImageAllocated(GpuImageResult::Ready {
                photo_id,
                allocation,
            }) => {
                // Ignore results for images we have since released to keep GPU
                // memory bounded to what is actually on screen.
                if self.requested.contains_key(&photo_id) {
                    if !self.gpu_images.contains_key(&photo_id) {
                        self.image_appeared.insert(photo_id, Instant::now());
                    }
                    self.gpu_images.insert(photo_id, allocation);
                    self.failed.remove(&photo_id);
                }
            }
            Message::ImageAllocated(GpuImageResult::Failed { photo_id, error }) => {
                debug!(?photo_id, %error, "GPU image allocation failed");
                if self.requested.contains_key(&photo_id) {
                    self.failed.insert(photo_id);
                }
            }
            Message::WindowReady(id) => {
                self.window_id = id;
            }
            Message::WindowResizedTo(id, size) => {
                self.window_id = Some(id);
                self.window_size = size;
                self.settings.window.width = size.width;
                self.settings.window.height = size.height;
                return self.refresh_images();
            }
            Message::WindowEvent(Event::Keyboard(keyboard::Event::KeyPressed {
                key,
                modifiers,
                ..
            })) => {
                self.note_interaction();
                if self.context_menu.is_some() {
                    use iced::keyboard::{Key, key::Named};
                    if matches!(key.as_ref(), Key::Named(Named::Escape)) {
                        self.context_menu = None;
                        return Task::none();
                    }
                }
                return self.handle_key(key, modifiers);
            }
            Message::WindowEvent(Event::Mouse(mouse::Event::CursorMoved { position })) => {
                self.cursor = position;
                self.note_interaction();
            }
            Message::WindowEvent(Event::Window(event)) => {
                self.update_window_settings(event);
            }
            Message::WindowEvent(_) => {}
            Message::CloseRequested(id) => {
                return window::is_maximized(id)
                    .map(move |maximized| Message::CloseWithState { id, maximized });
            }
            Message::CloseWithState { id, maximized } => {
                self.settings.window.maximized = maximized;
                if let Err(error) = self.settings_store.save(&self.settings) {
                    error!(%error, "could not persist settings before exit");
                }
                return window::close(id);
            }
            Message::Tick(now) => {
                // Drop finished fade-ins so the animation clock can stop.
                self.image_appeared
                    .retain(|_, at| ui::motion::appear_still_fading(*at, now));
            }
        }

        Task::none()
    }

    pub fn view(&self) -> Element<'_, Message> {
        use iced::widget::stack;

        let now = Instant::now();
        let frame = self.motion.frame(now);

        // The viewer is an overlay above the library. While its zoom
        // interpolation runs (opening or closing), both layers render so the
        // photo visibly flies out of — and back into — its grid tile. At rest
        // only one layer pays rendering cost.
        let viewer_active = self.screen == Screen::Viewer;
        let viewer_steady = viewer_active && frame.viewer_t >= 0.999;
        let content: Element<'_, Message> = if viewer_steady {
            self.viewer_element(frame, now, false)
        } else if viewer_active || frame.viewer_t > 0.01 {
            stack![
                self.library_element(frame),
                self.viewer_element(frame, now, true)
            ]
            .width(iced::Fill)
            .height(iced::Fill)
            .into()
        } else {
            self.library_element(frame)
        };

        // Keep menu mounted while the dismiss interpolation is still running.
        if frame.context_t > 0.01
            && let Some(menu) = self.context_menu.or(self.context_menu_last)
        {
            let photo = self.photos_by_id.get(&menu.photo.photo_id);
            let overlay = ui::context_menu::view(
                menu,
                self.window_size,
                photo.is_some_and(|p| p.curation.starred),
                photo.is_some_and(|p| p.curation.hidden),
                self.tray.contains(&menu.photo.photo_id),
                self.album_target.is_some(),
                self.selected_album.is_some(),
                frame,
            );
            return stack![content, overlay].into();
        }
        content
    }

    fn library_element(&self, frame: ui::motion::Frame) -> Element<'_, Message> {
        let metrics = self.grid_metrics();
        let moments = self.moment_layout();
        let gallery = moments.is_none().then(|| self.gallery_layout());
        ui::library::view(ui::library::LibraryProps {
            roots: &self.snapshot.roots,
            albums: &self.snapshot.albums,
            selected_root: self.selected_root,
            selected_album: self.selected_album,
            album_target: self.album_target,
            album_name_draft: &self.album_name_draft,
            selected_section: self.library_section,
            display: &self.display_order,
            records: &self.photos_by_id,
            gpu: &self.gpu_images,
            image_appeared: &self.image_appeared,
            tray: &self.tray,
            hovered_photo: self.hovered_photo,
            metrics,
            scroll: self.library_scroll,
            sidebar_collapsed: self.sidebar_collapsed,
            scan_status: &self.scan_status,
            activity_visible: self.scan_active || self.scan_error,
            activity_error: self.scan_error,
            total_photos: self.snapshot.photos.len(),
            thumbnail_size: self.thumbnail_size,
            sort_order: self.sort_order,
            search_query: &self.search_query,
            filter: &self.library_filter,
            gallery,
            moments,
            window_width: self.window_size.width,
            keyboard_focus: self.library_keyboard_focus,
            focused_photo: self.focused_library_photo(),
            confirmation: self.confirmation.as_ref(),
            export_options: &self.export_options,
            export_panel_open: self.export_panel_open,
            filter_panel_open: self.filter_panel_open,
            help_visible: self.help_visible,
            canvas_tint: self.canvas_tint,
            beneath_viewer: self.screen == Screen::Viewer || frame.viewer_t > 0.01,
            motion: frame,
        })
    }

    fn viewer_element(
        &self,
        frame: ui::motion::Frame,
        now: Instant,
        transitional: bool,
    ) -> Element<'_, Message> {
        let record = self.current_photo();
        let applied = record
            .map(|photo| photo.edit_recipe.clone())
            .unwrap_or_default();
        let photo_id = record.map(|p| p.id);
        ui::viewer::view(ui::viewer::ViewerProps {
            record,
            allocation: record.and_then(|photo| self.gpu_images.get(&photo.id)),
            image_opacity: photo_id
                .and_then(|id| self.image_appeared.get(&id).copied())
                .map(|at| ui::motion::appear_opacity(at, now))
                .unwrap_or(1.0),
            failed: record.is_some_and(|photo| self.failed.contains(&photo.id)),
            zoom: self.viewer_zoom,
            pan: self.viewer_pan,
            stage_size: self.viewer_area(),
            index: self.viewer_index,
            total: self.display_order.len(),
            fullscreen: self.fullscreen,
            in_tray: record.is_some_and(|photo| self.tray.contains(&photo.id)),
            album_target_name: self.album_target.and_then(|album_id| {
                self.snapshot
                    .albums
                    .iter()
                    .find(|album| album.id == album_id)
                    .map(|album| album.name.as_str())
            }),
            selected_album: self.selected_album,
            caption_draft: &self.caption_draft,
            inspector_open: self.viewer_inspector_open,
            window_width: self.window_size.width,
            edit_mode: self.edit_mode,
            edit_recipe: &self.edit_draft,
            edit_is_draft: self.edit_draft != applied,
            chrome_visible: self.viewer_chrome_visible(),
            help_visible: self.help_visible,
            transitional,
            transition_rect: self.transition_rect,
            motion: frame,
        })
    }

    pub fn window_settings(settings: &UserSettings) -> window::Settings {
        let saved = settings.window;
        let position = match (saved.x, saved.y) {
            (Some(x), Some(y)) => window::Position::Specific(Point::new(x, y)),
            _ => window::Position::Default,
        };

        #[allow(unused_mut)]
        let mut settings = window::Settings {
            size: iced::Size::new(saved.width, saved.height),
            min_size: Some(iced::Size::new(860.0, 680.0)),
            icon: window::icon::from_file_data(
                include_bytes!("../assets/app-icon.png"),
                Some(image::ImageFormat::Png),
            )
            .ok(),
            position,
            maximized: saved.maximized,
            exit_on_close_request: false,
            // Warm glass: the window itself is transparent with a system blur
            // behind it, and chrome draws translucent fills over that.
            transparent: true,
            blur: true,
            ..window::Settings::default()
        };

        // Merge the app into the titlebar so photos run edge to edge and the
        // traffic lights float over our chrome.
        #[cfg(target_os = "macos")]
        {
            settings.platform_specific = window::settings::PlatformSpecific {
                title_hidden: true,
                titlebar_transparent: true,
                fullsize_content_view: true,
            };
        }

        settings
    }

    fn grid_metrics(&self) -> GridMetrics {
        // Layout uses the *target* chrome extents, not the animated ones.
        // Keying layout on an interpolating width rebuilt the whole gallery
        // O(photos) on every frame of a sidebar/tray slide; the panels still
        // animate visually while the grid reflows exactly once.
        let sidebar_width = if self.sidebar_collapsed {
            0.0
        } else {
            ui::grid::SIDEBAR_WIDTH
        };
        GridMetrics::compute_layout(
            self.window_size,
            sidebar_width,
            self.display_order.len(),
            self.thumbnail_size,
        )
    }

    fn note_interaction(&mut self) {
        self.last_interaction = std::time::Instant::now();
    }

    fn viewer_chrome_visible(&self) -> bool {
        self.edit_mode
            || self.help_visible
            || self.context_menu.is_some()
            || self.last_interaction.elapsed() < Duration::from_secs(3)
    }

    /// Whether the animation clock must keep running.
    fn needs_animation_frames(&self) -> bool {
        let now = Instant::now();
        if self.motion.is_animating(now) {
            return true;
        }
        // Thumbnail / viewer fade-ins still in progress.
        self.image_appeared
            .values()
            .any(|at| ui::motion::appear_still_fading(*at, now))
    }

    /// Drive motion targets from discrete UI state (idempotent when unchanged).
    fn sync_motion(&mut self, now: Instant) {
        let sidebar_open = !self.sidebar_collapsed;
        if self.motion.sidebar.value() != sidebar_open {
            self.motion.go_sidebar(sidebar_open, now);
        }
        let tray_open = !self.tray.is_empty();
        if self.motion.tray.value() != tray_open {
            self.motion.go_tray(tray_open, now);
        }
        if self.motion.export.value() != self.export_panel_open {
            self.motion.go_export(self.export_panel_open, now);
        }
        let activity = self.scan_active || self.scan_error;
        if self.motion.activity.value() != activity {
            self.motion.go_activity(activity, now);
        }
        if self.motion.help.value() != self.help_visible {
            self.motion.go_help(self.help_visible, now);
        }
        let menu = self.context_menu.is_some();
        if self.motion.context.value() != menu {
            self.motion.go_context(menu, now);
        }
        let viewer = self.screen == Screen::Viewer;
        if self.motion.viewer.value() != viewer {
            self.motion.go_viewer(viewer, now);
        }
        // Chrome waits for the shared-element flight to land, then fades in.
        let chrome = if viewer {
            !self.motion.viewer.is_animating(now) && self.viewer_chrome_visible()
        } else {
            true
        };
        if self.motion.chrome.value() != chrome {
            self.motion.go_chrome(chrome, now);
        }
    }

    fn focused_library_photo(&self) -> Option<PhotoId> {
        self.hovered_photo
            .or(self.library_focus)
            .or_else(|| self.display_order.first().copied())
    }

    fn move_library_focus(&mut self, delta: isize) -> Task<Message> {
        if self.display_order.is_empty() {
            return Task::none();
        }
        let current = self
            .focused_library_photo()
            .and_then(|id| self.display_order.iter().position(|photo| *photo == id))
            .unwrap_or_default();
        let next = (current as isize + delta)
            .clamp(0, self.display_order.len().saturating_sub(1) as isize)
            as usize;
        self.hovered_photo = None;
        self.library_focus = self.display_order.get(next).copied();

        Task::batch([self.reveal_index_in_library(next), self.refresh_images()])
    }

    /// Scrolls the library so the photo at `index` sits comfortably in view.
    fn reveal_index_in_library(&mut self, index: usize) -> Task<Message> {
        let metrics = self.grid_metrics();
        let fraction = self.moment_layout().map_or_else(
            || {
                self.gallery_layout()
                    .scroll_fraction_for_index(index, metrics.viewport_height)
            },
            |layout| layout.scroll_fraction_for_index(index, metrics.viewport_height),
        );
        self.library_scroll = fraction
            * self.moment_layout().map_or_else(
                || (self.gallery_layout().total_height - metrics.viewport_height).max(0.0),
                |layout| (layout.total_height - metrics.viewport_height).max(0.0),
            );
        operation::snap_to(
            "library-grid",
            RelativeOffset {
                x: None,
                y: Some(fraction),
            },
        )
    }

    /// Window-space rectangle of the photo's grid tile at the current scroll,
    /// for the grid→viewer shared-element flight.
    fn tile_rect(&self, index: usize) -> Option<Rectangle> {
        let (y, height, x, width) = match self.moment_layout() {
            Some(layout) => layout.photo_rect(index)?,
            None => self.gallery_layout().photo_rect(index)?,
        };
        let sidebar = if self.sidebar_collapsed {
            0.0
        } else {
            ui::grid::SIDEBAR_WIDTH
        };
        Some(Rectangle {
            x: sidebar + ui::grid::CONTENT_PADDING + x,
            y: ui::grid::CONTENT_TOP_PADDING + y - self.library_scroll,
            width,
            height,
        })
    }

    fn moment_layout(&self) -> Option<Arc<MomentLayout>> {
        (self.sort_order == SortOrder::CaptureDate && self.selected_album.is_none()).then(|| {
            let metrics = self.grid_metrics();
            let key = LayoutKey {
                revision: self.layout_revision,
                width_bits: metrics.content_width.to_bits(),
                target_bits: self.thumbnail_size.to_bits(),
            };
            if let Some((cached_key, layout)) = &self.layout_cache.borrow().moments
                && *cached_key == key
            {
                return Arc::clone(layout);
            }
            let layout = Arc::new(MomentLayout::new(
                &self.display_order,
                &self.photos_by_id,
                metrics.content_width,
                self.thumbnail_size,
                metrics.gap,
                52.0,
            ));
            self.layout_cache.borrow_mut().moments = Some((key, Arc::clone(&layout)));
            layout
        })
    }

    fn gallery_layout(&self) -> Arc<GalleryLayout> {
        let metrics = self.grid_metrics();
        let key = LayoutKey {
            revision: self.layout_revision,
            width_bits: metrics.content_width.to_bits(),
            target_bits: self.thumbnail_size.to_bits(),
        };
        if let Some((cached_key, layout)) = &self.layout_cache.borrow().gallery
            && *cached_key == key
        {
            return Arc::clone(layout);
        }
        let layout = Arc::new(GalleryLayout::new(
            &self.display_order,
            &self.photos_by_id,
            metrics.content_width,
            self.thumbnail_size,
            metrics.gap,
        ));
        self.layout_cache.borrow_mut().gallery = Some((key, Arc::clone(&layout)));
        layout
    }

    fn current_photo(&self) -> Option<&PhotoRecord> {
        self.display_order
            .get(self.viewer_index)
            .and_then(|id| self.photos_by_id.get(id))
    }

    fn reset_view(&mut self) {
        self.viewer_zoom = FIT_ZOOM;
        self.viewer_pan = Vector::new(0.5, 0.5);
        self.viewer_dragging = false;
        self.viewer_last_drag = None;
    }

    fn apply_zoom(&mut self, factor: f32) {
        self.viewer_zoom = (self.viewer_zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        if self.viewer_zoom <= FIT_ZOOM + f32::EPSILON {
            self.viewer_pan = Vector::new(0.5, 0.5);
        }
    }

    fn apply_actual_size(&mut self) {
        let Some((w, h)) = self.current_image_dimensions() else {
            return;
        };
        let area = self.viewer_area();
        let fit_scale = (area.width / w).min(area.height / h);
        if fit_scale > 0.0 {
            // Unbounded: actual size may far exceed the stage for large photos.
            self.viewer_zoom = (1.0 / fit_scale).clamp(MIN_ZOOM, MAX_ZOOM);
        }
    }

    fn apply_pan(&mut self, screen_delta: Vector) {
        if self.viewer_zoom <= FIT_ZOOM + f32::EPSILON {
            return;
        }
        let Some((w, h)) = self.current_image_dimensions() else {
            return;
        };
        let area = self.viewer_area();
        let fit_scale = (area.width / w).min(area.height / h);
        let screen_scale = fit_scale * self.viewer_zoom;
        if screen_scale <= 0.0 {
            return;
        }

        // Convert screen-space drag into a normalized shift of the crop center.
        let dx = (screen_delta.x / screen_scale) / w;
        let dy = (screen_delta.y / screen_scale) / h;
        let half = 0.5 / self.viewer_zoom;
        self.viewer_pan = Vector::new(
            (self.viewer_pan.x - dx).clamp(half, 1.0 - half),
            (self.viewer_pan.y - dy).clamp(half, 1.0 - half),
        );
    }

    fn current_image_dimensions(&self) -> Option<(f32, f32)> {
        let photo = self.current_photo()?;
        if let Some(allocation) = self.gpu_images.get(&photo.id) {
            let size = allocation.size();
            if size.width > 0 && size.height > 0 {
                return Some((size.width as f32, size.height as f32));
            }
        }
        if photo.width > 0 && photo.height > 0 {
            return Some((photo.width as f32, photo.height as f32));
        }
        None
    }

    fn viewer_area(&self) -> Size {
        // Viewer chrome floats over the stage, so the photo gets the window.
        Size::new(
            self.window_size.width.max(1.0),
            self.window_size.height.max(1.0),
        )
    }

    fn toggle_fullscreen(&mut self) -> Task<Message> {
        self.fullscreen = !self.fullscreen;
        let mode = if self.fullscreen {
            window::Mode::Fullscreen
        } else {
            window::Mode::Windowed
        };
        match self.window_id {
            Some(id) => window::set_mode(id, mode),
            None => window::latest().then(move |id| match id {
                Some(id) => window::set_mode(id, mode),
                None => Task::none(),
            }),
        }
    }

    fn handle_key(&mut self, key: keyboard::Key, modifiers: keyboard::Modifiers) -> Task<Message> {
        use keyboard::{Key, key::Named};

        if self.confirmation.is_some() {
            return match key.as_ref() {
                Key::Named(Named::Escape) => self.update(Message::DismissConfirmation),
                Key::Named(Named::Enter) => self.update(Message::ConfirmPendingAction),
                _ => Task::none(),
            };
        }

        if matches!(key.as_ref(), Key::Character("?")) {
            return self.update(Message::ToggleHelp);
        }

        if self.help_visible {
            if matches!(key.as_ref(), Key::Named(Named::Escape)) {
                self.help_visible = false;
            }
            return Task::none();
        }

        if self.screen == Screen::Library {
            if matches!(key.as_ref(), Key::Named(Named::Tab)) {
                self.library_keyboard_focus = self.library_keyboard_focus.step(modifiers.shift());
                return Task::none();
            }
            if self.filter_panel_open && matches!(key.as_ref(), Key::Named(Named::Escape)) {
                self.filter_panel_open = false;
                return Task::none();
            }
            match key.as_ref() {
                Key::Character("/") => {
                    self.library_keyboard_focus = LibraryKeyboardFocus::Search;
                    return self.update(Message::FocusSearch);
                }
                Key::Character("f" | "F") if modifiers.command() => {
                    self.library_keyboard_focus = LibraryKeyboardFocus::Search;
                    return self.update(Message::FocusSearch);
                }
                Key::Named(Named::ArrowLeft)
                    if self.library_keyboard_focus == LibraryKeyboardFocus::Gallery =>
                {
                    return self.move_library_focus(-1);
                }
                Key::Named(Named::ArrowRight)
                    if self.library_keyboard_focus == LibraryKeyboardFocus::Gallery =>
                {
                    return self.move_library_focus(1);
                }
                Key::Named(Named::ArrowUp)
                    if self.library_keyboard_focus == LibraryKeyboardFocus::Gallery =>
                {
                    return self.move_library_focus(-(self.grid_metrics().columns as isize));
                }
                Key::Named(Named::ArrowDown)
                    if self.library_keyboard_focus == LibraryKeyboardFocus::Gallery =>
                {
                    return self.move_library_focus(self.grid_metrics().columns as isize);
                }
                Key::Character("s" | "S") => {
                    if let Some(id) = self.focused_library_photo() {
                        return self.update(Message::TogglePhotoStar(id));
                    }
                    self.scan_status = "Hover a photo to star it".to_owned();
                }
                Key::Character("x" | "X") => {
                    if let Some(id) = self.focused_library_photo() {
                        return self.update(Message::TogglePhotoHidden(id));
                    }
                    self.scan_status = "Hover a photo to hide it".to_owned();
                }
                Key::Character("t" | "T") => {
                    if let Some(id) = self.focused_library_photo() {
                        return self.update(Message::TogglePhotoTray(id));
                    }
                    self.scan_status = "Hover a photo to add it to the tray".to_owned();
                }
                Key::Named(Named::Enter) => match self.library_keyboard_focus {
                    LibraryKeyboardFocus::Search => {
                        return self.update(Message::FocusSearch);
                    }
                    LibraryKeyboardFocus::Gallery => {
                        if let Some(id) = self.focused_library_photo()
                            && let Some(index) =
                                self.display_order.iter().position(|photo| *photo == id)
                        {
                            return self.update(Message::OpenPhoto(index));
                        }
                    }
                    LibraryKeyboardFocus::Filters => {
                        return self.update(Message::ToggleLibraryFilters);
                    }
                    LibraryKeyboardFocus::ExportOptions => {
                        return self.update(Message::ToggleExportPanel);
                    }
                    LibraryKeyboardFocus::Export => {
                        return self.update(Message::ChooseExport(ExportSource::Visible));
                    }
                    LibraryKeyboardFocus::Help => {
                        return self.update(Message::ToggleHelp);
                    }
                },
                Key::Named(Named::Space)
                    if self.library_keyboard_focus == LibraryKeyboardFocus::Gallery =>
                {
                    if let Some(id) = self.focused_library_photo() {
                        return self.update(Message::TogglePhotoTray(id));
                    }
                }
                _ => {}
            }
            return Task::none();
        }

        match key.as_ref() {
            Key::Named(Named::ArrowRight | Named::ArrowDown | Named::Space) => {
                return self.update(Message::ViewerNext);
            }
            Key::Named(Named::ArrowLeft | Named::ArrowUp) => {
                return self.update(Message::ViewerPrev);
            }
            Key::Named(Named::Escape) => {
                if self.edit_mode {
                    self.edit_mode = false;
                    self.sync_edit_draft();
                    return self.preview_edit();
                }
                if self.fullscreen {
                    return self.toggle_fullscreen();
                }
                return self.update(Message::ViewerBack);
            }
            Key::Named(Named::Home) => {
                return self.update(Message::OpenPhoto(0));
            }
            Key::Named(Named::End) => {
                if !self.display_order.is_empty() {
                    return self.update(Message::OpenPhoto(self.display_order.len() - 1));
                }
            }
            Key::Character("+" | "=") => self.apply_zoom(1.25),
            Key::Character("-" | "_") => self.apply_zoom(1.0 / 1.25),
            Key::Character("0") => self.reset_view(),
            Key::Character("1") => self.apply_actual_size(),
            Key::Character("f" | "F") => return self.toggle_fullscreen(),
            Key::Character("e" | "E") => return self.update(Message::ToggleEditMode),
            Key::Character("i" | "I") => {
                return self.update(Message::ToggleViewerInspector);
            }
            Key::Character("s" | "S") => {
                if let Some(id) = self.current_photo().map(|photo| photo.id) {
                    return self.update(Message::TogglePhotoStar(id));
                }
            }
            Key::Character("x" | "X") => {
                if let Some(id) = self.current_photo().map(|photo| photo.id) {
                    return self.update(Message::TogglePhotoHidden(id));
                }
            }
            Key::Character("t" | "T") => {
                if let Some(id) = self.current_photo().map(|photo| photo.id) {
                    return self.update(Message::TogglePhotoTray(id));
                }
            }
            Key::Character("a" | "A") => {
                if let Some(id) = self.current_photo().map(|photo| photo.id) {
                    return self.update(Message::AddPhotoToTargetAlbum(id));
                }
            }
            Key::Character("r" | "R") => {
                if let Some(photo) = self.current_photo() {
                    reveal_in_file_manager(&photo.path);
                }
            }
            _ => {}
        }

        Task::none()
    }

    /// Diffs the set of images that should be resident against what is currently
    /// requested, issuing new loads and cancelling/unloading everything else.
    fn refresh_images(&mut self) -> Task<Message> {
        let Some(pipeline) = &self.image_pipeline else {
            return Task::none();
        };

        let desired = self.desired_requests();
        let desired_ids: std::collections::HashSet<PhotoId> =
            desired.iter().map(|request| request.photo_id).collect();

        for request in &desired {
            let already = self.requested.get(&request.photo_id);
            if already != Some(&request.target_size) {
                match pipeline.request(request.clone()) {
                    Ok(()) => {
                        self.requested.insert(request.photo_id, request.target_size);
                        // A fresh request is a fresh attempt; clear any prior
                        // failure so the UI stops surfacing a stale error.
                        self.failed.remove(&request.photo_id);
                    }
                    // Leave it un-tracked so the next refresh retries instead
                    // of pinning a request that never entered the queue.
                    Err(error) => debug!(%error, "thumbnail request was not queued"),
                }
            }
        }

        let stale: Vec<PhotoId> = self
            .requested
            .keys()
            .copied()
            .filter(|id| !desired_ids.contains(id))
            .collect();
        for id in stale {
            pipeline.cancel(id);
            self.requested.remove(&id);
            self.gpu_images.remove(&id);
            self.failed.remove(&id);
            self.image_appeared.remove(&id);
            self.ambient_colors.remove(&id);
        }

        Task::none()
    }

    fn desired_requests(&self) -> Vec<ImageRequest> {
        match self.screen {
            Screen::Library => {
                let metrics = self.grid_metrics();
                let indices = self.moment_layout().map_or_else(
                    || {
                        self.gallery_layout()
                            .visible_indices(self.library_scroll, metrics.viewport_height)
                    },
                    |layout| layout.visible_indices(self.library_scroll, metrics.viewport_height),
                );
                // Decode at 2× for crisp tiles, bucketed to powers of two so
                // dragging the size slider reuses decodes instead of
                // re-rendering every visible thumbnail per tick.
                let want = (self.thumbnail_size * 2.0).clamp(64.0, 4096.0);
                let mut edge: u32 = 128;
                while (edge as f32) < want && edge < 4096 {
                    edge *= 2;
                }
                let thumb = [edge, edge];
                let mut requests: Vec<ImageRequest> = indices
                    .into_iter()
                    .filter_map(|index| {
                        let id = self.display_order.get(index)?;
                        let photo = self.photos_by_id.get(id)?;
                        Some(ImageRequest {
                            photo_id: *id,
                            path: photo.path.clone(),
                            target_size: thumb,
                            priority: LoadPriority::Visible,
                            recipe: photo.edit_recipe.clone(),
                        })
                    })
                    .collect();
                // Keep filmstrip tray thumbnails resident.
                for id in self.tray.iter().take(ui::grid::TRAY_VISIBLE) {
                    if requests.iter().any(|request| request.photo_id == *id) {
                        continue;
                    }
                    if let Some(photo) = self.photos_by_id.get(id) {
                        requests.push(ImageRequest {
                            photo_id: *id,
                            path: photo.path.clone(),
                            target_size: [112, 112],
                            priority: LoadPriority::Visible,
                            recipe: photo.edit_recipe.clone(),
                        });
                    }
                }
                requests
            }
            Screen::Viewer => {
                let target = self.viewer_target();
                // Neighbors open at fit zoom, so preloading them at the
                // zoom-boosted size would waste decode time and GPU memory.
                let adjacent_target = self.viewer_target_with_boost(FIT_ZOOM);
                let mut requests = Vec::new();
                let last = self.display_order.len().saturating_sub(1);
                for (offset, priority) in [
                    (0_isize, LoadPriority::Current),
                    (1, LoadPriority::Adjacent),
                    (-1, LoadPriority::Adjacent),
                ] {
                    let index = self.viewer_index as isize + offset;
                    if index < 0 || index as usize > last {
                        continue;
                    }
                    if let Some(id) = self.display_order.get(index as usize)
                        && let Some(photo) = self.photos_by_id.get(id)
                    {
                        requests.push(ImageRequest {
                            photo_id: *id,
                            path: photo.path.clone(),
                            target_size: if offset == 0 { target } else { adjacent_target },
                            priority,
                            recipe: if self.edit_mode && offset == 0 {
                                self.edit_draft.clone()
                            } else {
                                photo.edit_recipe.clone()
                            },
                        });
                    }
                }
                requests
            }
        }
    }

    fn viewer_target(&self) -> [u32; 2] {
        self.viewer_target_with_boost(self.viewer_zoom)
    }

    fn viewer_target_with_boost(&self, zoom: f32) -> [u32; 2] {
        // Request more pixels when zoomed in so high magnification stays
        // sharp. The boost quantizes to powers of two and the base size to
        // 256px steps: every wheel tick used to shift the target a little,
        // and each shift is a full re-decode of the original.
        let boost = if zoom <= FIT_ZOOM {
            1.0
        } else {
            2.0_f32.powi(zoom.clamp(FIT_ZOOM, 8.0).log2().ceil() as i32)
        };
        let quantized = |extent: f32| {
            (((extent * 1.25 * boost) / 256.0).ceil() * 256.0).clamp(256.0, 8192.0) as u32
        };
        [
            quantized(self.window_size.width.max(1280.0)),
            quantized(self.window_size.height.max(800.0)),
        ]
    }

    /// Rebuilds the lookup and active Library/Folder projection. Hidden photos
    /// are excluded everywhere except the explicit Hidden/Rejected section.
    fn rebuild_index(&mut self) {
        self.rebuild_records();
        self.rebuild_display();
    }

    /// Rebuilds the id lookup and precomputed search text. Only needed when
    /// the snapshot itself changes — search/filter/sort changes reuse these.
    fn rebuild_records(&mut self) {
        self.photos_by_id = self
            .snapshot
            .photos
            .iter()
            .map(|photo| (photo.id, photo.clone()))
            .collect();
        let mut album_terms = HashMap::<PhotoId, Vec<&str>>::new();
        for album in &self.snapshot.albums {
            for photo_id in &album.photo_ids {
                album_terms
                    .entry(*photo_id)
                    .or_default()
                    .push(album.name.as_str());
            }
        }
        self.search_blobs = self
            .snapshot
            .photos
            .iter()
            .map(|photo| {
                let related = album_terms
                    .get(&photo.id)
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                (photo.id, search_blob(photo, related))
            })
            .collect();
    }

    /// Refreshes one photo's lookup entry and search text after an in-place
    /// snapshot mutation (star, caption, edit recipe) without re-cloning the
    /// whole library.
    fn patch_record(&mut self, photo_id: PhotoId) {
        let Some(photo) = self
            .snapshot
            .photos
            .iter()
            .find(|photo| photo.id == photo_id)
        else {
            self.photos_by_id.remove(&photo_id);
            self.search_blobs.remove(&photo_id);
            return;
        };
        let related = self
            .snapshot
            .albums
            .iter()
            .filter(|album| album.photo_ids.contains(&photo_id))
            .map(|album| album.name.as_str())
            .collect::<Vec<_>>();
        self.search_blobs
            .insert(photo_id, search_blob(photo, &related));
        self.photos_by_id.insert(photo_id, photo.clone());
    }

    /// Recomputes the visible ordering from the prebuilt records. This is the
    /// per-keystroke path, so it never clones records or re-tokenizes per
    /// photo.
    fn rebuild_display(&mut self) {
        let tokens = self
            .search_query
            .split_whitespace()
            .map(str::to_lowercase)
            .collect::<Vec<_>>();
        let matches_query = |blobs: &HashMap<PhotoId, String>, id: PhotoId| {
            tokens.is_empty()
                || blobs
                    .get(&id)
                    .is_some_and(|blob| blob_matches(blob, &tokens))
        };

        let display = if let Some(album_id) = self.selected_album {
            self.snapshot
                .albums
                .iter()
                .find(|album| album.id == album_id)
                .map(|album| {
                    album
                        .photo_ids
                        .iter()
                        .copied()
                        .filter(|id| {
                            self.photos_by_id.get(id).is_some_and(|photo| {
                                !photo.curation.hidden
                                    && self.library_filter.matches(photo)
                                    && matches_query(&self.search_blobs, *id)
                            })
                        })
                        .collect()
                })
                .unwrap_or_default()
        } else {
            let recent_cutoff = unix_now().saturating_sub(RECENT_DAYS * 24 * 60 * 60);
            let mut photos = self
                .snapshot
                .photos
                .iter()
                .filter(|photo| {
                    let source_matches = if let Some(root_id) = self.selected_root {
                        photo.root_id == root_id && !photo.curation.hidden
                    } else {
                        match self.library_section {
                            LibrarySection::AllPhotos => !photo.curation.hidden,
                            LibrarySection::RecentlyAdded => {
                                !photo.curation.hidden && photo.indexed_at >= recent_cutoff
                            }
                            LibrarySection::Starred => {
                                !photo.curation.hidden && photo.curation.starred
                            }
                            LibrarySection::Hidden => photo.curation.hidden,
                        }
                    };
                    source_matches
                        && self.library_filter.matches(photo)
                        && matches_query(&self.search_blobs, photo.id)
                })
                .collect::<Vec<_>>();
            photos.sort_by(|left, right| match self.sort_order {
                SortOrder::CaptureDate => library_timestamp(right)
                    .cmp(&library_timestamp(left))
                    .then_with(|| left.path.cmp(&right.path)),
                SortOrder::RecentlyAdded => right
                    .indexed_at
                    .cmp(&left.indexed_at)
                    .then_with(|| left.path.cmp(&right.path)),
                SortOrder::Filename => left
                    .path
                    .file_name()
                    .cmp(&right.path.file_name())
                    .then_with(|| left.path.cmp(&right.path)),
                SortOrder::FolderOrder => left.path.cmp(&right.path),
            });
            photos.into_iter().map(|photo| photo.id).collect()
        };

        self.display_order = display;
        self.tray.retain(|id| self.photos_by_id.contains_key(id));
        if self.viewer_index >= self.display_order.len() {
            self.viewer_index = self.display_order.len().saturating_sub(1);
        }
        self.invalidate_layout_cache();
    }

    fn invalidate_layout_cache(&mut self) {
        self.layout_revision = self.layout_revision.wrapping_add(1);
        *self.layout_cache.get_mut() = LayoutCache::default();
    }

    fn update_window_settings(&mut self, event: window::Event) {
        match event {
            window::Event::Moved(Point { x, y }) => {
                self.settings.window.x = Some(x);
                self.settings.window.y = Some(y);
            }
            window::Event::Resized(iced::Size { width, height }) => {
                self.settings.window.width = width;
                self.settings.window.height = height;
                self.window_size = iced::Size::new(width, height);
            }
            _ => {}
        }
    }

    fn reload_catalog(&self) -> Task<Message> {
        let catalog = self.catalog.clone();
        Task::perform(
            async move {
                match catalog.execute(CatalogCommand::LoadSnapshot) {
                    Ok(CatalogEvent::SnapshotLoaded(snapshot)) => Ok(snapshot),
                    Ok(_) => Err("catalog returned an unexpected response".to_owned()),
                    Err(error) => Err(error.to_string()),
                }
            },
            Message::CatalogLoaded,
        )
    }

    fn save_curation(&self, command: CatalogCommand) -> Task<Message> {
        let catalog = self.catalog.clone();
        Task::perform(
            async move {
                match catalog.execute(command) {
                    Ok(CatalogEvent::CurationUpdated { photo_id, curation }) => {
                        Ok((photo_id, curation))
                    }
                    Ok(_) => Err("catalog returned an unexpected response".to_owned()),
                    Err(error) => Err(error.to_string()),
                }
            },
            Message::CurationSaved,
        )
    }

    fn save_edit(&self, command: CatalogCommand) -> Task<Message> {
        let catalog = self.catalog.clone();
        Task::perform(
            async move {
                match catalog.execute(command) {
                    Ok(CatalogEvent::EditRecipeUpdated { photo_id, recipe }) => {
                        Ok((photo_id, recipe))
                    }
                    Ok(_) => Err("catalog returned an unexpected response".to_owned()),
                    Err(error) => Err(error.to_string()),
                }
            },
            Message::EditSaved,
        )
    }

    fn preview_edit(&mut self) -> Task<Message> {
        if let Some(photo_id) = self.current_photo().map(|photo| photo.id) {
            self.requested.remove(&photo_id);
            self.gpu_images.remove(&photo_id);
        }
        self.refresh_images()
    }

    fn mutate_album(&self, command: CatalogCommand) -> Task<Message> {
        let catalog = self.catalog.clone();
        Task::perform(
            async move {
                catalog
                    .execute(command)
                    .map(|event| match event {
                        CatalogEvent::AlbumCreated(album) => {
                            format!("Created album “{}”", album.name)
                        }
                        CatalogEvent::AlbumRenamed(album) => {
                            format!("Renamed album to “{}”", album.name)
                        }
                        CatalogEvent::AlbumDeleted(_) => "Deleted album".to_owned(),
                        CatalogEvent::AlbumsReordered => "Reordered albums".to_owned(),
                        CatalogEvent::AlbumMembershipUpdated(album) => {
                            format!(
                                "Updated “{}” ({} photos)",
                                album.name,
                                album.photo_ids.len()
                            )
                        }
                        _ => "Updated album".to_owned(),
                    })
                    .map_err(|error| error.to_string())
            },
            Message::AlbumMutationFinished,
        )
    }

    fn export_items(&self, source: &ExportSource) -> Vec<ExportItem> {
        let ids: Vec<PhotoId> = match source {
            ExportSource::Album(album_id) => self
                .snapshot
                .albums
                .iter()
                .find(|album| album.id == *album_id)
                .map(|album| album.photo_ids.clone())
                .unwrap_or_default(),
            ExportSource::Tray => self.tray.clone(),
            ExportSource::Current(photo_id) => vec![*photo_id],
            ExportSource::Visible => self.display_order.clone(),
        };
        ids.into_iter()
            .filter_map(|id| {
                self.photos_by_id.get(&id).map(|photo| ExportItem {
                    path: photo.path.clone(),
                    recipe: photo.edit_recipe.clone(),
                })
            })
            .collect()
    }

    fn sync_caption_draft(&mut self) {
        self.caption_draft = self
            .current_photo()
            .and_then(|photo| photo.curation.caption.clone())
            .unwrap_or_default();
    }

    fn sync_edit_draft(&mut self) {
        self.edit_draft = self
            .current_photo()
            .map(|photo| photo.edit_recipe.clone())
            .unwrap_or_default();
    }

    fn sync_root_settings(&mut self) {
        self.settings.library_roots = self
            .snapshot
            .roots
            .iter()
            .map(|root| root.path.clone())
            .collect();
        if let Err(error) = self.settings_store.save(&self.settings) {
            error!(%error, "could not persist library roots");
        }
    }
}

/// Cheap sampled average of a decoded RGBA buffer, for the ambient tint.
fn average_color(rgba: &[u8]) -> Color {
    let pixels = rgba.len() / 4;
    if pixels == 0 {
        return ui::style::PAPER;
    }
    let step = (pixels / 96).max(1);
    let (mut r, mut g, mut b, mut samples) = (0_u32, 0_u32, 0_u32, 0_u32);
    let mut index = 0;
    while index < pixels {
        let at = index * 4;
        r += rgba[at] as u32;
        g += rgba[at + 1] as u32;
        b += rgba[at + 2] as u32;
        samples += 1;
        index += step;
    }
    Color::from_rgb8(
        (r / samples) as u8,
        (g / samples) as u8,
        (b / samples) as u8,
    )
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs().min(i64::MAX as u64) as i64)
}

fn library_timestamp(photo: &PhotoRecord) -> i64 {
    photo.capture_date.unwrap_or_else(|| {
        if photo.modified_ns > 0 {
            photo.modified_ns.div_euclid(1_000_000_000)
        } else {
            photo.indexed_at
        }
    })
}

fn initialize_catalog(
    catalog: CatalogWorker,
    settings_roots: Vec<PathBuf>,
) -> Result<CatalogSnapshot, String> {
    for root in settings_roots {
        catalog
            .execute(CatalogCommand::AddRoot(root))
            .map_err(|error| error.to_string())?;
    }
    match catalog.execute(CatalogCommand::LoadSnapshot) {
        Ok(CatalogEvent::SnapshotLoaded(snapshot)) => Ok(snapshot),
        Ok(_) => Err("catalog returned an unexpected response".to_owned()),
        Err(error) => Err(error.to_string()),
    }
}

/// Opens the platform file manager focused on the original file. Never modifies
/// the file; this is a read-only "reveal" like Finder's "Show in Finder".
fn reveal_in_file_manager(path: &std::path::Path) {
    let result = if cfg!(target_os = "macos") {
        Command::new("open").arg("-R").arg(path).spawn()
    } else if cfg!(target_os = "windows") {
        Command::new("explorer")
            .arg(format!("/select,{}", path.display()))
            .spawn()
    } else {
        let target = path.parent().unwrap_or(path);
        Command::new("xdg-open").arg(target).spawn()
    };

    if let Err(error) = result {
        error!(%error, path = %path.display(), "could not reveal original file");
    }
}

/// Best-effort copy of a photo for the system pasteboard.
///
/// On macOS, places a file reference on the clipboard (Finder-style paste).
/// Elsewhere (and as fallback) the caller also writes the path as text.
fn copy_photo_to_clipboard(path: &std::path::Path) -> Result<String, String> {
    if !path.is_file() {
        return Err("file is missing".to_owned());
    }

    #[cfg(target_os = "macos")]
    {
        // Escape backslashes and quotes for AppleScript string literals.
        let escaped = path
            .display()
            .to_string()
            .replace('\\', "\\\\")
            .replace('"', "\\\"");
        let script = format!("set the clipboard to (POSIX file \"{escaped}\")");
        let status = Command::new("osascript")
            .arg("-e")
            .arg(script)
            .status()
            .map_err(|error| error.to_string())?;
        if status.success() {
            Ok("Copied file".to_owned())
        } else {
            Err("osascript failed".to_owned())
        }
    }

    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
        Ok("Copied path".to_owned())
    }
}
