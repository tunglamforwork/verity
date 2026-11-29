//! Real filesystem notifications on temporary directories.

use std::fs;
use std::path::Path;
use std::time::Duration;

use tokio::sync::mpsc;
use tokio::time::timeout;
use verity_filesystem::{ChangeSummary, WatchOptions, Watcher, WatcherRegistry};

const WAIT: Duration = Duration::from_secs(10);

fn fast() -> WatchOptions {
    WatchOptions {
        quiet: Duration::from_millis(150),
        max_delay: Duration::from_millis(800),
        max_paths: 50,
    }
}

fn watch(root: &Path) -> (Watcher, mpsc::UnboundedReceiver<ChangeSummary>) {
    watch_with(root, fast())
}

fn watch_with(
    root: &Path,
    options: WatchOptions,
) -> (Watcher, mpsc::UnboundedReceiver<ChangeSummary>) {
    let (tx, rx) = mpsc::unbounded_channel();
    let w = Watcher::start(root, options, move |s| {
        let _ = tx.send(s);
    })
    .unwrap();
    (w, rx)
}

/// Wait for the next summary that lists `path`, skipping any that do not
/// (for example the creation of a parent folder).
async fn next_with(rx: &mut mpsc::UnboundedReceiver<ChangeSummary>, path: &str) -> ChangeSummary {
    timeout(WAIT, async {
        loop {
            let s = rx.recv().await.expect("watcher ended");
            if s.paths.iter().any(|p| p == path) {
                return s;
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("no summary listing {path}"))
}

async fn settle() {
    // Let the OS watcher arm before the test writes anything.
    tokio::time::sleep(Duration::from_millis(200)).await;
}

#[tokio::test]
async fn reports_relative_paths_including_spaces_and_non_ascii() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("my repo ü");
    fs::create_dir_all(root.join("src")).unwrap();
    let (_w, mut rx) = watch(&root);
    settle().await;

    fs::write(root.join("src").join("naïve file.rs"), "x").unwrap();

    let s = next_with(&mut rx, "src/naïve file.rs").await;
    assert_eq!(s.root, root);
    assert!(!s.truncated);
}

#[tokio::test]
async fn a_burst_of_writes_is_one_summary() {
    let dir = tempfile::tempdir().unwrap();
    // A long max delay, so only the quiet period ends the burst even on a
    // slow machine.
    let (_w, mut rx) = watch_with(
        dir.path(),
        WatchOptions {
            max_delay: Duration::from_secs(8),
            quiet: Duration::from_millis(500),
            ..fast()
        },
    );
    settle().await;

    for i in 0..20 {
        fs::write(dir.path().join(format!("f{i:02}.txt")), "x").unwrap();
    }

    let s = next_with(&mut rx, "f19.txt").await;
    assert_eq!(s.total, 20, "{s:?}");
    assert_eq!(s.paths.first().map(String::as_str), Some("f00.txt"));
}

#[tokio::test]
async fn ignored_paths_are_not_reported() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("node_modules").join("pkg")).unwrap();
    fs::create_dir_all(root.join(".git")).unwrap();
    fs::write(root.join(".gitignore"), "*.log\n").unwrap();
    let (_w, mut rx) = watch(root);
    settle().await;

    fs::write(root.join("node_modules").join("pkg").join("i.js"), "x").unwrap();
    fs::write(root.join(".git").join("index"), "x").unwrap();
    fs::write(root.join("debug.log"), "x").unwrap();
    fs::write(root.join("real.rs"), "x").unwrap();

    let s = next_with(&mut rx, "real.rs").await;
    assert_eq!(s.paths, ["real.rs"], "{s:?}");
}

#[tokio::test]
async fn stop_ends_delivery() {
    let dir = tempfile::tempdir().unwrap();
    let (w, mut rx) = watch(dir.path());
    settle().await;
    w.stop().await;

    fs::write(dir.path().join("after.txt"), "x").unwrap();
    // The callback (and its sender) are dropped with the task, so the
    // channel closes instead of delivering.
    let next = timeout(WAIT, rx.recv())
        .await
        .expect("channel should close");
    assert_eq!(next, None);
}

#[tokio::test]
async fn missing_root_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    assert!(
        Watcher::start(&dir.path().join("nope"), fast(), |_| {}).is_err(),
        "watching a missing folder must fail"
    );
}

#[tokio::test]
async fn registry_stops_by_key_by_predicate_and_all() {
    let dirs: Vec<_> = (0..3).map(|_| tempfile::tempdir().unwrap()).collect();
    let registry = WatcherRegistry::<(u8, String)>::new(fast());
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    for (i, d) in dirs.iter().enumerate() {
        let tx = tx.clone();
        let project = if i < 2 { 1 } else { 2 };
        registry
            .start((project, format!("root{i}")), d.path(), move |s| {
                let _ = tx.send(format!("{i}:{}", s.paths.join(",")));
            })
            .await
            .unwrap();
    }
    drop(tx);
    assert_eq!(registry.len(), 3);

    // Restarting under the same key replaces, not duplicates.
    registry
        .start((2, "root2".into()), dirs[2].path(), |_| {})
        .await
        .unwrap();
    assert_eq!(registry.len(), 3);

    assert!(registry.stop(&(1, "root0".into())).await);
    assert!(!registry.stop(&(1, "root0".into())).await);
    assert_eq!(registry.stop_where(|k| k.0 == 1).await, 1);
    assert!(registry.is_watching(&(2, "root2".into())));
    assert_eq!(registry.stop_all().await, 1);
    assert!(registry.is_empty());

    // Nothing is delivered once everything is stopped.
    fs::write(dirs[0].path().join("late.txt"), "x").unwrap();
    assert_eq!(timeout(WAIT, rx.recv()).await.unwrap(), None);
}
