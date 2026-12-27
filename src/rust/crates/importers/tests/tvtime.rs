//! The TV Time export importer (#41, DEC-944) on the synthetic files in `fixtures/tvtime/`,
//! shaped like the public descriptions of real exports (a real export must confirm them):
//! watched and re-watched episodes per show by TVDB id, followed shows as Planned, the older
//! `seen_episode.csv` and the movies without an id unmatched, a zip of all three read the same
//! as the files one by one, and no duplicates on a second run. No network calls.

use std::io::Write;
use std::sync::Arc;

use app::ports::JobQueue;
use domain::progress::Progress;
use domain::user::{Actor, Role};
use importers::{ImportRecord, Importer, MemImportStore, tvtime};
use testkit::TestEnv;
use testkit::fakes::MemBlobs;

fn fixture(name: &str) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures/tvtime")
        .join(name);
    std::fs::read(path).expect("tvtime fixture")
}

/// A zip of the files, the first one deflated, the others stored.
fn zip(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (i, (name, data)) in files.iter().enumerate() {
        let (method, body) = if i == 0 {
            let mut e =
                flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
            e.write_all(data).unwrap();
            (8_u16, e.finish().unwrap())
        } else {
            (0_u16, data.clone())
        };
        let offset = u32::try_from(out.len()).unwrap();
        let size = u32::try_from(body.len()).unwrap();
        let raw = u32::try_from(data.len()).unwrap();
        let n = u16::try_from(name.len()).unwrap();
        out.extend(b"PK\x03\x04");
        out.extend(20_u16.to_le_bytes());
        out.extend(0_u16.to_le_bytes());
        out.extend(method.to_le_bytes());
        out.extend([0; 8]); // time, date, crc (not checked)
        out.extend(size.to_le_bytes());
        out.extend(raw.to_le_bytes());
        out.extend(n.to_le_bytes());
        out.extend(0_u16.to_le_bytes());
        out.extend(name.as_bytes());
        out.extend(&body);
        central.extend(b"PK\x01\x02");
        central.extend(20_u16.to_le_bytes());
        central.extend(20_u16.to_le_bytes());
        central.extend(0_u16.to_le_bytes());
        central.extend(method.to_le_bytes());
        central.extend([0; 8]);
        central.extend(size.to_le_bytes());
        central.extend(raw.to_le_bytes());
        central.extend(n.to_le_bytes());
        central.extend([0; 8]); // extra, comment, disk, internal attributes
        central.extend([0; 4]); // external attributes
        central.extend(offset.to_le_bytes());
        central.extend(name.as_bytes());
    }
    let at = u32::try_from(out.len()).unwrap();
    let count = u16::try_from(files.len()).unwrap();
    let len = u32::try_from(central.len()).unwrap();
    out.extend(&central);
    out.extend(b"PK\x05\x06");
    out.extend([0; 4]);
    out.extend(count.to_le_bytes());
    out.extend(count.to_le_bytes());
    out.extend(len.to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend(0_u16.to_le_bytes());
    out
}

fn all_files() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        (
            "tracking-prod-records-v2.csv",
            fixture("tracking-prod-records-v2.csv"),
        ),
        ("seen_episode.csv", fixture("seen_episode.csv")),
        (
            "tracking-prod-records.csv",
            fixture("tracking-prod-records.csv"),
        ),
        ("README.txt", b"not a csv".to_vec()),
        ("user_settings.csv", b"name,value\nlang,en\n".to_vec()),
    ]
}

#[test]
fn the_v2_tracking_file_groups_views_per_show() {
    let p = tvtime::parse(&fixture("tracking-prod-records-v2.csv"));
    let rows: Vec<_> = p.rows.iter().map(|r| r.as_ref().unwrap()).collect();
    let by = |id: &str| rows.iter().find(|r| r.source_id == id).copied().unwrap();
    let station = by("show:371980");
    assert_eq!(station.title, "Northern Lights Station");
    assert_eq!(station.external_ids["tvdb"], "371980");
    assert_eq!(station.status.as_deref(), Some("in_progress"));
    assert_eq!(station.history.len(), 3, "two views and a re-watch");
    assert_eq!(station.history[0].date, "2024-01-03T20:15:00Z");
    assert_eq!(station.history[0].event_id.as_deref(), Some("u-2"));
    let harbour = by("show:400100");
    assert_eq!(harbour.title, "Harbour, After Dark");
    assert_eq!(
        harbour.status.as_deref(),
        Some("planned"),
        "followed, never watched"
    );
    assert!(
        rows.iter().all(|r| r.source_id != "show:400200"),
        "not followed any more"
    );
    assert_eq!(by("show:400300").history.len(), 1);
    let lost: std::collections::BTreeMap<_, _> =
        p.lost.iter().map(|l| (l.code.as_str(), l.count)).collect();
    assert_eq!(
        lost.get("tvtime_other_rows"),
        Some(&2),
        "the follow-off and the emotion row"
    );
    assert_eq!(lost.get("tvtime_view_without_episode"), Some(&1));
}

#[test]
fn older_files_and_movies_have_no_ids() {
    let p = tvtime::parse(&fixture("seen_episode.csv"));
    let row = p.rows[0].as_ref().unwrap();
    assert_eq!(row.source_id, "show-name:quiet valley");
    assert_eq!(row.external_ids.len(), 0);
    assert_eq!(row.history.len(), 2);
    let m = tvtime::parse(&fixture("tracking-prod-records.csv"));
    let rows: Vec<_> = m.rows.iter().map(|r| r.as_ref().unwrap()).collect();
    assert_eq!(rows.len(), 2);
    let train = rows
        .iter()
        .find(|r| r.title == "The Long Night Train")
        .unwrap();
    assert_eq!(train.year, Some(2019));
    assert_eq!(train.status.as_deref(), Some("completed"));
    let later = rows.iter().find(|r| r.title == "Someday Film").unwrap();
    assert_eq!(
        (later.year, later.status.as_deref()),
        (None, Some("planned"))
    );
}

#[test]
fn a_zip_reads_like_its_files() {
    let p = tvtime::parse(&zip(&all_files()));
    let ok = p.rows.iter().filter(|r| r.is_ok()).count();
    assert_eq!(ok, 3 + 1 + 2, "three shows, the older show, two movies");
    assert!(
        p.lost
            .iter()
            .any(|l| l.code == "tvtime_file_skipped" && l.count == 1)
    );
    let empty = tvtime::parse(&zip(&[("x.txt", b"x".to_vec())]));
    assert!(empty.rows[0].is_err());
}

async fn import(t: &TestEnv, importer: &Importer, actor: Actor, bytes: Vec<u8>) -> ImportRecord {
    let r = importer
        .start(actor, tvtime::FORMAT, bytes, false)
        .await
        .unwrap();
    let _ = t;
    importer.run(r.id).await.unwrap()
}

#[tokio::test]
async fn the_import_logs_episodes_once_and_keeps_id_less_rows_unmatched() {
    let t = TestEnv::with_kinds(Arc::new(kinds::Registry::with_builtins()));
    let user = t
        .app
        .register_user("robin", "Robin", None, Role::Member)
        .await
        .unwrap();
    let actor = Actor {
        user_id: user.id,
        role: user.role,
    };
    let importer = Importer::new(
        t.app.clone(),
        Arc::new(MemImportStore::default()),
        Arc::new(MemBlobs::default()),
        t.jobs.clone() as Arc<dyn JobQueue>,
    );
    let r = import(&t, &importer, actor, zip(&all_files())).await;
    assert_eq!(r.imported, 3, "the three shows with a TVDB id");
    assert_eq!(r.unmatched.len(), 3, "the older show and the two movies");
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    let entries = t.app.library(actor).await.unwrap();
    let mut episodes = 0;
    for e in &entries {
        episodes += t
            .app
            .progress(actor, e.item_id)
            .await
            .unwrap()
            .iter()
            .filter(|p| matches!(p.progress, Progress::Episode { .. }))
            .count();
    }
    assert_eq!(episodes, 4);
    let mut before = 0;
    for e in &entries {
        before += t.app.progress(actor, e.item_id).await.unwrap().len();
    }
    let again = import(&t, &importer, actor, zip(&all_files())).await;
    assert_eq!(again.imported, 3);
    let mut after = 0;
    for e in &t.app.library(actor).await.unwrap() {
        after += t.app.progress(actor, e.item_id).await.unwrap().len();
    }
    assert_eq!(after, before, "a second run logs nothing new");
}
