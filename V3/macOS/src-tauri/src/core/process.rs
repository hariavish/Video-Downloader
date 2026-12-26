use std::path::Path;
use std::sync::Arc;
use thiserror::Error;
use tokio::sync::mpsc;

#[derive(Debug, Error)]
pub enum ProcessError {
    #[error("Failed to create POSIX process group: {0}")]
    ProcessGroup(std::io::Error),
    #[error("Failed to create process pipes: {0}")]
    PipeCreation(std::io::Error),
    #[error("Failed to spawn process '{program}': {source}")]
    Spawn {
        program: String,
        #[source]
        source: std::io::Error,
    },
}

#[derive(Debug, Clone)]
pub enum OutputLine {
    Stdout(String),
    Stderr(String),
}

#[derive(Debug, Clone, Copy)]
pub struct ExitStatusSummary {
    pub exit_code: i32,
    pub success: bool,
}

pub const DEFAULT_MAX_LINE_BYTES: usize = 64 * 1024;
pub const JSON_MAX_LINE_BYTES: usize = 32 * 1024 * 1024;
const OUTPUT_CHANNEL_CAPACITY: usize = 2048;

fn spawn_stream_reader<R: std::io::Read + Send + 'static>(
    mut reader: R,
    tx: mpsc::Sender<OutputLine>,
    is_stdout: bool,
    max_line_bytes: usize,
) {
    std::thread::spawn(move || {
        let mut chunk = [0u8; 8192];
        let mut line_buf: Vec<u8> = Vec::with_capacity(512);
        let mut discarding_overflow = false;
        loop {
            match reader.read(&mut chunk) {
                Ok(0) | Err(_) => {
                    if !line_buf.is_empty() {
                        let line = String::from_utf8_lossy(&line_buf)
                            .trim_end_matches(['\r', '\n'])
                            .to_string();
                        let msg = if is_stdout {
                            OutputLine::Stdout(line)
                        } else {
                            OutputLine::Stderr(line)
                        };
                        let _ = tx.blocking_send(msg);
                    }
                    break;
                }
                Ok(n) => {
                    for &b in &chunk[..n] {
                        if b == b'\n' {
                            let line = String::from_utf8_lossy(&line_buf)
                                .trim_end_matches(['\r', '\n'])
                                .to_string();
                            line_buf.clear();
                            discarding_overflow = false;
                            let msg = if is_stdout {
                                OutputLine::Stdout(line)
                            } else {
                                OutputLine::Stderr(line)
                            };
                            if tx.blocking_send(msg).is_err() {
                                return;
                            }
                        } else if !discarding_overflow {
                            if line_buf.len() < max_line_bytes {
                                line_buf.push(b);
                            } else {
                                discarding_overflow = true;
                            }
                        }
                    }
                }
            }
        }
    });
}

#[cfg(unix)]
mod unix_impl {
    use super::*;
    use std::os::unix::process::CommandExt;
    use std::process::{Child, Command, Stdio};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;

    pub struct ManagedProcess {
        child: Mutex<Option<Child>>,
        pgid: libc::pid_t,
        pid: u32,
        terminated: AtomicBool,
        reaped: Arc<AtomicBool>,
    }

    impl ManagedProcess {
        pub fn pid(&self) -> u32 {
            self.pid
        }

        /// Atomically terminates the process and every descendant inside its dedicated POSIX process group (`pgid`).
        /// Sends SIGTERM first, then escalates to SIGKILL shortly after if the process group has not been reaped.
        pub fn terminate_tree(&self) {
            if self.terminated.swap(true, Ordering::SeqCst) || self.reaped.load(Ordering::SeqCst) {
                return;
            }
            let pgid = self.pgid;
            if pgid > 1 {
                unsafe {
                    let _ = libc::killpg(pgid, libc::SIGTERM);
                }
                let reaped_flag = Arc::clone(&self.reaped);
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(250));
                    if !reaped_flag.load(Ordering::SeqCst) {
                        unsafe {
                            let _ = libc::killpg(pgid, libc::SIGKILL);
                        }
                    }
                });
            }
        }

        /// Blocks until the primary process exits and reaps it before any further signal targets its PGID.
        pub fn wait_blocking(&self) -> ExitStatusSummary {
            let child_opt = {
                let mut guard = self.child.lock().unwrap_or_else(|e| e.into_inner());
                guard.take()
            };
            let status = child_opt.and_then(|mut c| c.wait().ok());
            self.reaped.store(true, Ordering::SeqCst);
            match status {
                Some(st) => {
                    let code = st.code().unwrap_or(1);
                    ExitStatusSummary {
                        exit_code: code,
                        success: st.success() && !self.terminated.load(Ordering::SeqCst),
                    }
                }
                None => ExitStatusSummary {
                    exit_code: 1,
                    success: false,
                },
            }
        }
    }

    impl Drop for ManagedProcess {
        fn drop(&mut self) {
            self.terminate_tree();
        }
    }

    pub struct SpawnedProcess {
        pub handle: Arc<ManagedProcess>,
        pub output_rx: mpsc::Receiver<OutputLine>,
    }

    pub fn spawn_in_job(
        program: &str,
        args: &[String],
        cwd: Option<&Path>,
    ) -> Result<SpawnedProcess, ProcessError> {
        spawn_in_job_with_limit(program, args, cwd, DEFAULT_MAX_LINE_BYTES)
    }

    /// Spawns `program` inside its own POSIX process group (`process_group(0)`),
    /// ensuring `terminate_tree()` kills the entire descendant tree (`yt-dlp` + `ffmpeg`) cleanly.
    pub fn spawn_in_job_with_limit(
        program: &str,
        args: &[String],
        cwd: Option<&Path>,
        stdout_max_line_bytes: usize,
    ) -> Result<SpawnedProcess, ProcessError> {
        let mut cmd = Command::new(program);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0);

        if let Some(dir) = cwd {
            cmd.current_dir(dir);
        }

        let mut child = cmd.spawn().map_err(|source| ProcessError::Spawn {
            program: program.to_string(),
            source,
        })?;
        let pid = child.id();
        let pgid = pid as libc::pid_t;
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        let (tx, rx) = mpsc::channel(OUTPUT_CHANNEL_CAPACITY);
        if let Some(out) = stdout {
            spawn_stream_reader(out, tx.clone(), true, stdout_max_line_bytes.max(1024));
        }
        if let Some(err) = stderr {
            spawn_stream_reader(err, tx, false, DEFAULT_MAX_LINE_BYTES);
        }

        let handle = Arc::new(ManagedProcess {
            child: Mutex::new(Some(child)),
            pgid,
            pid,
            terminated: AtomicBool::new(false),
            reaped: Arc::new(AtomicBool::new(false)),
        });

        Ok(SpawnedProcess {
            handle,
            output_rx: rx,
        })
    }
}

/// Non-Unix portable std::process implementation so cross-platform unit tests can compile and
/// validate logic on non-macOS hosts without Windows FFI dependencies.
#[cfg(not(unix))]
mod portable_impl {
    use super::*;
    use std::process::{Child, Command, Stdio};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;

    pub struct ManagedProcess {
        child: Mutex<Option<Child>>,
        pid: u32,
        terminated: AtomicBool,
        reaped: AtomicBool,
    }

    impl ManagedProcess {
        pub fn pid(&self) -> u32 {
            self.pid
        }

        pub fn terminate_tree(&self) {
            if !self.terminated.swap(true, Ordering::SeqCst) && !self.reaped.load(Ordering::SeqCst)
            {
                if let Ok(mut guard) = self.child.lock() {
                    if let Some(child) = guard.as_mut() {
                        let _ = child.kill();
                    }
                }
                #[cfg(windows)]
                {
                    let _ = std::process::Command::new("taskkill")
                        .args(["/F", "/T", "/PID", &self.pid.to_string()])
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .status();
                }
            }
        }

        pub fn wait_blocking(&self) -> ExitStatusSummary {
            let child_opt = {
                let mut guard = self.child.lock().unwrap_or_else(|e| e.into_inner());
                guard.take()
            };
            let status = child_opt.and_then(|mut c| c.wait().ok());
            self.reaped.store(true, Ordering::SeqCst);
            match status {
                Some(st) => {
                    let code = st.code().unwrap_or(1);
                    ExitStatusSummary {
                        exit_code: code,
                        success: st.success() && !self.terminated.load(Ordering::SeqCst),
                    }
                }
                None => ExitStatusSummary {
                    exit_code: 1,
                    success: false,
                },
            }
        }
    }

    impl Drop for ManagedProcess {
        fn drop(&mut self) {
            self.terminate_tree();
        }
    }

    pub struct SpawnedProcess {
        pub handle: Arc<ManagedProcess>,
        pub output_rx: mpsc::Receiver<OutputLine>,
    }

    pub fn spawn_in_job(
        program: &str,
        args: &[String],
        cwd: Option<&Path>,
    ) -> Result<SpawnedProcess, ProcessError> {
        spawn_in_job_with_limit(program, args, cwd, DEFAULT_MAX_LINE_BYTES)
    }

    pub fn spawn_in_job_with_limit(
        program: &str,
        args: &[String],
        cwd: Option<&Path>,
        stdout_max_line_bytes: usize,
    ) -> Result<SpawnedProcess, ProcessError> {
        let mut cmd = Command::new(program);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(dir) = cwd {
            cmd.current_dir(dir);
        }

        let mut child = cmd.spawn().map_err(|source| ProcessError::Spawn {
            program: program.to_string(),
            source,
        })?;
        let pid = child.id();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        let (tx, rx) = mpsc::channel(OUTPUT_CHANNEL_CAPACITY);
        if let Some(out) = stdout {
            spawn_stream_reader(out, tx.clone(), true, stdout_max_line_bytes.max(1024));
        }
        if let Some(err) = stderr {
            spawn_stream_reader(err, tx, false, DEFAULT_MAX_LINE_BYTES);
        }

        Ok(SpawnedProcess {
            handle: Arc::new(ManagedProcess {
                child: Mutex::new(Some(child)),
                pid,
                terminated: AtomicBool::new(false),
                reaped: AtomicBool::new(false),
            }),
            output_rx: rx,
        })
    }
}

#[cfg(unix)]
pub use unix_impl::*;

#[cfg(not(unix))]
pub use portable_impl::*;
