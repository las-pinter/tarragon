//! Tests for the size-cap eviction during a session.

use super::tests::Rig;
use super::*;

/// How long a step that must finish is given before the test fails.
const STEP_WAIT: Duration = Duration::from_secs(30);

/// Whether the pipeline sits idle with no render waiting or running.
fn quiet(rig: &Rig) -> bool {
    matches!(&rig.thumbs.slot, Slot::Idle(pipeline) if pipeline.is_quiet())
}

/// Run frames until nothing runs, waits, or renders, and report whether a
/// session eviction ran in one of them. A started eviction holds the slot
/// until the next frame, so the frame after its start sees it.
fn run_quiet(rig: &mut Rig) -> bool {
    let start = Instant::now();
    let mut evicted = false;
    loop {
        rig.thumbs.before_draw(&rig.ctx, &mut rig.gallery);
        // The app takes the start upkeep's answer each frame.
        rig.thumbs.take_upkeep_result();
        evicted |= rig.thumbs.is_working() == Some(Work::Evict);
        if rig.thumbs.is_idle() && quiet(rig) {
            // One more frame: an eviction that just became due starts now.
            rig.thumbs.before_draw(&rig.ctx, &mut rig.gallery);
            if rig.thumbs.is_working() == Some(Work::Evict) {
                evicted = true;
                continue;
            }
            return evicted;
        }
        assert!(start.elapsed() < STEP_WAIT, "the pipeline never went quiet");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A rig that opened `one`, rendered it, and finished every eviction.
fn settled(name: &str) -> Rig {
    let mut rig = Rig::new(name, Some("one"));
    rig.thumbs.upkeep_at_start(20);
    rig.settle();
    run_quiet(&mut rig);
    rig
}

#[test]
fn renders_that_write_cache_files_evict_once_the_pipeline_is_quiet() {
    let mut rig = Rig::new("evictwrites", None);
    rig.thumbs.upkeep_at_start(20);
    assert!(
        !run_quiet(&mut rig),
        "the start upkeep is not a session eviction"
    );
    let two = rig.folder("two", &["a.png", "b.png"]);
    rig.thumbs.navigate(two);

    assert!(run_quiet(&mut rig), "new cache files make an eviction due");
    assert!(!run_quiet(&mut rig), "nothing new was written since");
}

#[test]
fn an_open_served_from_the_cache_evicts_nothing() {
    let mut rig = settled("evicthits");
    let one = rig.dir.0.join("one");
    let two = rig.folder("two", &["t.png"]);
    rig.thumbs.navigate(two);
    run_quiet(&mut rig);

    // Every tile of `one` is cached, so the open only reads.
    rig.thumbs.navigate(one);
    assert!(!run_quiet(&mut rig), "a cache hit writes nothing");
}

#[test]
fn a_changed_cap_evicts_at_once_and_an_unchanged_one_does_not() {
    let mut rig = settled("evictcap");
    rig.thumbs.set_cache_cap(20);
    assert!(!run_quiet(&mut rig), "the cap did not change");

    rig.thumbs.set_cache_cap(5);
    rig.thumbs.before_draw(&rig.ctx, &mut rig.gallery);
    assert_eq!(rig.thumbs.is_working(), Some(Work::Evict));
    assert_eq!(rig.thumbs.cap_gb, 5);
    run_quiet(&mut rig);
    assert!(
        rig.thumbs.finished.is_none(),
        "nobody takes a session eviction's answer"
    );
}

#[test]
fn an_eviction_never_replaces_a_waiting_purge_or_an_untaken_answer() {
    let mut rig = settled("evictkeep");
    rig.thumbs.purge(rig.dir.0.join("data"));
    rig.thumbs.set_cache_cap(5);
    rig.thumbs.queue_eviction();
    assert!(matches!(rig.thumbs.queued, Some(Queued::Purge { .. })));

    // The purge runs; its answer waits for the caller, and holds the
    // eviction back until it is taken.
    let start = Instant::now();
    while rig.thumbs.finished.is_none() {
        rig.thumbs.before_draw(&rig.ctx, &mut rig.gallery);
        assert!(start.elapsed() < STEP_WAIT, "the purge never ended");
        std::thread::sleep(Duration::from_millis(10));
    }
    rig.thumbs.queue_eviction();
    assert!(
        rig.thumbs.queued.is_none(),
        "the purge answer is still untaken"
    );
    assert!(rig.thumbs.take_purge_result().is_some());
}

#[test]
fn with_the_cap_off_new_cache_files_start_no_eviction() {
    let mut rig = Rig::new("evictoff", None);
    rig.thumbs.upkeep_at_start(0);
    run_quiet(&mut rig);
    let two = rig.folder("two", &["a.png", "b.png"]);
    rig.thumbs.navigate(two);
    assert!(!run_quiet(&mut rig), "a zero cap evicts nothing");
}
