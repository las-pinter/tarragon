//! The shared full-tier edge cap through the cache and the pipeline.

use std::sync::atomic::AtomicU32;

use super::*;

/// Start a pipeline whose cache store shares `cap` as the full-tier edge.
fn start_with_cap(dir: TempDir, workers: usize, render: RenderFn, cap: Arc<AtomicU32>) -> Setup {
    let cache_root = dir.sub("cache");
    let db = Arc::new(Database::open(dir.0.join("test.db")).expect("open the db"));
    db.initialize().expect("initialize the db");
    let repaints = Arc::new(AtomicU64::new(0));
    let counter = Arc::clone(&repaints);
    let config = Config {
        cache: CacheStore::new(&cache_root).with_edge_cap(cap),
        workers,
        render,
    };
    let (pipeline, results) = Pipeline::new(
        config,
        Arc::clone(&db),
        Arc::new(move || {
            counter.fetch_add(1, Ordering::Relaxed);
        }),
    )
    .expect("start the pipeline");
    Setup {
        pipeline,
        results,
        db,
        cache_root,
        repaints,
        dir,
    }
}

#[test]
fn the_default_render_reads_the_store_cap() {
    let dir = TempDir::new();
    let cap = Arc::new(AtomicU32::new(8192));
    let cache = CacheStore::new(dir.sub("cache")).with_edge_cap(Arc::clone(&cap));
    let config = Config::new(cache);
    let path = fixture("psd/rgb_8bit.psd");
    let whole = (config.render)(&path).expect("the fixture renders");
    assert_eq!((whole.width(), whole.height()), (64, 64));
    cap.store(32, Ordering::Relaxed);
    let capped = (config.render)(&path).expect("the fixture renders");
    assert!(
        capped.width() <= 32 && capped.height() <= 32,
        "the lower cap gave {} by {}",
        capped.width(),
        capped.height()
    );
}

#[test]
fn a_shared_cap_caps_the_full_tier_file_and_image() {
    let dir = TempDir::new();
    let folder = dir.sub("capped");
    let file = folder.join("doc.psd");
    // The fixture is 64 px square, so a 32 px cap halves it on the merged path.
    std::fs::copy(fixture("psd/rgb_8bit.psd"), &file).expect("copy");
    let cap = Arc::new(AtomicU32::new(32));
    let mut setup = start_with_cap(
        dir,
        1,
        Arc::new(tarragon_render::registry::render),
        Arc::clone(&cap),
    );
    setup.pipeline.open_folder(&folder).expect("open");
    collect(&setup.results, 1);

    assert!(
        setup
            .pipeline
            .request_canvas(file, tarragon_core::tier::Tier::Full)
    );
    let result = collect(&setup.results, 1).remove(0);
    let image = result.tier_image.expect("the full tier image");
    assert!(
        image.width() <= 32 && image.height() <= 32,
        "the in-memory tier gave {} by {}",
        image.width(),
        image.height()
    );

    let tier_dir = std::fs::read_dir(setup.cache_root.join("full"))
        .expect("the full tier folder")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| path.is_dir())
        .expect("a tier folder");
    let cache_file = std::fs::read_dir(&tier_dir)
        .expect("the tier folder")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| path.is_file())
        .expect("a cache file");
    let stored = image::open(&cache_file).expect("the cache file decodes");
    assert!(
        stored.width() <= 32 && stored.height() <= 32,
        "the cache file gave {} by {}",
        stored.width(),
        stored.height()
    );
}
