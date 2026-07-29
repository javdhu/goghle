#![allow(dead_code)]

use std::{
    cell::RefCell,
    collections::{HashMap, hash_map::DefaultHasher},
    fs,
    hash::{Hash, Hasher},
    io::{self, Cursor},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender, TrySendError},
    },
    thread::{self, JoinHandle},
    time::UNIX_EPOCH,
};

use fast_image_resize::{
    FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer, images::Image as ResizeImage,
};
use iced::{Task, widget::image as iced_image};
use moka::sync::Cache;
use nom_exif::{Exif, ExifDateTime, ExifTag, MediaParser, MediaSource};
use tempfile::NamedTempFile;
use thiserror::Error;
use tracing::{debug, warn};

use crate::{
    catalog::PhotoId,
    edits::{EditRecipe, apply_recipe},
};

const DEFAULT_MEMORY_BYTES: u64 = 256 * 1024 * 1024;
const DEFAULT_QUEUE_CAPACITY: usize = 256;
const DEFAULT_RESULT_CAPACITY: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LoadPriority {
    Background,
    Adjacent,
    Visible,
    Current,
}

#[derive(Debug, Clone)]
pub struct ImageRequest {
    pub photo_id: PhotoId,
    pub path: PathBuf,
    /// Bounding box for the decoded result. The aspect ratio is preserved.
    pub target_size: [u32; 2],
    pub priority: LoadPriority,
    pub recipe: EditRecipe,
}

#[derive(Debug, Clone)]
pub struct DecodedImage {
    pub photo_id: PhotoId,
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

impl DecodedImage {
    pub fn handle(&self) -> iced_image::Handle {
        iced_image::Handle::from_rgba(self.width, self.height, self.rgba.clone())
    }

    /// Uploads the RGBA buffer through Iced. Holding the returned allocation
    /// keeps the renderer resource ready for the next frame.
    pub fn allocate(self: Arc<Self>) -> Task<GpuImageResult> {
        let photo_id = self.photo_id;
        let handle = self.handle();

        iced_image::allocate(handle).map(move |result| match result {
            Ok(allocation) => GpuImageResult::Ready {
                photo_id,
                allocation,
            },
            Err(error) => GpuImageResult::Failed {
                photo_id,
                error: error.to_string(),
            },
        })
    }
}

#[derive(Debug, Clone)]
pub enum GpuImageResult {
    Ready {
        photo_id: PhotoId,
        allocation: iced_image::Allocation,
    },
    Failed {
        photo_id: PhotoId,
        error: String,
    },
}

#[derive(Debug, Clone)]
pub enum ImagePipelineEvent {
    Ready(Arc<DecodedImage>),
    Failed {
        photo_id: PhotoId,
        error: ImagePipelineError,
    },
}

impl ImagePipelineEvent {
    pub fn photo_id(&self) -> PhotoId {
        match self {
            Self::Ready(image) => image.photo_id,
            Self::Failed { photo_id, .. } => *photo_id,
        }
    }
}

#[derive(Debug, Clone, Error)]
pub enum ImagePipelineError {
    #[error("image target dimensions must be non-zero")]
    InvalidTargetSize,
    #[error("the image request queue is full")]
    QueueFull,
    #[error("image pipeline is shutting down")]
    ShuttingDown,
    #[error("could not read image: {0}")]
    Io(String),
    #[error("unsupported or corrupt image: {0}")]
    Decode(String),
    #[error("could not resize image: {0}")]
    Resize(String),
}

pub trait DecodeBackend: Send + Sync + 'static {
    fn decode(&self, path: &Path) -> Result<DecodedPixels, ImagePipelineError>;
}

#[derive(Debug)]
pub struct DecodedPixels {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ImageMetadata {
    pub width: u32,
    pub height: u32,
    pub capture_date: Option<i64>,
    pub orientation: Option<u16>,
    /// Decimal degrees from embedded EXIF. Both values are either present or absent.
    pub gps_latitude: Option<f64>,
    pub gps_longitude: Option<f64>,
}

/// Reads catalog metadata without changing the source file. Invalid images
/// return a decode error so callers can keep the file with unknown metadata.
///
/// Both the dimension probe and the EXIF parse stream from the file header;
/// the file is never read in full. This keeps folder scans IO-light.
pub fn probe_image(path: &Path) -> Result<ImageMetadata, ImagePipelineError> {
    let reader = image::ImageReader::open(path)
        .map_err(io_error)?
        .with_guessed_format()
        .map_err(io_error)?;
    let (mut width, mut height) = reader
        .into_dimensions()
        .map_err(|error| ImagePipelineError::Decode(error.to_string()))?;
    let (orientation, capture_date, gps_latitude, gps_longitude) = exif_metadata(path);
    if matches!(orientation, Some(5..=8)) {
        std::mem::swap(&mut width, &mut height);
    }
    Ok(ImageMetadata {
        width,
        height,
        capture_date,
        orientation,
        gps_latitude,
        gps_longitude,
    })
}

/// Pure-Rust decoder for JPEG, PNG, WebP, GIF (first frame), TIFF, and AVIF.
#[derive(Debug, Default)]
pub struct ImageRsBackend;

impl DecodeBackend for ImageRsBackend {
    fn decode(&self, path: &Path) -> Result<DecodedPixels, ImagePipelineError> {
        // Orientation comes from a streaming header parse (page-cache hit);
        // copying the whole file a second time for EXIF was pure waste.
        let orientation = exif_metadata(path).0.unwrap_or(1);
        let bytes = fs::read(path).map_err(io_error)?;
        let decoded = image::load_from_memory(&bytes)
            .map_err(|error| ImagePipelineError::Decode(error.to_string()))?;
        let oriented = apply_orientation(decoded, orientation);
        let rgba = oriented.into_rgba8();
        let (width, height) = rgba.dimensions();

        Ok(DecodedPixels {
            rgba: rgba.into_raw(),
            width,
            height,
        })
    }
}

#[derive(Debug, Clone)]
pub struct ImagePipelineConfig {
    pub cache_dir: PathBuf,
    pub memory_capacity_bytes: u64,
    pub queue_capacity: usize,
    pub result_capacity: usize,
    pub worker_count: usize,
}

impl ImagePipelineConfig {
    pub fn new(cache_dir: impl Into<PathBuf>) -> Self {
        Self {
            cache_dir: cache_dir.into().join("thumbnails"),
            memory_capacity_bytes: DEFAULT_MEMORY_BYTES,
            queue_capacity: DEFAULT_QUEUE_CAPACITY,
            result_capacity: DEFAULT_RESULT_CAPACITY,
            worker_count: thread::available_parallelism()
                .map(|count| count.get().saturating_sub(1).clamp(1, 4))
                .unwrap_or(2),
        }
    }
}

pub trait ImagePipeline: Send + Sync + 'static {
    fn request(&self, request: ImageRequest) -> Result<(), ImagePipelineError>;
    fn cancel(&self, photo_id: PhotoId);
    fn try_next(&self) -> Option<ImagePipelineEvent>;
}

pub struct Pipeline {
    queue: Arc<WorkQueue>,
    epochs: Arc<Mutex<HashMap<PhotoId, u64>>>,
    memory: Cache<CacheKey, Arc<DecodedImage>>,
    results_tx: SyncSender<ImagePipelineEvent>,
    results_rx: Mutex<Receiver<ImagePipelineEvent>>,
    next_sequence: AtomicU64,
    stopping: Arc<AtomicBool>,
    workers: Vec<JoinHandle<()>>,
}

impl Pipeline {
    pub fn new(config: ImagePipelineConfig) -> Result<Self, ImagePipelineError> {
        Self::with_backend(config, Arc::new(ImageRsBackend))
    }

    pub fn with_backend(
        config: ImagePipelineConfig,
        backend: Arc<dyn DecodeBackend>,
    ) -> Result<Self, ImagePipelineError> {
        fs::create_dir_all(&config.cache_dir).map_err(io_error)?;

        let memory = Cache::builder()
            .max_capacity(config.memory_capacity_bytes)
            .weigher(|_, image: &Arc<DecodedImage>| image.rgba.len().try_into().unwrap_or(u32::MAX))
            .build();
        let queue = Arc::new(WorkQueue::new(config.queue_capacity.max(1)));
        let epochs = Arc::new(Mutex::new(HashMap::new()));
        let stopping = Arc::new(AtomicBool::new(false));
        let (results_tx, results_rx) = mpsc::sync_channel(config.result_capacity.max(1));
        let worker_count = config.worker_count.max(1);
        let mut workers = Vec::with_capacity(worker_count);

        for index in 0..worker_count {
            let context = WorkerContext {
                queue: Arc::clone(&queue),
                epochs: Arc::clone(&epochs),
                memory: memory.clone(),
                results: results_tx.clone(),
                backend: Arc::clone(&backend),
                disk: DiskCache::new(config.cache_dir.clone()),
                stopping: Arc::clone(&stopping),
            };
            let worker = thread::Builder::new()
                .name(format!("image-decode-{index}"))
                .spawn(move || worker_loop(context))
                .map_err(io_error)?;
            workers.push(worker);
        }

        Ok(Self {
            queue,
            epochs,
            memory,
            results_tx,
            results_rx: Mutex::new(results_rx),
            next_sequence: AtomicU64::new(0),
            stopping,
            workers,
        })
    }

    pub fn memory_entry_count(&self) -> u64 {
        self.memory.entry_count()
    }
}

impl ImagePipeline for Pipeline {
    fn request(&self, request: ImageRequest) -> Result<(), ImagePipelineError> {
        if request.target_size.contains(&0) {
            return Err(ImagePipelineError::InvalidTargetSize);
        }
        if self.stopping.load(Ordering::Acquire) {
            return Err(ImagePipelineError::ShuttingDown);
        }

        let key = CacheKey::for_request(&request)?;
        let epoch = {
            let mut epochs = self
                .epochs
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let epoch = epochs.entry(request.photo_id).or_default();
            *epoch = epoch.wrapping_add(1);
            *epoch
        };

        if let Some(image) = self.memory.get(&key) {
            let _ = self.results_tx.try_send(ImagePipelineEvent::Ready(image));
            return Ok(());
        }

        // A newer request for a photo supersedes queued work for older sizes
        // or priorities. An already-running decode is suppressed by its epoch.
        self.queue.remove(request.photo_id);
        let item = WorkItem {
            request,
            key,
            epoch,
            sequence: self.next_sequence.fetch_add(1, Ordering::Relaxed),
        };
        self.queue.push(item)
    }

    fn cancel(&self, photo_id: PhotoId) {
        {
            let mut epochs = self
                .epochs
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let epoch = epochs.entry(photo_id).or_default();
            *epoch = epoch.wrapping_add(1);
        }
        self.queue.remove(photo_id);
    }

    fn try_next(&self) -> Option<ImagePipelineEvent> {
        self.results_rx
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .try_recv()
            .ok()
    }
}

impl Drop for Pipeline {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        self.queue.wake_all();
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct CacheKey {
    path_hash: u64,
    source_len: u64,
    source_modified_ns: u128,
    target_size: [u32; 2],
    recipe_hash: u64,
}

impl CacheKey {
    fn for_request(request: &ImageRequest) -> Result<Self, ImagePipelineError> {
        let metadata = fs::metadata(&request.path).map_err(io_error)?;
        let mut hasher = DefaultHasher::new();
        request.path.hash(&mut hasher);
        let modified = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |duration| duration.as_nanos());

        Ok(Self {
            path_hash: hasher.finish(),
            source_len: metadata.len(),
            source_modified_ns: modified,
            target_size: request.target_size,
            recipe_hash: recipe_fingerprint(&request.recipe),
        })
    }

    fn filename(&self) -> String {
        let mut hasher = DefaultHasher::new();
        self.hash(&mut hasher);
        format!("{:016x}.thumb", hasher.finish())
    }
}

/// Stable hash of a recipe's rendered effect. This runs on the UI thread for
/// every image request, so it hashes field bits directly instead of paying for
/// a JSON serialization round-trip.
fn recipe_fingerprint(recipe: &EditRecipe) -> u64 {
    let mut hasher = DefaultHasher::new();
    recipe.version.hash(&mut hasher);
    recipe.quarter_turns.hash(&mut hasher);
    match recipe.crop {
        Some(crop) => {
            1_u8.hash(&mut hasher);
            crop.x.to_bits().hash(&mut hasher);
            crop.y.to_bits().hash(&mut hasher);
            crop.width.to_bits().hash(&mut hasher);
            crop.height.to_bits().hash(&mut hasher);
        }
        None => 0_u8.hash(&mut hasher),
    }
    recipe.exposure.to_bits().hash(&mut hasher);
    recipe.contrast.to_bits().hash(&mut hasher);
    recipe.warmth.to_bits().hash(&mut hasher);
    recipe.saturation.to_bits().hash(&mut hasher);
    recipe.auto_fix.hash(&mut hasher);
    hasher.finish()
}

struct WorkItem {
    request: ImageRequest,
    key: CacheKey,
    epoch: u64,
    sequence: u64,
}

struct QueueState {
    pending: Vec<WorkItem>,
}

struct WorkQueue {
    state: Mutex<QueueState>,
    ready: Condvar,
    capacity: usize,
}

impl WorkQueue {
    fn new(capacity: usize) -> Self {
        Self {
            state: Mutex::new(QueueState {
                pending: Vec::with_capacity(capacity),
            }),
            ready: Condvar::new(),
            capacity,
        }
    }

    fn push(&self, item: WorkItem) -> Result<(), ImagePipelineError> {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());

        if state.pending.len() == self.capacity {
            let lowest = state
                .pending
                .iter()
                .enumerate()
                .min_by_key(|(_, queued)| (queued.request.priority, queued.sequence))
                .map(|(index, queued)| (index, queued.request.priority));

            match lowest {
                Some((index, priority)) if item.request.priority > priority => {
                    state.pending.swap_remove(index);
                }
                _ => return Err(ImagePipelineError::QueueFull),
            }
        }

        state.pending.push(item);
        self.ready.notify_one();
        Ok(())
    }

    fn pop(&self, stopping: &AtomicBool) -> Option<WorkItem> {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        loop {
            if stopping.load(Ordering::Acquire) {
                return None;
            }
            if let Some((index, _)) =
                state.pending.iter().enumerate().max_by_key(|(_, item)| {
                    (item.request.priority, std::cmp::Reverse(item.sequence))
                })
            {
                return Some(state.pending.swap_remove(index));
            }
            state = self
                .ready
                .wait(state)
                .unwrap_or_else(|error| error.into_inner());
        }
    }

    fn remove(&self, photo_id: PhotoId) {
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .pending
            .retain(|item| item.request.photo_id != photo_id);
    }

    fn wake_all(&self) {
        self.ready.notify_all();
    }
}

struct WorkerContext {
    queue: Arc<WorkQueue>,
    epochs: Arc<Mutex<HashMap<PhotoId, u64>>>,
    memory: Cache<CacheKey, Arc<DecodedImage>>,
    results: SyncSender<ImagePipelineEvent>,
    backend: Arc<dyn DecodeBackend>,
    disk: DiskCache,
    stopping: Arc<AtomicBool>,
}

fn worker_loop(context: WorkerContext) {
    while let Some(item) = context.queue.pop(&context.stopping) {
        if !is_current(&context.epochs, item.request.photo_id, item.epoch) {
            continue;
        }

        let cached = match context.disk.read(&item.key, item.request.photo_id) {
            Ok(cached) => cached,
            Err(error) => {
                debug!(%error, "could not read disk thumbnail; decoding original");
                None
            }
        };
        let result = match cached {
            Some(image) => Ok(image),
            None => decode_thumbnail(&*context.backend, &item.request).map(Arc::new),
        };

        if !is_current(&context.epochs, item.request.photo_id, item.epoch) {
            continue;
        }

        let event = match result {
            Ok(image) => {
                context.memory.insert(item.key.clone(), Arc::clone(&image));
                if let Err(error) = context.disk.write(&item.key, &image) {
                    debug!(%error, "could not persist thumbnail cache entry");
                }
                ImagePipelineEvent::Ready(image)
            }
            Err(error) => ImagePipelineEvent::Failed {
                photo_id: item.request.photo_id,
                error,
            },
        };

        match context.results.try_send(event) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                debug!("dropping image result because the bounded result queue is full");
            }
            Err(TrySendError::Disconnected(_)) => break,
        }
    }
}

fn is_current(epochs: &Mutex<HashMap<PhotoId, u64>>, photo_id: PhotoId, epoch: u64) -> bool {
    epochs
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .get(&photo_id)
        .is_some_and(|current| *current == epoch)
}

fn decode_thumbnail(
    backend: &dyn DecodeBackend,
    request: &ImageRequest,
) -> Result<DecodedImage, ImagePipelineError> {
    let source = backend.decode(&request.path)?;
    if source.width == 0 || source.height == 0 {
        return Err(ImagePipelineError::Decode(
            "decoder returned empty dimensions".to_owned(),
        ));
    }
    let source_image = image::RgbaImage::from_raw(source.width, source.height, source.rgba)
        .ok_or_else(|| {
            ImagePipelineError::Decode("decoder returned invalid RGBA data".to_owned())
        })?;
    let rendered = apply_recipe(
        image::DynamicImage::ImageRgba8(source_image),
        &request.recipe,
    )
    .into_rgba8();
    let (source_width, source_height) = rendered.dimensions();
    let [width, height] = fitted_size(
        source_width,
        source_height,
        request.target_size[0],
        request.target_size[1],
    );

    let rgba = if width == source_width && height == source_height {
        rendered.into_raw()
    } else {
        let source_image = ResizeImage::from_vec_u8(
            source_width,
            source_height,
            rendered.into_raw(),
            PixelType::U8x4,
        )
        .map_err(|error| ImagePipelineError::Resize(error.to_string()))?;
        let mut destination = ResizeImage::new(width, height, PixelType::U8x4);
        let options = ResizeOptions::new()
            .resize_alg(ResizeAlg::Convolution(FilterType::Lanczos3))
            .use_alpha(true);
        Resizer::new()
            .resize(&source_image, &mut destination, &options)
            .map_err(|error| ImagePipelineError::Resize(error.to_string()))?;
        destination.into_vec()
    };

    Ok(DecodedImage {
        photo_id: request.photo_id,
        rgba,
        width,
        height,
    })
}

/// Synchronously generates a thumbnail. The application uses the queued
/// pipeline; this entry point is useful for deterministic benchmarks and tools.
pub fn generate_thumbnail(
    path: &Path,
    target_size: [u32; 2],
) -> Result<DecodedPixels, ImagePipelineError> {
    if target_size.contains(&0) {
        return Err(ImagePipelineError::InvalidTargetSize);
    }
    let image = decode_thumbnail(
        &ImageRsBackend,
        &ImageRequest {
            photo_id: PhotoId(uuid::Uuid::nil()),
            path: path.to_owned(),
            target_size,
            priority: LoadPriority::Background,
            recipe: EditRecipe::default(),
        },
    )?;
    Ok(DecodedPixels {
        rgba: image.rgba,
        width: image.width,
        height: image.height,
    })
}

fn fitted_size(width: u32, height: u32, max_width: u32, max_height: u32) -> [u32; 2] {
    if width <= max_width && height <= max_height {
        return [width, height];
    }

    let width_scale = max_width as f64 / width as f64;
    let height_scale = max_height as f64 / height as f64;
    let scale = width_scale.min(height_scale);
    [
        ((width as f64 * scale).round() as u32).max(1),
        ((height as f64 * scale).round() as u32).max(1),
    ]
}

thread_local! {
    /// `MediaParser` reuses its internal buffers; one per worker thread avoids
    /// re-allocating them for every photo.
    static EXIF_PARSER: RefCell<MediaParser> = RefCell::new(MediaParser::new());
}

fn exif_metadata(path: &Path) -> (Option<u16>, Option<i64>, Option<f64>, Option<f64>) {
    // Streaming file source: nom-exif reads only the header segments it needs
    // instead of the whole image.
    let Ok(source) = MediaSource::open(path) else {
        return (None, None, None, None);
    };
    let Ok(iter) = EXIF_PARSER.with(|parser| parser.borrow_mut().parse_exif(source)) else {
        return (None, None, None, None);
    };
    let exif: Exif = iter.into();
    let orientation = exif
        .get(ExifTag::Orientation)
        .and_then(|value| value.as_u16())
        .filter(|value| (1..=8).contains(value));
    let capture_date = exif
        .get(ExifTag::DateTimeOriginal)
        .or_else(|| exif.get(ExifTag::CreateDate))
        .and_then(|value| value.as_datetime())
        .map(|date| match date {
            ExifDateTime::Aware(date) => date.timestamp(),
            ExifDateTime::Naive(date) => date.and_utc().timestamp(),
        });
    let has_complete_gps = [
        ExifTag::GPSLatitudeRef,
        ExifTag::GPSLatitude,
        ExifTag::GPSLongitudeRef,
        ExifTag::GPSLongitude,
    ]
    .into_iter()
    .all(|tag| exif.get(tag).is_some());
    let gps = has_complete_gps
        .then(|| exif.gps_info())
        .flatten()
        .and_then(|gps| {
            let latitude = gps.latitude_decimal()?;
            let longitude = gps.longitude_decimal()?;
            (latitude.is_finite()
                && longitude.is_finite()
                && (-90.0..=90.0).contains(&latitude)
                && (-180.0..=180.0).contains(&longitude))
            .then_some((latitude, longitude))
        });
    (
        orientation,
        capture_date,
        gps.map(|(latitude, _)| latitude),
        gps.map(|(_, longitude)| longitude),
    )
}

fn apply_orientation(mut image: image::DynamicImage, orientation: u16) -> image::DynamicImage {
    if let Ok(orientation) = u8::try_from(orientation)
        && let Some(orientation) = image::metadata::Orientation::from_exif(orientation)
    {
        image.apply_orientation(orientation);
    }
    image
}

#[derive(Clone)]
struct DiskCache {
    directory: PathBuf,
}

impl DiskCache {
    fn new(directory: PathBuf) -> Self {
        Self { directory }
    }

    fn read(
        &self,
        key: &CacheKey,
        photo_id: PhotoId,
    ) -> Result<Option<Arc<DecodedImage>>, ImagePipelineError> {
        let path = self.directory.join(key.filename());
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(io_error(error)),
        };
        // Entries are JPEG for opaque photos and PNG when alpha matters; the
        // format is sniffed from the payload.
        let decoded = match image::load_from_memory(&bytes) {
            Ok(decoded) => decoded.into_rgba8(),
            Err(error) => {
                warn!(%error, "discarding corrupt disk thumbnail");
                let _ = fs::remove_file(path);
                return Ok(None);
            }
        };
        let (width, height) = decoded.dimensions();
        Ok(Some(Arc::new(DecodedImage {
            photo_id,
            rgba: decoded.into_raw(),
            width,
            height,
        })))
    }

    fn write(&self, key: &CacheKey, image: &DecodedImage) -> Result<(), ImagePipelineError> {
        let destination = self.directory.join(key.filename());
        if destination.exists() {
            return Ok(());
        }

        // JPEG encodes several times faster than PNG (and decodes faster on
        // the next launch); fall back to PNG only when transparency matters.
        let opaque = image.rgba.chunks_exact(4).all(|pixel| pixel[3] == 0xff);
        let mut encoded = Vec::new();
        if opaque {
            let rgb: Vec<u8> = image
                .rgba
                .chunks_exact(4)
                .flat_map(|pixel| [pixel[0], pixel[1], pixel[2]])
                .collect();
            image::codecs::jpeg::JpegEncoder::new_with_quality(Cursor::new(&mut encoded), 88)
                .encode(&rgb, image.width, image.height, image::ExtendedColorType::Rgb8)
                .map_err(|error| ImagePipelineError::Decode(error.to_string()))?;
        } else {
            use image::ImageEncoder;
            image::codecs::png::PngEncoder::new(Cursor::new(&mut encoded))
                .write_image(
                    &image.rgba,
                    image.width,
                    image.height,
                    image::ExtendedColorType::Rgba8,
                )
                .map_err(|error| ImagePipelineError::Decode(error.to_string()))?;
        }

        let mut temporary = NamedTempFile::new_in(&self.directory).map_err(io_error)?;
        io::Write::write_all(&mut temporary, &encoded).map_err(io_error)?;
        match temporary.persist_noclobber(destination) {
            Ok(_) => Ok(()),
            Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
            Err(error) => Err(io_error(error.error)),
        }
    }
}

fn io_error(error: io::Error) -> ImagePipelineError {
    ImagePipelineError::Io(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::time::{Duration, Instant};

    #[test]
    fn fitted_size_preserves_aspect_ratio_and_avoids_upscale() {
        assert_eq!(fitted_size(4_000, 2_000, 400, 400), [400, 200]);
        assert_eq!(fitted_size(200, 100, 400, 400), [200, 100]);
        assert_eq!(fitted_size(1, 4_000, 1, 1), [1, 1]);
    }

    #[test]
    fn pipeline_decodes_and_resizes_png() {
        let directory = tempfile::tempdir().unwrap();
        let source_path = directory.path().join("source.png");
        ::image::RgbaImage::from_pixel(4, 2, ::image::Rgba([10, 20, 30, 255]))
            .save(&source_path)
            .unwrap();

        let mut config = ImagePipelineConfig::new(directory.path());
        config.worker_count = 1;
        let pipeline = Pipeline::new(config).unwrap();
        let photo_id = PhotoId(uuid::Uuid::new_v4());
        pipeline
            .request(ImageRequest {
                photo_id,
                path: source_path,
                target_size: [2, 2],
                priority: LoadPriority::Visible,
                recipe: EditRecipe::default(),
            })
            .unwrap();

        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if let Some(event) = pipeline.try_next() {
                let ImagePipelineEvent::Ready(image) = event else {
                    panic!("decode unexpectedly failed");
                };
                assert_eq!(image.photo_id, photo_id);
                assert_eq!([image.width, image.height], [2, 1]);
                assert_eq!(image.rgba.len(), 2 * 4);
                break;
            }
            assert!(Instant::now() < deadline, "timed out waiting for decode");
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn exif_orientation_and_capture_date_are_probed_and_applied() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("oriented.jpg");
        write_oriented_jpeg(&path);

        let metadata = probe_image(&path).unwrap();
        assert_eq!((metadata.width, metadata.height), (2, 3));
        assert_eq!(metadata.orientation, Some(6));
        assert_eq!(metadata.capture_date, Some(1_704_164_645));

        let decoded = ImageRsBackend.decode(&path).unwrap();
        assert_eq!((decoded.width, decoded.height), (2, 3));
        let upright =
            image::RgbaImage::from_raw(decoded.width, decoded.height, decoded.rgba).unwrap();
        let edited = apply_recipe(
            image::DynamicImage::ImageRgba8(upright),
            &EditRecipe {
                quarter_turns: 1,
                ..EditRecipe::default()
            },
        );
        assert_eq!(
            (edited.width(), edited.height()),
            (3, 2),
            "recipe rotation follows EXIF normalization"
        );
    }

    #[test]
    fn exif_gps_coordinates_are_probed_as_decimal_degrees() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("located.jpg");
        write_gps_jpeg(&path);

        let metadata = probe_image(&path).unwrap();
        assert_eq!(metadata.gps_latitude, Some(36.0));
        assert_eq!(metadata.gps_longitude, Some(-120.0));
    }

    #[test]
    fn corrupt_image_reports_decode_error() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("corrupt.jpg");
        fs::write(&path, b"not an image").unwrap();

        assert!(matches!(
            probe_image(&path),
            Err(ImagePipelineError::Decode(_))
        ));
        assert!(matches!(
            ImageRsBackend.decode(&path),
            Err(ImagePipelineError::Decode(_))
        ));
    }

    #[test]
    fn cache_key_changes_with_target_and_source_contents() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("source.png");
        fs::write(&path, b"one").unwrap();
        let request = ImageRequest {
            photo_id: PhotoId(uuid::Uuid::new_v4()),
            path: path.clone(),
            target_size: [100, 100],
            priority: LoadPriority::Visible,
            recipe: EditRecipe::default(),
        };
        let first = CacheKey::for_request(&request).unwrap();
        let mut resized = request.clone();
        resized.target_size = [200, 200];
        assert_ne!(first, CacheKey::for_request(&resized).unwrap());

        fs::write(&path, b"substantially different contents").unwrap();
        assert_ne!(first, CacheKey::for_request(&request).unwrap());
    }

    #[test]
    fn memory_cache_evicts_by_decoded_byte_weight() {
        let cache = Cache::builder()
            .max_capacity(16)
            .weigher(|_, image: &Arc<DecodedImage>| image.rgba.len() as u32)
            .build();
        for index in 0..3_u64 {
            cache.insert(
                CacheKey {
                    path_hash: index,
                    source_len: 1,
                    source_modified_ns: 1,
                    target_size: [1, 1],
                    recipe_hash: 0,
                },
                Arc::new(DecodedImage {
                    photo_id: PhotoId(uuid::Uuid::new_v4()),
                    rgba: vec![0; 12],
                    width: 1,
                    height: 3,
                }),
            );
        }
        cache.run_pending_tasks();
        assert!(cache.weighted_size() <= 16);
        assert!(cache.entry_count() <= 1);
    }

    fn write_oriented_jpeg(path: &Path) {
        let image = ::image::RgbImage::from_fn(3, 2, |x, y| {
            ::image::Rgb([(x * 50) as u8, (y * 80) as u8, 20])
        });
        let mut jpeg = Vec::new();
        ::image::DynamicImage::ImageRgb8(image)
            .write_to(&mut Cursor::new(&mut jpeg), ::image::ImageFormat::Jpeg)
            .unwrap();

        let mut tiff = Vec::new();
        tiff.extend_from_slice(b"II*\0\x08\0\0\0");
        tiff.extend_from_slice(&2_u16.to_le_bytes());
        tiff.extend_from_slice(&0x0112_u16.to_le_bytes());
        tiff.extend_from_slice(&3_u16.to_le_bytes());
        tiff.extend_from_slice(&1_u32.to_le_bytes());
        tiff.extend_from_slice(&6_u16.to_le_bytes());
        tiff.extend_from_slice(&0_u16.to_le_bytes());
        tiff.extend_from_slice(&0x8769_u16.to_le_bytes());
        tiff.extend_from_slice(&4_u16.to_le_bytes());
        tiff.extend_from_slice(&1_u32.to_le_bytes());
        tiff.extend_from_slice(&38_u32.to_le_bytes());
        tiff.extend_from_slice(&0_u32.to_le_bytes());
        tiff.extend_from_slice(&1_u16.to_le_bytes());
        tiff.extend_from_slice(&0x9003_u16.to_le_bytes());
        tiff.extend_from_slice(&2_u16.to_le_bytes());
        tiff.extend_from_slice(&20_u32.to_le_bytes());
        tiff.extend_from_slice(&56_u32.to_le_bytes());
        tiff.extend_from_slice(&0_u32.to_le_bytes());
        tiff.extend_from_slice(b"2024:01:02 03:04:05\0");

        let mut app1 = b"Exif\0\0".to_vec();
        app1.extend_from_slice(&tiff);
        let mut output = Vec::new();
        output.extend_from_slice(&jpeg[..2]);
        output.extend_from_slice(&[0xff, 0xe1]);
        output.extend_from_slice(&((app1.len() + 2) as u16).to_be_bytes());
        output.extend_from_slice(&app1);
        output.extend_from_slice(&jpeg[2..]);
        let mut file = fs::File::create(path).unwrap();
        file.write_all(&output).unwrap();
    }

    fn write_gps_jpeg(path: &Path) {
        let image = ::image::RgbImage::from_pixel(2, 2, ::image::Rgb([10, 20, 30]));
        let mut jpeg = Vec::new();
        ::image::DynamicImage::ImageRgb8(image)
            .write_to(&mut Cursor::new(&mut jpeg), ::image::ImageFormat::Jpeg)
            .unwrap();

        #[rustfmt::skip]
        let tiff = [
            b'I', b'I', 0x2a, 0x00, 0x08, 0x00, 0x00, 0x00,
            0x01, 0x00,
            0x25, 0x88, 0x04, 0x00, 0x01, 0x00, 0x00, 0x00, 0x1a, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00,
            0x05, 0x00,
            0x00, 0x00, 0x01, 0x00, 0x04, 0x00, 0x00, 0x00, 0x02, 0x03, 0x00, 0x00,
            0x01, 0x00, 0x02, 0x00, 0x02, 0x00, 0x00, 0x00, b'N', 0x00, 0x00, 0x00,
            0x02, 0x00, 0x05, 0x00, 0x03, 0x00, 0x00, 0x00, 0x5c, 0x00, 0x00, 0x00,
            0x03, 0x00, 0x02, 0x00, 0x02, 0x00, 0x00, 0x00, b'W', 0x00, 0x00, 0x00,
            0x04, 0x00, 0x05, 0x00, 0x03, 0x00, 0x00, 0x00, 0x74, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00,
            0x24, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
            0x78, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
        ];
        let mut app1 = b"Exif\0\0".to_vec();
        app1.extend_from_slice(&tiff);
        let mut output = Vec::new();
        output.extend_from_slice(&jpeg[..2]);
        output.extend_from_slice(&[0xff, 0xe1]);
        output.extend_from_slice(&((app1.len() + 2) as u16).to_be_bytes());
        output.extend_from_slice(&app1);
        output.extend_from_slice(&jpeg[2..]);
        fs::write(path, output).unwrap();
    }
}
