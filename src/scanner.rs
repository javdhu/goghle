#![allow(dead_code)]

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicI64, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use notify::RecursiveMode;
use notify_debouncer_mini::{DebounceEventResult, new_debouncer};
use thiserror::Error;
use walkdir::WalkDir;

use crate::catalog::{CatalogCommand, CatalogEvent, CatalogWorker, DiscoveredFile, FileStamp};
use crate::image_pipeline::probe_image;

const WRITE_BATCH_SIZE: usize = 128;
const WATCH_DEBOUNCE: Duration = Duration::from_millis(500);

static NEXT_SCAN_ID: AtomicI64 = AtomicI64::new(0);

#[derive(Debug, Clone)]
pub struct ScanRequest {
    pub root: PathBuf,
}

#[derive(Debug, Clone)]
pub enum ScanEvent {
    Started {
        root: PathBuf,
    },
    BatchIndexed {
        root: PathBuf,
        indexed: usize,
    },
    Finished {
        root: PathBuf,
        indexed: usize,
        removed: usize,
    },
    Failed {
        root: PathBuf,
        error: String,
    },
}

#[derive(Debug, Error)]
pub enum ScannerError {
    #[error("filesystem watcher could not start: {0}")]
    Watcher(String),
    #[error("scanner worker is unavailable")]
    WorkerUnavailable,
}

pub trait Scanner: Send + Sync + 'static {
    fn start(&self, request: ScanRequest) -> Result<(), ScannerError>;
    fn cancel(&self, root: &Path);
}

enum ScannerCommand {
    Watch(PathBuf),
    Unwatch(PathBuf),
    Debounced(DebounceEventResult),
    ScanComplete { root: PathBuf, cancelled: bool },
}

struct RootState {
    scanning: bool,
    dirty: bool,
    cancellation: Arc<AtomicBool>,
}

#[derive(Debug, Clone)]
pub struct ScannerWorker {
    sender: mpsc::Sender<ScannerCommand>,
}

#[derive(Clone)]
pub struct ScannerEvents {
    receiver: Arc<Mutex<mpsc::Receiver<ScanEvent>>>,
}

impl ScannerEvents {
    pub fn drain(&self) -> Vec<ScanEvent> {
        self.receiver
            .lock()
            .map(|receiver| receiver.try_iter().collect())
            .unwrap_or_default()
    }
}

impl ScannerWorker {
    pub fn new(catalog: CatalogWorker) -> Result<(Self, ScannerEvents), ScannerError> {
        let (command_sender, command_receiver) = mpsc::channel();
        let watcher_sender = command_sender.clone();
        let debouncer = new_debouncer(WATCH_DEBOUNCE, move |result| {
            let _ = watcher_sender.send(ScannerCommand::Debounced(result));
        })
        .map_err(|error| ScannerError::Watcher(error.to_string()))?;
        let (event_sender, event_receiver) = mpsc::channel();
        let manager_sender = command_sender.clone();

        thread::Builder::new()
            .name("catalog-scanner".to_owned())
            .spawn(move || {
                scanner_manager(
                    catalog,
                    command_receiver,
                    manager_sender,
                    event_sender,
                    debouncer,
                );
            })
            .map_err(|_| ScannerError::WorkerUnavailable)?;

        Ok((
            Self {
                sender: command_sender,
            },
            ScannerEvents {
                receiver: Arc::new(Mutex::new(event_receiver)),
            },
        ))
    }

    pub fn watch(&self, root: PathBuf) -> Result<(), ScannerError> {
        self.sender
            .send(ScannerCommand::Watch(root))
            .map_err(|_| ScannerError::WorkerUnavailable)
    }

    pub fn unwatch(&self, root: PathBuf) -> Result<(), ScannerError> {
        self.sender
            .send(ScannerCommand::Unwatch(root))
            .map_err(|_| ScannerError::WorkerUnavailable)
    }
}

impl Scanner for ScannerWorker {
    fn start(&self, request: ScanRequest) -> Result<(), ScannerError> {
        self.watch(request.root)
    }

    fn cancel(&self, root: &Path) {
        let _ = self.unwatch(root.to_owned());
    }
}

fn scanner_manager(
    catalog: CatalogWorker,
    receiver: mpsc::Receiver<ScannerCommand>,
    command_sender: mpsc::Sender<ScannerCommand>,
    event_sender: mpsc::Sender<ScanEvent>,
    mut debouncer: notify_debouncer_mini::Debouncer<notify::RecommendedWatcher>,
) {
    let mut roots = HashMap::<PathBuf, RootState>::new();

    while let Ok(command) = receiver.recv() {
        match command {
            ScannerCommand::Watch(root) => {
                if roots.contains_key(&root) {
                    continue;
                }

                if let Err(error) = debouncer.watcher().watch(&root, RecursiveMode::Recursive) {
                    let _ = event_sender.send(ScanEvent::Failed {
                        root: root.clone(),
                        error: format!("folder is not being watched: {error}"),
                    });
                }

                roots.insert(
                    root.clone(),
                    RootState {
                        scanning: false,
                        dirty: false,
                        cancellation: Arc::new(AtomicBool::new(false)),
                    },
                );
                request_scan(&root, &mut roots, &catalog, &command_sender, &event_sender);
            }
            ScannerCommand::Unwatch(root) => {
                if let Some(state) = roots.remove(&root) {
                    state.cancellation.store(true, Ordering::Release);
                }
                let _ = debouncer.watcher().unwatch(&root);
            }
            ScannerCommand::Debounced(Ok(events)) => {
                for event in events {
                    let affected = roots
                        .keys()
                        .filter(|root| event.path.starts_with(root))
                        .cloned()
                        .collect::<Vec<_>>();
                    for root in affected {
                        request_scan(&root, &mut roots, &catalog, &command_sender, &event_sender);
                    }
                }
            }
            ScannerCommand::Debounced(Err(error)) => {
                for root in roots.keys() {
                    let _ = event_sender.send(ScanEvent::Failed {
                        root: root.clone(),
                        error: format!("filesystem watcher error: {error}"),
                    });
                }
            }
            ScannerCommand::ScanComplete { root, cancelled } => {
                let should_rescan = if let Some(state) = roots.get_mut(&root) {
                    state.scanning = false;
                    let dirty = state.dirty;
                    state.dirty = false;
                    dirty && !cancelled
                } else {
                    false
                };
                if should_rescan {
                    request_scan(&root, &mut roots, &catalog, &command_sender, &event_sender);
                }
            }
        }
    }
}

fn request_scan(
    root: &Path,
    roots: &mut HashMap<PathBuf, RootState>,
    catalog: &CatalogWorker,
    command_sender: &mpsc::Sender<ScannerCommand>,
    event_sender: &mpsc::Sender<ScanEvent>,
) {
    let Some(state) = roots.get_mut(root) else {
        return;
    };
    if state.scanning {
        state.dirty = true;
        return;
    }

    state.scanning = true;
    state.cancellation = Arc::new(AtomicBool::new(false));
    let cancellation = Arc::clone(&state.cancellation);
    let root = root.to_owned();
    let catalog = catalog.clone();
    let command_sender = command_sender.clone();
    let event_sender = event_sender.clone();
    let thread_root = root.clone();
    let thread_event_sender = event_sender.clone();

    let spawn_result = thread::Builder::new()
        .name("folder-scan".to_owned())
        .spawn(move || {
            let cancelled = scan_root(&thread_root, &catalog, &thread_event_sender, &cancellation);
            let _ = command_sender.send(ScannerCommand::ScanComplete {
                root: thread_root,
                cancelled,
            });
        });

    if let Err(error) = spawn_result {
        state.scanning = false;
        let _ = event_sender.send(ScanEvent::Failed {
            root: root.to_owned(),
            error: format!("could not start scan thread: {error}"),
        });
    }
}

fn scan_root(
    root: &Path,
    catalog: &CatalogWorker,
    events: &mpsc::Sender<ScanEvent>,
    cancellation: &AtomicBool,
) -> bool {
    let root = root.to_owned();
    let _ = events.send(ScanEvent::Started { root: root.clone() });
    let scan_id = next_scan_id();

    // Files whose size and mtime match the catalog are stamped as seen without
    // opening them; only new or changed files pay for a metadata probe.
    let known = match catalog.execute(CatalogCommand::LoadRootFileIndex { root: root.clone() }) {
        Ok(CatalogEvent::RootFileIndex(index)) => index,
        _ => Default::default(),
    };

    let mut batch = Vec::with_capacity(WRITE_BATCH_SIZE);
    let mut seen_batch = Vec::with_capacity(WRITE_BATCH_SIZE);
    let mut indexed = 0;
    let mut traversal_error = None;

    for entry in WalkDir::new(&root).follow_links(false) {
        if cancellation.load(Ordering::Acquire) {
            return true;
        }

        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                traversal_error.get_or_insert_with(|| error.to_string());
                continue;
            }
        };
        if !entry.file_type().is_file() || !is_supported_photo(entry.path()) {
            continue;
        }

        let metadata = match entry.metadata() {
            Ok(metadata) => metadata,
            Err(error) => {
                traversal_error.get_or_insert_with(|| error.to_string());
                continue;
            }
        };
        let stamp = FileStamp {
            file_size: metadata.len(),
            modified_ns: modified_ns(&metadata),
        };
        if known.get(entry.path()) == Some(&stamp) {
            seen_batch.push(entry.into_path());
            if seen_batch.len() >= WRITE_BATCH_SIZE
                && let Err(error) =
                    write_seen_batch(catalog, &root, scan_id, std::mem::take(&mut seen_batch))
            {
                let _ = events.send(ScanEvent::Failed {
                    root,
                    error: error.to_string(),
                });
                return false;
            }
            continue;
        }

        let image = probe_image(entry.path()).unwrap_or_default();
        batch.push(DiscoveredFile {
            path: entry.into_path(),
            file_size: stamp.file_size,
            modified_ns: stamp.modified_ns,
            width: image.width,
            height: image.height,
            capture_date: image.capture_date,
            orientation: image.orientation,
            gps_latitude: image.gps_latitude,
            gps_longitude: image.gps_longitude,
        });

        if batch.len() >= WRITE_BATCH_SIZE {
            match write_batch(catalog, &root, scan_id, std::mem::take(&mut batch)) {
                Ok(count) => {
                    indexed += count;
                    let _ = events.send(ScanEvent::BatchIndexed {
                        root: root.clone(),
                        indexed: count,
                    });
                }
                Err(error) => {
                    let _ = events.send(ScanEvent::Failed {
                        root,
                        error: error.to_string(),
                    });
                    return false;
                }
            }
        }
    }

    if !batch.is_empty() {
        match write_batch(catalog, &root, scan_id, batch) {
            Ok(count) => {
                indexed += count;
                let _ = events.send(ScanEvent::BatchIndexed {
                    root: root.clone(),
                    indexed: count,
                });
            }
            Err(error) => {
                let _ = events.send(ScanEvent::Failed {
                    root,
                    error: error.to_string(),
                });
                return false;
            }
        }
    }
    if !seen_batch.is_empty()
        && let Err(error) = write_seen_batch(catalog, &root, scan_id, seen_batch)
    {
        let _ = events.send(ScanEvent::Failed {
            root,
            error: error.to_string(),
        });
        return false;
    }

    if let Some(error) = traversal_error {
        let _ = events.send(ScanEvent::Failed {
            root,
            error: format!("scan incomplete; existing catalog entries were preserved: {error}"),
        });
        return false;
    }

    match catalog.execute(CatalogCommand::FinishReconcile {
        root: root.clone(),
        scan_id,
    }) {
        Ok(CatalogEvent::ReconcileFinished { removed }) => {
            let _ = events.send(ScanEvent::Finished {
                root,
                indexed,
                removed,
            });
        }
        Ok(_) => {}
        Err(error) => {
            let _ = events.send(ScanEvent::Failed {
                root,
                error: error.to_string(),
            });
        }
    }
    false
}

fn write_batch(
    catalog: &CatalogWorker,
    root: &Path,
    scan_id: i64,
    files: Vec<DiscoveredFile>,
) -> Result<usize, crate::catalog::CatalogError> {
    match catalog.execute(CatalogCommand::ReconcileBatch {
        root: root.to_owned(),
        scan_id,
        files,
    })? {
        CatalogEvent::BatchReconciled { upserted } => Ok(upserted),
        _ => Ok(0),
    }
}

fn write_seen_batch(
    catalog: &CatalogWorker,
    root: &Path,
    scan_id: i64,
    paths: Vec<PathBuf>,
) -> Result<usize, crate::catalog::CatalogError> {
    match catalog.execute(CatalogCommand::MarkSeenBatch {
        root: root.to_owned(),
        scan_id,
        paths,
    })? {
        CatalogEvent::BatchMarkedSeen { seen } => Ok(seen),
        _ => Ok(0),
    }
}

fn is_supported_photo(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "jpg" | "jpeg" | "png" | "webp" | "gif" | "tif" | "tiff"
            )
        })
}

fn modified_ns(metadata: &std::fs::Metadata) -> i64 {
    metadata
        .modified()
        .ok()
        .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_nanos().min(i64::MAX as u128) as i64)
        .unwrap_or_default()
}

fn next_scan_id() -> i64 {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_micros()
        .min(i64::MAX as u128) as i64;
    NEXT_SCAN_ID
        .fetch_update(Ordering::AcqRel, Ordering::Acquire, |current| {
            Some(current.saturating_add(1).max(now))
        })
        .unwrap_or(now)
        .saturating_add(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::CatalogSnapshot;
    use std::fs;

    fn snapshot(catalog: &CatalogWorker) -> CatalogSnapshot {
        let CatalogEvent::SnapshotLoaded(snapshot) =
            catalog.execute(CatalogCommand::LoadSnapshot).unwrap()
        else {
            unreachable!()
        };
        snapshot
    }

    #[test]
    fn supported_extensions_are_case_insensitive() {
        assert!(is_supported_photo(Path::new("photo.JPEG")));
        assert!(is_supported_photo(Path::new("photo.TIFF")));
        assert!(!is_supported_photo(Path::new("notes.txt")));
        // AVIF and HEIC decoders are not bundled, so they are not advertised.
        assert!(!is_supported_photo(Path::new("photo.avif")));
        assert!(!is_supported_photo(Path::new("photo.heic")));
    }

    #[test]
    fn rescan_skips_probing_unchanged_files() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("photos");
        fs::create_dir(&root).unwrap();
        let photo = root.join("stable.png");
        ::image::RgbaImage::from_pixel(3, 2, ::image::Rgba([1, 2, 3, 255]))
            .save(&photo)
            .unwrap();
        let stamp = fs::metadata(&photo).unwrap().modified().unwrap();

        let catalog = CatalogWorker::open(&directory.path().join("catalog")).unwrap();
        catalog
            .execute(CatalogCommand::AddRoot(root.clone()))
            .unwrap();
        let (events, _receiver) = mpsc::channel();
        assert!(!scan_root(&root, &catalog, &events, &AtomicBool::new(false)));
        assert_eq!(snapshot(&catalog).photos[0].width, 3);

        // Swap in undecodable bytes of the same length and restore the mtime.
        // A rescan must trust the (size, mtime) stamp and keep the probed
        // dimensions instead of re-reading the file.
        let size = fs::metadata(&photo).unwrap().len() as usize;
        fs::write(&photo, vec![0_u8; size]).unwrap();
        fs::File::options()
            .write(true)
            .open(&photo)
            .unwrap()
            .set_modified(stamp)
            .unwrap();
        assert!(!scan_root(&root, &catalog, &events, &AtomicBool::new(false)));

        let after = snapshot(&catalog);
        assert_eq!(after.photos.len(), 1);
        assert_eq!(after.photos[0].width, 3, "unchanged file was re-probed");
    }

    #[test]
    fn scan_reconciles_deleted_files_and_keeps_corrupt_candidates() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("photos");
        fs::create_dir(&root).unwrap();
        let valid = root.join("valid.png");
        let corrupt = root.join("corrupt.jpg");
        ::image::RgbaImage::from_pixel(3, 2, ::image::Rgba([1, 2, 3, 255]))
            .save(&valid)
            .unwrap();
        fs::write(&corrupt, b"corrupt fixture").unwrap();

        let catalog = CatalogWorker::open(&directory.path().join("catalog")).unwrap();
        catalog
            .execute(CatalogCommand::AddRoot(root.clone()))
            .unwrap();
        let (events, _receiver) = mpsc::channel();
        assert!(!scan_root(
            &root,
            &catalog,
            &events,
            &AtomicBool::new(false)
        ));

        let first = snapshot(&catalog);
        assert_eq!(first.photos.len(), 2);
        let valid_record = first
            .photos
            .iter()
            .find(|photo| photo.path == valid)
            .unwrap();
        assert_eq!((valid_record.width, valid_record.height), (3, 2));
        let corrupt_record = first
            .photos
            .iter()
            .find(|photo| photo.path == corrupt)
            .unwrap();
        assert_eq!((corrupt_record.width, corrupt_record.height), (0, 0));

        fs::remove_file(&valid).unwrap();
        assert!(!scan_root(
            &root,
            &catalog,
            &events,
            &AtomicBool::new(false)
        ));
        let second = snapshot(&catalog);
        assert_eq!(second.photos.len(), 1);
        assert_eq!(second.photos[0].path, corrupt);
    }
}
