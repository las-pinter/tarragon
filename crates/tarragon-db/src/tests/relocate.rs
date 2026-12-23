//! Cache links that follow a moved data folder.

use super::support::TempDb;
use crate::repository::{ThumbnailWrite, WriteBatch};

fn row(path: &str, cache: &str) -> ThumbnailWrite {
    ThumbnailWrite {
        path: path.to_owned(),
        mtime: 1,
        size: 2,
        width: 3,
        height: 4,
        cache_uuid: "u".to_owned(),
        thumbnail_cache_path: Some(format!("{cache}/a.320.jpg")),
        preview_cache_path: Some(format!("{cache}/a.1024.jpg")),
        full_cache_path: None,
        last_accessed: 5,
    }
}

#[test]
fn links_below_the_old_folder_move_and_other_links_stay() {
    let temp = TempDb::new();
    // `_` and `%` are LIKE wildcards, so the neighbor differs only there.
    let batch = WriteBatch {
        rows: vec![
            row("/pics/in.png", "/old_%/data/cache/u"),
            row("/pics/near.png", "/oldXY/data/cache/u"),
            row("/pics/longer.png", "/old_%/data2/cache/u"),
        ],
        ..WriteBatch::default()
    };
    temp.db.apply_writes(&batch).expect("write the rows");

    let changed = temp
        .db
        .relocate_cache_links("/old_%/data", "/new")
        .expect("relocate");

    assert_eq!(changed, 1);
    let links = |path: &str| {
        let row = temp.db.thumbnail(path).expect("read").expect("a row");
        (
            row.thumbnail_cache_path.unwrap_or_default(),
            row.preview_cache_path.unwrap_or_default(),
            row.full_cache_path,
        )
    };
    assert_eq!(
        links("/pics/in.png"),
        (
            "/new/cache/u/a.320.jpg".to_owned(),
            "/new/cache/u/a.1024.jpg".to_owned(),
            None
        )
    );
    assert_eq!(links("/pics/near.png").0, "/oldXY/data/cache/u/a.320.jpg");
    assert_eq!(
        links("/pics/longer.png").0,
        "/old_%/data2/cache/u/a.320.jpg"
    );
}
