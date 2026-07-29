use std::{hint::black_box, path::PathBuf, time::Duration};

use goghle::{
    catalog::{CatalogCommand, CatalogEvent, CatalogWorker, DiscoveredFile},
    image_pipeline::generate_thumbnail,
};
use criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};

fn warm_catalog_load(c: &mut Criterion) {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("fixture-root");
    let catalog = CatalogWorker::open_path(directory.path().join("catalog.sqlite3")).unwrap();
    catalog
        .execute(CatalogCommand::AddRoot(root.clone()))
        .unwrap();

    for (batch_index, chunk) in (0..10_000_usize)
        .collect::<Vec<_>>()
        .chunks(256)
        .enumerate()
    {
        let files = chunk
            .iter()
            .map(|index| DiscoveredFile {
                path: root.join(format!("{index:05}.jpg")),
                file_size: 2_000_000,
                modified_ns: *index as i64,
                width: 4_032,
                height: 3_024,
                capture_date: Some(1_700_000_000 + *index as i64),
                orientation: Some(1),
                gps_latitude: None,
                gps_longitude: None,
            })
            .collect();
        catalog
            .execute(CatalogCommand::ReconcileBatch {
                root: root.clone(),
                scan_id: batch_index as i64 + 1,
                files,
            })
            .unwrap();
    }

    let mut group = c.benchmark_group("startup");
    group.sample_size(20);
    group.bench_function("warm_catalog_load_10k", |b| {
        b.iter(|| {
            let CatalogEvent::SnapshotLoaded(snapshot) =
                catalog.execute(CatalogCommand::LoadSnapshot).unwrap()
            else {
                unreachable!()
            };
            black_box(snapshot.photos.len())
        })
    });
    group.finish();
}

fn thumbnail_throughput(c: &mut Criterion) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("fixture.png");
    let fixture = image::RgbaImage::from_fn(1_600, 1_200, |x, y| {
        image::Rgba([(x % 251) as u8, (y % 241) as u8, ((x + y) % 239) as u8, 255])
    });
    fixture.save(&path).unwrap();

    let mut group = c.benchmark_group("thumbnail");
    group.sample_size(20);
    group.measurement_time(Duration::from_secs(5));
    group.throughput(Throughput::Elements(1));
    for target in [[320, 320], [1_280, 1_280]] {
        group.bench_with_input(
            BenchmarkId::from_parameter(format!("{}px", target[0])),
            &target,
            |b, target| {
                b.iter(|| {
                    let image = generate_thumbnail(
                        black_box(PathBuf::from(&path)).as_path(),
                        black_box(*target),
                    )
                    .unwrap();
                    black_box(image.rgba.len())
                })
            },
        );
    }
    group.finish();
}

criterion_group!(benches, warm_catalog_load, thumbnail_throughput);
criterion_main!(benches);
