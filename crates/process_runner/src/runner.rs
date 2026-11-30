use std::ffi::{OsStr, OsString};
use std::io;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::{Duration, Instant};

use tokio::io::AsyncReadExt;
use tokio::process::Command;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::error::{RunnerError, RunnerResult};
use crate::output::{RetainedOutput, Retainer, Utf8Stream};
use crate::resolve::{check_batch_args, resolve_program};

/// Default bytes kept per stream (half from the start, half from the end).
pub const DEFAULT_RETAINED_BYTES: usize = 1024 * 1024;

/// How long to wait for output pipes to close once the process tree is gone.
const DRAIN_LIMIT: Duration = Duration::from_secs(5);

/// Variables that would point Git at another repository. Checks often run
/// Git (directly or through build tools); Verity's own environment must not
/// redirect them.
const SCRUBBED_ENV: [&str; 6] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
];

/// One process to run. `program` and `args` are passed to the OS as an
/// argument array; nothing is ever joined into a shell command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessSpec {
    /// A bare name looked up on `PATH`, a path relative to `cwd`, or an
    /// absolute path. See [`resolve_program`].
    pub program: OsString,
    pub args: Vec<OsString>,
    pub cwd: PathBuf,
    /// Variables to set on top of the inherited environment.
    pub env: Vec<(OsString, OsString)>,
    pub timeout: Duration,
}

impl ProcessSpec {
    pub fn new(program: impl Into<OsString>, cwd: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            cwd: cwd.into(),
            env: Vec::new(),
            timeout: Duration::from_secs(10 * 60),
        }
    }

    pub fn args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<OsString>,
    {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }

    pub fn env(mut self, key: impl Into<OsString>, value: impl Into<OsString>) -> Self {
        self.env.push((key.into(), value.into()));
        self
    }

    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// The `PATH` the process will see: the spec's own, else Verity's.
    fn path_var(&self) -> Option<OsString> {
        self.env_override("PATH")
            .or_else(|| std::env::var_os("PATH"))
    }

    fn pathext(&self) -> Option<OsString> {
        self.env_override("PATHEXT")
            .or_else(|| std::env::var_os("PATHEXT"))
    }

    fn env_override(&self, name: &str) -> Option<OsString> {
        self.env
            .iter()
            .rev()
            .find(|(k, _)| k.to_string_lossy().eq_ignore_ascii_case(name))
            .map(|(_, v)| v.clone())
    }
}

/// Which output stream a chunk came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Stream {
    Stdout,
    Stderr,
}

/// How the process ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Termination {
    Exited {
        code: i32,
    },
    /// The time limit passed; the whole process tree was ended.
    TimedOut,
    /// Cancelled by the caller; the whole process tree was ended.
    Cancelled,
}

/// A process that started and ended, one way or another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// The executable actually launched.
    pub program: PathBuf,
    pub termination: Termination,
    pub duration: Duration,
    pub stdout: RetainedOutput,
    pub stderr: RetainedOutput,
}

/// Whether to run anything while Verity itself is elevated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElevationPolicy {
    /// Refuse with [`RunnerError::Elevated`]. The app always uses this.
    Refuse,
    /// Run anyway. Only for test environments that are elevated by design
    /// (CI runners), never for the app.
    Allow,
}

/// Runs processes safely: resolved programs, argument arrays, a job object
/// per run, time limits, cancellation, and bounded retained output.
#[derive(Debug, Clone)]
pub struct ProcessRunner {
    retained_bytes: usize,
    elevation: ElevationPolicy,
    elevation_probe: fn() -> io::Result<bool>,
}

impl Default for ProcessRunner {
    fn default() -> Self {
        Self::new()
    }
}

impl ProcessRunner {
    pub fn new() -> Self {
        Self {
            retained_bytes: DEFAULT_RETAINED_BYTES,
            elevation: ElevationPolicy::Refuse,
            elevation_probe: crate::job::is_elevated,
        }
    }

    /// Bytes kept per stream; output beyond it is counted and dropped.
    pub fn with_retained_bytes(mut self, bytes: usize) -> Self {
        self.retained_bytes = bytes.max(2);
        self
    }

    pub fn with_elevation_policy(mut self, policy: ElevationPolicy) -> Self {
        self.elevation = policy;
        self
    }

    /// Replace the elevation check (tests).
    #[doc(hidden)]
    pub fn with_elevation_probe(mut self, probe: fn() -> io::Result<bool>) -> Self {
        self.elevation_probe = probe;
        self
    }

    /// Whether [`run`](Self::run) would refuse because Verity is elevated.
    pub fn refuses_elevated(&self) -> bool {
        self.elevation == ElevationPolicy::Refuse
            // If elevation cannot be read, assume the worst.
            && (self.elevation_probe)().unwrap_or(true)
    }

    /// Run `spec` to completion, timeout or cancellation, calling
    /// `on_output` with each decoded chunk as it arrives.
    ///
    /// On timeout or cancel every process in the tree is ended. When the
    /// main process exits on its own, anything it left running is ended
    /// too, so no check leaves processes behind.
    pub async fn run<F>(
        &self,
        spec: &ProcessSpec,
        cancel: &CancellationToken,
        mut on_output: F,
    ) -> RunnerResult<Outcome>
    where
        F: FnMut(Stream, &str) + Send,
    {
        if self.refuses_elevated() {
            return Err(RunnerError::Elevated);
        }
        if !spec.cwd.is_dir() {
            return Err(RunnerError::WorkingDirectoryMissing(
                spec.cwd.display().to_string(),
            ));
        }
        let path_var = spec.path_var();
        let pathext = spec.pathext();
        let program = resolve_program(
            &spec.program,
            &spec.cwd,
            path_var.as_deref(),
            pathext.as_deref(),
        )?;
        if program.is_batch {
            check_batch_args(&spec.args)?;
        }

        let mut cmd = Command::new(&program.path);
        for key in SCRUBBED_ENV {
            cmd.env_remove(key);
        }
        cmd.args(&spec.args)
            .envs(spec.env.iter().map(|(k, v)| (k.as_os_str(), v.as_os_str())))
            .current_dir(&spec.cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(crate::job::CREATE_SUSPENDED | crate::job::CREATE_NO_WINDOW);

        if cancel.is_cancelled() {
            return Ok(Outcome {
                program: program.path,
                termination: Termination::Cancelled,
                duration: Duration::ZERO,
                stdout: Retainer::new(2).finish(),
                stderr: Retainer::new(2).finish(),
            });
        }

        let started = Instant::now();
        let mut child = cmd.spawn().map_err(RunnerError::Spawn)?;
        let tree = match ProcessTree::contain(&mut child) {
            Ok(tree) => tree,
            Err(err) => {
                let _ = child.start_kill();
                return Err(RunnerError::Job(err));
            }
        };

        let (tx, mut rx) = mpsc::channel::<(Stream, Vec<u8>)>(64);
        let readers = [
            child
                .stdout
                .take()
                .map(|r| tokio::spawn(pump(r, Stream::Stdout, tx.clone()))),
            child
                .stderr
                .take()
                .map(|r| tokio::spawn(pump(r, Stream::Stderr, tx.clone()))),
        ];
        drop(tx);

        let mut sink = Sink::new(self.retained_bytes);
        let deadline = tokio::time::sleep(spec.timeout);
        tokio::pin!(deadline);

        let termination = loop {
            tokio::select! {
                // Order matters: a flood of output must not starve the timer
                // or the cancel signal.
                biased;
                _ = cancel.cancelled() => break Termination::Cancelled,
                _ = &mut deadline => break Termination::TimedOut,
                status = child.wait() => {
                    let code = status.map_err(RunnerError::Spawn)?.code().unwrap_or(-1);
                    break Termination::Exited { code };
                }
                Some((stream, bytes)) = rx.recv() => sink.push(stream, &bytes, &mut on_output),
            }
        };

        // End the tree: everything on timeout or cancel, and whatever the
        // main process left behind when it exited on its own.
        tree.terminate();
        let _ = child.start_kill();
        let _ = tokio::time::timeout(DRAIN_LIMIT, child.wait()).await;
        let duration = started.elapsed();

        let drained = tokio::time::timeout(DRAIN_LIMIT, async {
            while let Some((stream, bytes)) = rx.recv().await {
                sink.push(stream, &bytes, &mut on_output);
            }
        })
        .await;
        if drained.is_err() {
            tracing::warn!(program = %program.path.display(), "output pipes stayed open after the process tree ended");
        }
        for reader in readers.into_iter().flatten() {
            reader.abort();
        }

        let (stdout, stderr) = sink.finish(&mut on_output);
        Ok(Outcome {
            program: program.path,
            termination,
            duration,
            stdout,
            stderr,
        })
    }
}

async fn pump<R>(mut reader: R, stream: Stream, tx: mpsc::Sender<(Stream, Vec<u8>)>)
where
    R: tokio::io::AsyncRead + Unpin,
{
    let mut buf = vec![0u8; 16 * 1024];
    loop {
        match reader.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if tx.send((stream, buf[..n].to_vec())).await.is_err() {
                    break;
                }
            }
        }
    }
}

/// Per-stream decoding and retention.
struct Sink {
    out: (Utf8Stream, Retainer),
    err: (Utf8Stream, Retainer),
}

impl Sink {
    fn new(limit: usize) -> Self {
        Self {
            out: (Utf8Stream::default(), Retainer::new(limit)),
            err: (Utf8Stream::default(), Retainer::new(limit)),
        }
    }

    fn push<F: FnMut(Stream, &str)>(&mut self, stream: Stream, bytes: &[u8], f: &mut F) {
        let (decoder, retainer) = match stream {
            Stream::Stdout => &mut self.out,
            Stream::Stderr => &mut self.err,
        };
        retainer.push(bytes);
        let text = decoder.push(bytes);
        if !text.is_empty() {
            f(stream, &text);
        }
    }

    fn finish<F: FnMut(Stream, &str)>(mut self, f: &mut F) -> (RetainedOutput, RetainedOutput) {
        for (stream, (decoder, _)) in [
            (Stream::Stdout, &mut self.out),
            (Stream::Stderr, &mut self.err),
        ] {
            let rest = decoder.finish();
            if !rest.is_empty() {
                f(stream, &rest);
            }
        }
        (self.out.1.finish(), self.err.1.finish())
    }
}

/// The job holding a child and its descendants.
struct ProcessTree {
    #[cfg(windows)]
    job: crate::job::Job,
}

impl ProcessTree {
    /// Put the (suspended) child in a new job, then let it run.
    #[cfg(windows)]
    fn contain(child: &mut tokio::process::Child) -> io::Result<Self> {
        let job = crate::job::Job::new()?;
        let handle = child
            .raw_handle()
            .ok_or_else(|| io::Error::other("child has no process handle"))?;
        job.assign(handle as _)?;
        let pid = child
            .id()
            .ok_or_else(|| io::Error::other("child has no process id"))?;
        crate::job::resume_process(pid)?;
        Ok(Self { job })
    }

    #[cfg(not(windows))]
    fn contain(_child: &mut tokio::process::Child) -> io::Result<Self> {
        Ok(Self {})
    }

    fn terminate(&self) {
        #[cfg(windows)]
        {
            self.job.terminate();
            if let Ok(n) = self.job.active_processes()
                && n > 0
            {
                tracing::debug!(remaining = n, "job still reports live processes");
            }
        }
    }
}

/// Resolve the program a spec names without running it, for showing the
/// user what would execute.
pub fn resolve_spec_program(spec: &ProcessSpec) -> RunnerResult<PathBuf> {
    let path_var = spec.path_var();
    let pathext = spec.pathext();
    Ok(resolve_program(
        &spec.program,
        &spec.cwd,
        path_var.as_deref(),
        pathext.as_deref().map(OsStr::new),
    )?
    .path)
}
