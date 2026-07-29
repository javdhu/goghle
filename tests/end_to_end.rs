//! End-to-end coverage over generated fixtures spanning every supported format,
//! plus a corrupt file and an EXIF-oriented file. Exercises adding a root,
//! background scanning/indexing, catalog metadata population, thumbnail
//! generation, and reconciliation after a delete and an add.
//!
//! All fixtures live in a `tempfile` directory that is removed automatically
//! when the test finishes, so no fixtures are left behind.

use std::{
    collections::HashMap,
    fs,
    io::{Cursor, Write},
    path::Path,
    thread,
    time::{Duration, Instant},
};

use goghle::{
    catalog::{CatalogCommand, CatalogEvent, CatalogSnapshot, CatalogWorker, PhotoRecord},
    image_pipeline::{generate_thumbnail, probe_image},
    scanner::{ScanEvent, ScannerWorker},
};
use image::{DynamicImage, ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};

fn save(path: &Path, width: u32, height: u32, format: ImageFormat) {
    let image = DynamicImage::ImageRgba8(RgbaImage::from_fn(width, height, |x, y| {
        Rgba([(x * 7) as u8, (y * 11) as u8, ((x + y) * 3) as u8, 255])
    }));
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), format)
        .expect("encode fixture");
    fs::write(path, bytes).expect("write fixture");
}

/// Writes a 3x2 JPEG carrying an EXIF orientation of 6 (rotate 90° CW) and a
/// capture date, so probing must swap the reported dimensions to 2x3.
fn save_oriented_jpeg(path: &Path) {
    let image = RgbImage::from_fn(3, 2, |x, y| Rgb([(x * 50) as u8, (y * 80) as u8, 20]));
    let mut jpeg = Vec::new();
    DynamicImage::ImageRgb8(image)
        .write_to(&mut Cursor::new(&mut jpeg), ImageFormat::Jpeg)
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

fn snapshot(catalog: &CatalogWorker) -> CatalogSnapshot {
    let CatalogEvent::SnapshotLoaded(snapshot) =
        catalog.execute(CatalogCommand::LoadSnapshot).unwrap()
    else {
        unreachable!("LoadSnapshot returns a snapshot")
    };
    snapshot
}

fn by_name(snapshot: &CatalogSnapshot) -> HashMap<String, PhotoRecord> {
    snapshot
        .photos
        .iter()
        .map(|photo| {
            (
                photo
                    .path
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned(),
                photo.clone(),
            )
        })
        .collect()
}

/// Watches `root` and blocks until the scanner reports it finished (or errored),
/// with a generous timeout so the test never hangs indefinitely.
fn watch_and_wait(
    scanner: &ScannerWorker,
    events: &goghle::scanner::ScannerEvents,
    root: &Path,
) {
    scanner.watch(root.to_owned()).expect("watch root");
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        for event in events.drain() {
            match event {
                ScanEvent::Finished { .. } => return,
                ScanEvent::Failed { root, error } => {
                    panic!("scan failed for {}: {error}", root.display())
                }
                _ => {}
            }
        }
        assert!(Instant::now() < deadline, "timed out waiting for scan");
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn scans_indexes_and_reconciles_all_supported_formats() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    fs::create_dir(&root).unwrap();

    save(&root.join("plain.png"), 8, 6, ImageFormat::Png);
    save(&root.join("plain.jpg"), 10, 4, ImageFormat::Jpeg);
    save(&root.join("frame.gif"), 6, 6, ImageFormat::Gif);
    save(&root.join("scan.tiff"), 12, 8, ImageFormat::Tiff);
    save(&root.join("photo.webp"), 9, 7, ImageFormat::WebP);
    save_oriented_jpeg(&root.join("oriented.jpg"));
    fs::write(root.join("corrupt.jpg"), b"definitely not a jpeg").unwrap();
    // An unsupported extension must be ignored entirely.
    fs::write(root.join("notes.txt"), b"ignore me").unwrap();

    let catalog = CatalogWorker::open(&dir.path().join("catalog")).unwrap();
    catalog
        .execute(CatalogCommand::AddRoot(root.clone()))
        .unwrap();
    let (scanner, events) = ScannerWorker::new(catalog.clone()).unwrap();

    watch_and_wait(&scanner, &events, &root);

    let indexed = by_name(&snapshot(&catalog));
    assert_eq!(indexed.len(), 7, "seven supported files should be indexed");
    assert!(!indexed.contains_key("notes.txt"), "text file ignored");

    let expect_dims = [
        ("plain.png", 8, 6),
        ("plain.jpg", 10, 4),
        ("frame.gif", 6, 6),
        ("scan.tiff", 12, 8),
        ("photo.webp", 9, 7),
    ];
    for (name, w, h) in expect_dims {
        let record = indexed
            .get(name)
            .unwrap_or_else(|| panic!("{name} indexed"));
        assert_eq!((record.width, record.height), (w, h), "{name} dimensions");
    }

    // EXIF orientation 6 swaps the reported dimensions and populates metadata.
    let oriented = &indexed["oriented.jpg"];
    assert_eq!((oriented.width, oriented.height), (2, 3));
    assert_eq!(oriented.orientation, Some(6));
    assert!(oriented.capture_date.is_some(), "capture date populated");

    // Corrupt files stay in the catalog with unknown dimensions rather than
    // aborting the scan.
    let corrupt = &indexed["corrupt.jpg"];
    assert_eq!((corrupt.width, corrupt.height), (0, 0));

    // Thumbnails generate and fit within the requested bounding box for every
    // decodable fixture.
    for name in [
        "plain.png",
        "plain.jpg",
        "frame.gif",
        "scan.tiff",
        "photo.webp",
    ] {
        let thumb = generate_thumbnail(&root.join(name), [4, 4]).unwrap();
        assert!(
            thumb.width <= 4 && thumb.height <= 4,
            "{name} thumbnail fits"
        );
        assert!(thumb.width >= 1 && thumb.height >= 1);
        assert_eq!(
            thumb.rgba.len(),
            (thumb.width * thumb.height * 4) as usize,
            "{name} thumbnail buffer size"
        );
    }

    // Decoding a corrupt file surfaces an error instead of panicking.
    assert!(probe_image(&root.join("corrupt.jpg")).is_err());

    // Reconciliation after a delete and an add: remove one file, introduce a
    // new one, and force a rescan by re-watching the root.
    fs::remove_file(root.join("plain.png")).unwrap();
    save(&root.join("added.png"), 5, 5, ImageFormat::Png);
    scanner.unwatch(root.clone()).unwrap();
    let _ = events.drain();
    watch_and_wait(&scanner, &events, &root);

    let reconciled = by_name(&snapshot(&catalog));
    assert!(
        !reconciled.contains_key("plain.png"),
        "deleted file removed from catalog"
    );
    assert!(
        reconciled.contains_key("added.png"),
        "new file added to catalog"
    );
    assert_eq!(reconciled.len(), 7, "count reflects one delete and one add");

    // Removing the root drops its photos without touching originals on disk.
    catalog
        .execute(CatalogCommand::RemoveRoot(root.clone()))
        .unwrap();
    assert!(
        snapshot(&catalog).photos.is_empty(),
        "root removal clears photos"
    );
    assert!(
        root.join("added.png").exists(),
        "originals are never deleted"
    );
}
