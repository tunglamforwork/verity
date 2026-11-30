//! Runs real processes (the `verity-test-child` helper, `.cmd` shims, and
//! `npm`/`pnpm` when installed).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio_util::sync::CancellationToken;
use verity_process_runner::{
    ElevationPolicy, ProcessRunner, ProcessSpec, RunnerError, Stream, Termination,
    current_process_is_elevated,
};

const CHILD: &str = env!("CARGO_BIN_EXE_verity-test-child");

/// CI runners are elevated by design; the refusal itself is tested with a
/// fake probe and with the real one below.
fn runner() -> ProcessRunner {
    ProcessRunner::new().with_elevation_policy(ElevationPolicy::Allow)
}

fn child(cwd: &Path, args: &[&str]) -> ProcessSpec {
    ProcessSpec::new(CHILD, cwd)
        .args(args.iter().copied())
        .timeout(Duration::from_secs(30))
}

type Chunks = Arc<Mutex<Vec<(Stream, String)>>>;

fn collector() -> (Chunks, impl FnMut(Stream, &str) + Send) {
    let chunks: Chunks = Arc::default();
    let sink = chunks.clone();
    (chunks, move |s, t: &str| {
        sink.lock().unwrap().push((s, t.to_owned()))
    })
}

fn joined(chunks: &Chunks, stream: Stream) -> String {
    chunks
        .lock()
        .unwrap()
        .iter()
        .filter(|(s, _)| *s == stream)
        .map(|(_, t)| t.as_str())
        .collect()
}

#[cfg(windows)]
fn is_alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    // SAFETY: the handle is closed before returning.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return false;
        }
        let mut code = 0u32;
        let ok = GetExitCodeProcess(h, &mut code);
        CloseHandle(h);
        ok != 0 && code == STILL_ACTIVE as u32
    }
}

/// Wait until the grandchild wrote its pid, then until it has gone.
async fn assert_grandchild_ends(pidfile: &Path) {
    let pid: u32 = std::fs::read_to_string(pidfile)
        .expect("grandchild pid written")
        .trim()
        .parse()
        .unwrap();
    let until = Instant::now() + Duration::from_secs(5);
    while is_alive(pid) {
        assert!(Instant::now() < until, "grandchild {pid} is still running");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn stdout_and_stderr_are_captured_separately() {
    let dir = tempfile::tempdir().unwrap();
    let (chunks, sink) = collector();
    let out = runner()
        .run(
            &child(dir.path(), &["both"]),
            &CancellationToken::new(),
            sink,
        )
        .await
        .unwrap();

    assert_eq!(out.termination, Termination::Exited { code: 0 });
    assert_eq!(out.stdout.text.trim(), "to stdout");
    assert_eq!(out.stderr.text.trim(), "to stderr");
    assert_eq!(joined(&chunks, Stream::Stdout).trim(), "to stdout");
    assert_eq!(joined(&chunks, Stream::Stderr).trim(), "to stderr");
}

#[tokio::test]
async fn exit_codes_are_reported() {
    let dir = tempfile::tempdir().unwrap();
    let out = runner()
        .run(
            &child(dir.path(), &["exit", "3"]),
            &CancellationToken::new(),
            |_, _| {},
        )
        .await
        .unwrap();
    assert_eq!(out.termination, Termination::Exited { code: 3 });
}

#[tokio::test]
async fn arguments_arrive_verbatim_without_a_shell() {
    let dir = tempfile::tempdir().unwrap();
    let args = [
        "args",
        "two words",
        "a&b|c",
        "%PATH%",
        "$(whoami)",
        "q\"uote",
        "naïve",
    ];
    let out = runner()
        .run(
            &child(dir.path(), &args),
            &CancellationToken::new(),
            |_, _| {},
        )
        .await
        .unwrap();
    let lines: Vec<&str> = out.stdout.text.lines().collect();
    assert_eq!(lines, &args[1..]);
}

#[tokio::test]
async fn environment_overrides_apply_and_git_variables_are_removed() {
    let dir = tempfile::tempdir().unwrap();
    let spec = child(dir.path(), &["env", "VERITY_TEST_VALUE"]).env("VERITY_TEST_VALUE", "set");
    let out = runner()
        .run(&spec, &CancellationToken::new(), |_, _| {})
        .await
        .unwrap();
    assert_eq!(out.stdout.text.trim(), "set");

    // SAFETY: test-only; no other thread reads this variable.
    unsafe { std::env::set_var("GIT_DIR", r"C:\elsewhere\.git") };
    let out = runner()
        .run(
            &child(dir.path(), &["env", "GIT_DIR"]),
            &CancellationToken::new(),
            |_, _| {},
        )
        .await
        .unwrap();
    unsafe { std::env::remove_var("GIT_DIR") };
    assert_eq!(out.stdout.text.trim(), "");
}

#[tokio::test]
async fn timeout_kills_grandchildren() {
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("grandchild.pid");
    let spec = child(
        dir.path(),
        &["grandchild", pidfile.to_str().unwrap(), "sleep"],
    )
    .timeout(Duration::from_secs(2));

    let started = Instant::now();
    let out = runner()
        .run(&spec, &CancellationToken::new(), |_, _| {})
        .await
        .unwrap();

    assert_eq!(out.termination, Termination::TimedOut);
    assert!(started.elapsed() < Duration::from_secs(15));
    assert!(out.stdout.text.contains("started"));
    assert_grandchild_ends(&pidfile).await;
}

#[tokio::test]
async fn processes_left_behind_after_a_normal_exit_are_ended() {
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("orphan.pid");
    // The main process exits at once; its child holds the output pipes open.
    let spec = child(
        dir.path(),
        &["grandchild", pidfile.to_str().unwrap(), "exit"],
    );

    let started = Instant::now();
    let out = runner()
        .run(&spec, &CancellationToken::new(), |_, _| {})
        .await
        .unwrap();

    assert_eq!(out.termination, Termination::Exited { code: 0 });
    // Well under the 5 s the runner would wait for pipes the orphan holds open.
    assert!(
        started.elapsed() < Duration::from_secs(4),
        "waited on the orphan"
    );
    assert_grandchild_ends(&pidfile).await;
}

#[tokio::test]
async fn cancel_mid_output_stops_the_process() {
    let dir = tempfile::tempdir().unwrap();
    let cancel = CancellationToken::new();
    let trigger = cancel.clone();
    let (chunks, mut sink) = collector();
    let seen = chunks.clone();
    let spec = child(dir.path(), &["tick", "1000", "20"]);

    let out = runner()
        .run(&spec, &cancel, move |s, t| {
            sink(s, t);
            if seen.lock().unwrap().len() >= 3 {
                trigger.cancel();
            }
        })
        .await
        .unwrap();

    assert_eq!(out.termination, Termination::Cancelled);
    let text = joined(&chunks, Stream::Stdout);
    assert!(text.contains("tick 0"));
    assert!(!text.contains("tick 999"), "ran to the end");
}

#[tokio::test]
async fn an_already_cancelled_token_starts_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let cancel = CancellationToken::new();
    cancel.cancel();
    let out = runner()
        .run(&child(dir.path(), &["sleep", "10000"]), &cancel, |_, _| {})
        .await
        .unwrap();
    assert_eq!(out.termination, Termination::Cancelled);
    assert_eq!(out.duration, Duration::ZERO);
}

#[tokio::test]
async fn huge_output_is_streamed_and_retained_within_bounds() {
    let dir = tempfile::tempdir().unwrap();
    let total = 64 * 1024 * 1024;
    let mut streamed = 0usize;
    let out = ProcessRunner::new()
        .with_elevation_policy(ElevationPolicy::Allow)
        .with_retained_bytes(64 * 1024)
        .run(
            &child(dir.path(), &["flood", &total.to_string()]),
            &CancellationToken::new(),
            |_, t| streamed += t.len(),
        )
        .await
        .unwrap();

    assert_eq!(out.termination, Termination::Exited { code: 0 });
    assert_eq!(streamed, total);
    assert_eq!(out.stdout.total_bytes, total as u64);
    assert!(out.stdout.truncated);
    assert!(out.stdout.text.len() < 70 * 1024);
    assert!(out.stdout.text.contains("bytes of output omitted"));
}

#[tokio::test]
async fn non_utf8_output_is_decoded_lossily() {
    let dir = tempfile::tempdir().unwrap();
    let (chunks, sink) = collector();
    let out = runner()
        .run(
            &child(dir.path(), &["invalid-utf8"]),
            &CancellationToken::new(),
            sink,
        )
        .await
        .unwrap();

    assert_eq!(out.stdout.text, "bad \u{FFFD}\u{FFFD} bytes\né\n");
    // The character split across two writes is streamed whole.
    assert_eq!(joined(&chunks, Stream::Stdout), out.stdout.text);
}

#[tokio::test]
async fn missing_programs_and_folders_are_errors() {
    let dir = tempfile::tempdir().unwrap();
    let spec = ProcessSpec::new("verity-no-such-program", dir.path());
    assert!(matches!(
        runner()
            .run(&spec, &CancellationToken::new(), |_, _| {})
            .await,
        Err(RunnerError::ProgramNotFound(_))
    ));
    let spec = child(&dir.path().join("gone"), &["exit", "0"]);
    assert!(matches!(
        runner()
            .run(&spec, &CancellationToken::new(), |_, _| {})
            .await,
        Err(RunnerError::WorkingDirectoryMissing(_))
    ));
}

/// A `bin ü` folder holding `tool.cmd`, which forwards its arguments to the
/// test child.
fn shim_dir(root: &Path) -> PathBuf {
    let bin = root.join("bin ü");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(
        bin.join("tool.cmd"),
        format!("@echo off\r\n\"{CHILD}\" args %*\r\n"),
    )
    .unwrap();
    bin
}

#[tokio::test]
async fn cmd_shims_resolve_from_path_and_receive_plain_arguments() {
    let dir = tempfile::tempdir().unwrap();
    let bin = shim_dir(dir.path());
    let spec = ProcessSpec::new("tool", dir.path())
        .args(["run", "two words", r"C:\a b\c"])
        .env("PATH", bin.as_os_str());

    let out = runner()
        .run(&spec, &CancellationToken::new(), |_, _| {})
        .await
        .unwrap();

    assert_eq!(out.termination, Termination::Exited { code: 0 });
    assert_eq!(out.program, bin.join("tool.cmd"));
    let lines: Vec<&str> = out.stdout.text.lines().collect();
    assert_eq!(lines, ["run", "two words", r"C:\a b\c"]);
}

#[tokio::test]
async fn cmd_shims_never_receive_metacharacters() {
    let dir = tempfile::tempdir().unwrap();
    let bin = shim_dir(dir.path());
    let marker = dir.path().join("pwned.txt");
    let spec = ProcessSpec::new("tool", dir.path())
        .args([OsString::from(format!(
            "x & echo pwned > \"{}\"",
            marker.display()
        ))])
        .env("PATH", bin.as_os_str());

    let err = runner()
        .run(&spec, &CancellationToken::new(), |_, _| {})
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        RunnerError::UnsafeBatchArgument { index: 0, .. }
    ));
    assert!(!marker.exists());
}

#[tokio::test]
async fn a_program_planted_in_the_working_directory_is_not_run() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("planted-ran.txt");
    std::fs::write(
        dir.path().join("npm.cmd"),
        format!("@echo off\r\necho x > \"{}\"\r\n", marker.display()),
    )
    .unwrap();
    let empty = dir.path().join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let spec = ProcessSpec::new("npm", dir.path()).env("PATH", empty.as_os_str());

    let err = runner()
        .run(&spec, &CancellationToken::new(), |_, _| {})
        .await
        .unwrap_err();
    assert!(matches!(err, RunnerError::ProgramNotFound(_)));
    assert!(!marker.exists());
}

#[tokio::test]
async fn installed_npm_and_pnpm_shims_run() {
    let dir = tempfile::tempdir().unwrap();
    let mut ran = 0;
    for tool in ["npm", "pnpm"] {
        let spec = ProcessSpec::new(tool, dir.path())
            .args(["--version"])
            .timeout(Duration::from_secs(60));
        match runner()
            .run(&spec, &CancellationToken::new(), |_, _| {})
            .await
        {
            Ok(out) => {
                assert_eq!(
                    out.termination,
                    Termination::Exited { code: 0 },
                    "{tool}: {out:?}"
                );
                assert!(
                    out.stdout
                        .text
                        .trim()
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_ascii_digit()),
                    "{tool}: {:?}",
                    out.stdout.text
                );
                ran += 1;
            }
            Err(RunnerError::ProgramNotFound(_)) => eprintln!("{tool} not installed; skipped"),
            Err(err) => panic!("{tool}: {err}"),
        }
    }
    eprintln!("{ran} package manager shim(s) ran");
}

#[tokio::test]
async fn nothing_runs_while_elevated() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("ran.pid");
    let spec = child(
        dir.path(),
        &["grandchild", marker.to_str().unwrap(), "exit"],
    );

    let err = ProcessRunner::new()
        .with_elevation_probe(|| Ok(true))
        .run(&spec, &CancellationToken::new(), |_, _| {})
        .await
        .unwrap_err();
    assert!(matches!(err, RunnerError::Elevated));
    assert!(!marker.exists());

    // An unreadable token counts as elevated.
    let err = ProcessRunner::new()
        .with_elevation_probe(|| Err(std::io::Error::other("no token")))
        .run(&spec, &CancellationToken::new(), |_, _| {})
        .await
        .unwrap_err();
    assert!(matches!(err, RunnerError::Elevated));
}

#[tokio::test]
async fn the_real_elevation_check_decides() {
    let dir = tempfile::tempdir().unwrap();
    let elevated = current_process_is_elevated().unwrap();
    let result = ProcessRunner::new()
        .run(
            &child(dir.path(), &["exit", "0"]),
            &CancellationToken::new(),
            |_, _| {},
        )
        .await;
    eprintln!("this test process is elevated: {elevated}");
    if elevated {
        assert!(matches!(result, Err(RunnerError::Elevated)));
    } else {
        assert_eq!(result.unwrap().termination, Termination::Exited { code: 0 });
    }
}
