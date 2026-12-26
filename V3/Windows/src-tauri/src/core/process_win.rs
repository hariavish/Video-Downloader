use std::path::Path;
use std::sync::Arc;
use thiserror::Error;
use tokio::sync::mpsc;

#[derive(Debug, Error)]
pub enum ProcessError {
    #[error("Failed to create Win32 Job Object: {0}")]
    JobCreation(std::io::Error),
    #[error("Failed to configure Win32 Job Object limits: {0}")]
    JobConfig(std::io::Error),
    #[error("Failed to create process pipes: {0}")]
    PipeCreation(std::io::Error),
    #[error("Failed to spawn process '{program}': {source}")]
    Spawn {
        program: String,
        #[source]
        source: std::io::Error,
    },
    #[error("Failed to assign process to Job Object before resume: {0}")]
    JobAssign(std::io::Error),
    #[error("Failed to resume suspended process: {0}")]
    Resume(std::io::Error),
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

#[cfg(windows)]
mod win_impl {
    use super::*;
    use std::ffi::OsStr;
    use std::fs::File;
    use std::io::Read;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::FromRawHandle;
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows_sys::Win32::Foundation::{
        CloseHandle, SetHandleInformation, GENERIC_READ, HANDLE, HANDLE_FLAG_INHERIT,
        INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    use windows_sys::Win32::System::Pipes::CreatePipe;
    use windows_sys::Win32::System::Threading::{
        CreateProcessW, DeleteProcThreadAttributeList, GetExitCodeProcess,
        InitializeProcThreadAttributeList, ResumeThread, TerminateProcess,
        UpdateProcThreadAttribute, WaitForSingleObject, CREATE_NO_WINDOW, CREATE_SUSPENDED,
        EXTENDED_STARTUPINFO_PRESENT, INFINITE, LPPROC_THREAD_ATTRIBUTE_LIST, PROCESS_INFORMATION,
        PROC_THREAD_ATTRIBUTE_HANDLE_LIST, STARTF_USESTDHANDLES, STARTUPINFOEXW, STARTUPINFOW,
    };

    struct OwnedHandle(HANDLE);
    // Win32 kernel HANDLEs are thread-safe to close/wait/terminate across threads.
    unsafe impl Send for OwnedHandle {}
    unsafe impl Sync for OwnedHandle {}

    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
    }

    pub struct ManagedProcess {
        job: OwnedHandle,
        process: OwnedHandle,
        pid: u32,
        terminated: AtomicBool,
    }

    impl ManagedProcess {
        pub fn pid(&self) -> u32 {
            self.pid
        }

        /// Atomically terminates the process and every descendant inside its Job Object.
        pub fn terminate_tree(&self) {
            if !self.terminated.swap(true, Ordering::SeqCst) {
                unsafe {
                    TerminateJobObject(self.job.0, 1);
                }
            }
        }

        /// Blocks until the primary process exits and returns its exit code.
        pub fn wait_blocking(&self) -> ExitStatusSummary {
            unsafe {
                WaitForSingleObject(self.process.0, INFINITE);
                let mut code: u32 = 1;
                GetExitCodeProcess(self.process.0, &mut code);
                ExitStatusSummary {
                    exit_code: code as i32,
                    success: code == 0 && !self.terminated.load(Ordering::SeqCst),
                }
            }
        }
    }

    pub const DEFAULT_MAX_LINE_BYTES: usize = 64 * 1024;
    pub const JSON_MAX_LINE_BYTES: usize = 32 * 1024 * 1024;
    const OUTPUT_CHANNEL_CAPACITY: usize = 2048;

    pub struct SpawnedProcess {
        pub handle: Arc<ManagedProcess>,
        pub output_rx: mpsc::Receiver<OutputLine>,
    }

    fn to_wide_null(s: &OsStr) -> Vec<u16> {
        s.encode_wide().chain(std::iter::once(0)).collect()
    }

    /// Quotes an argument following standard Windows `CommandLineToArgvW` rules.
    pub fn quote_windows_arg(arg: &str) -> String {
        if !arg.is_empty() && !arg.chars().any(|c| c == ' ' || c == '\t' || c == '"') {
            return arg.to_string();
        }
        let mut out = String::from("\"");
        let mut backslashes = 0usize;
        for ch in arg.chars() {
            if ch == '\\' {
                backslashes += 1;
            } else if ch == '"' {
                out.push_str(&"\\".repeat(backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            } else {
                out.push_str(&"\\".repeat(backslashes));
                out.push(ch);
                backslashes = 0;
            }
        }
        out.push_str(&"\\".repeat(backslashes * 2));
        out.push('"');
        out
    }

    fn build_command_line(program: &str, args: &[String]) -> Vec<u16> {
        let mut cmd = quote_windows_arg(program);
        for a in args {
            cmd.push(' ');
            cmd.push_str(&quote_windows_arg(a));
        }
        OsStr::new(&cmd)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    unsafe fn create_inheritable_pipe() -> Result<(HANDLE, HANDLE), ProcessError> {
        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: null_mut(),
            bInheritHandle: 1,
        };
        let mut read_h: HANDLE = null_mut();
        let mut write_h: HANDLE = null_mut();
        if CreatePipe(&mut read_h, &mut write_h, &sa, 0) == 0 {
            return Err(ProcessError::PipeCreation(std::io::Error::last_os_error()));
        }
        // Only the child write end should be inherited.
        if SetHandleInformation(read_h, HANDLE_FLAG_INHERIT, 0) == 0 {
            let err = std::io::Error::last_os_error();
            CloseHandle(read_h);
            CloseHandle(write_h);
            return Err(ProcessError::PipeCreation(err));
        }
        Ok((read_h, write_h))
    }

    unsafe fn open_nul_stdin() -> HANDLE {
        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: null_mut(),
            bInheritHandle: 1,
        };
        let nul = to_wide_null(OsStr::new("NUL"));
        CreateFileW(
            nul.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            &sa,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            null_mut(),
        )
    }

    struct OwnedAttrList {
        _storage: Vec<u64>,
        ptr: LPPROC_THREAD_ATTRIBUTE_LIST,
        initialized: bool,
    }

    impl OwnedAttrList {
        unsafe fn new(handles: &[HANDLE]) -> Result<Self, ProcessError> {
            let mut size: usize = 0;
            InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut size);
            let words = size.div_ceil(std::mem::size_of::<u64>()).max(1);
            let mut storage = vec![0u64; words];
            let ptr = storage.as_mut_ptr() as LPPROC_THREAD_ATTRIBUTE_LIST;
            if InitializeProcThreadAttributeList(ptr, 1, 0, &mut size) == 0 {
                return Err(ProcessError::PipeCreation(std::io::Error::last_os_error()));
            }
            let list = Self {
                _storage: storage,
                ptr,
                initialized: true,
            };
            if UpdateProcThreadAttribute(
                list.ptr,
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                handles.as_ptr() as *const _,
                std::mem::size_of_val(handles),
                null_mut(),
                null(),
            ) == 0
            {
                return Err(ProcessError::PipeCreation(std::io::Error::last_os_error()));
            }
            Ok(list)
        }
    }

    impl Drop for OwnedAttrList {
        fn drop(&mut self) {
            if self.initialized {
                unsafe {
                    DeleteProcThreadAttributeList(self.ptr);
                }
            }
        }
    }

    /// Spawns `program` with `args` using `CREATE_SUSPENDED`, attaches it to a
    /// `KILL_ON_JOB_CLOSE` Win32 Job Object BEFORE `ResumeThread`, and restricts
    /// inherited handles via `PROC_THREAD_ATTRIBUTE_HANDLE_LIST` to prevent cross-thread
    /// pipe handle leaks.
    pub fn spawn_in_job(
        program: &str,
        args: &[String],
        cwd: Option<&Path>,
    ) -> Result<SpawnedProcess, ProcessError> {
        spawn_in_job_with_limit(program, args, cwd, DEFAULT_MAX_LINE_BYTES)
    }

    /// Spawns `program` inside a Win32 Job Object with an explicit per-line byte bound
    /// for stdout (useful for single-line JSON dumps such as `yt-dlp --dump-single-json`).
    pub fn spawn_in_job_with_limit(
        program: &str,
        args: &[String],
        cwd: Option<&Path>,
        stdout_max_line_bytes: usize,
    ) -> Result<SpawnedProcess, ProcessError> {
        unsafe {
            let job_raw = CreateJobObjectW(null(), null());
            if job_raw.is_null() {
                return Err(ProcessError::JobCreation(std::io::Error::last_os_error()));
            }
            let job = OwnedHandle(job_raw);

            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                &limits as *const _ as *const _,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            ) == 0
            {
                return Err(ProcessError::JobConfig(std::io::Error::last_os_error()));
            }

            let (stdout_read, stdout_write) = create_inheritable_pipe()?;
            let (stderr_read, stderr_write) = match create_inheritable_pipe() {
                Ok(p) => p,
                Err(e) => {
                    CloseHandle(stdout_read);
                    CloseHandle(stdout_write);
                    return Err(e);
                }
            };
            let stdin_nul = open_nul_stdin();

            let mut inherit_handles = vec![stdout_write, stderr_write];
            if stdin_nul != INVALID_HANDLE_VALUE && !stdin_nul.is_null() {
                inherit_handles.push(stdin_nul);
            }

            let attr_list = match OwnedAttrList::new(&inherit_handles) {
                Ok(list) => list,
                Err(e) => {
                    CloseHandle(stdout_read);
                    CloseHandle(stdout_write);
                    CloseHandle(stderr_read);
                    CloseHandle(stderr_write);
                    if stdin_nul != INVALID_HANDLE_VALUE && !stdin_nul.is_null() {
                        CloseHandle(stdin_nul);
                    }
                    return Err(e);
                }
            };

            let mut si_ex: STARTUPINFOEXW = std::mem::zeroed();
            si_ex.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
            si_ex.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
            si_ex.StartupInfo.hStdInput = if stdin_nul != INVALID_HANDLE_VALUE {
                stdin_nul
            } else {
                null_mut()
            };
            si_ex.StartupInfo.hStdOutput = stdout_write;
            si_ex.StartupInfo.hStdError = stderr_write;
            si_ex.lpAttributeList = attr_list.ptr;

            let mut pi: PROCESS_INFORMATION = std::mem::zeroed();
            let mut cmd_wide = build_command_line(program, args);
            let cwd_wide = cwd.map(|p| to_wide_null(p.as_os_str()));
            let cwd_ptr = cwd_wide.as_ref().map(|v| v.as_ptr()).unwrap_or(null());

            let created = CreateProcessW(
                null(),
                cmd_wide.as_mut_ptr(),
                null(),
                null(),
                1,
                CREATE_SUSPENDED | CREATE_NO_WINDOW | EXTENDED_STARTUPINFO_PRESENT,
                null(),
                cwd_ptr,
                &si_ex.StartupInfo as *const STARTUPINFOW,
                &mut pi,
            );

            drop(attr_list);
            drop(inherit_handles);

            // Parent must immediately close its copies of child-inherited write handles.
            CloseHandle(stdout_write);
            CloseHandle(stderr_write);
            if stdin_nul != INVALID_HANDLE_VALUE && !stdin_nul.is_null() {
                CloseHandle(stdin_nul);
            }

            if created == 0 {
                let err = std::io::Error::last_os_error();
                CloseHandle(stdout_read);
                CloseHandle(stderr_read);
                return Err(ProcessError::Spawn {
                    program: program.to_string(),
                    source: err,
                });
            }

            let proc_handle = OwnedHandle(pi.hProcess);
            let thread_handle = OwnedHandle(pi.hThread);

            // CRITICAL SAFEGUARD: Assign to Job Object BEFORE resuming the primary thread
            // so the child can never spawn unmanaged grandchildren.
            if AssignProcessToJobObject(job.0, proc_handle.0) == 0 {
                let err = std::io::Error::last_os_error();
                TerminateProcess(proc_handle.0, 1);
                CloseHandle(stdout_read);
                CloseHandle(stderr_read);
                return Err(ProcessError::JobAssign(err));
            }

            if ResumeThread(thread_handle.0) == u32::MAX {
                let err = std::io::Error::last_os_error();
                TerminateJobObject(job.0, 1);
                CloseHandle(stdout_read);
                CloseHandle(stderr_read);
                return Err(ProcessError::Resume(err));
            }
            drop(thread_handle);

            let (tx, rx) = mpsc::channel(OUTPUT_CHANNEL_CAPACITY);
            spawn_pipe_reader(
                stdout_read,
                tx.clone(),
                true,
                stdout_max_line_bytes.max(1024),
            );
            spawn_pipe_reader(stderr_read, tx, false, DEFAULT_MAX_LINE_BYTES);

            let handle = Arc::new(ManagedProcess {
                job,
                process: proc_handle,
                pid: pi.dwProcessId,
                terminated: AtomicBool::new(false),
            });

            Ok(SpawnedProcess {
                handle,
                output_rx: rx,
            })
        }
    }

    unsafe fn spawn_pipe_reader(
        raw_handle: HANDLE,
        tx: mpsc::Sender<OutputLine>,
        is_stdout: bool,
        max_line_bytes: usize,
    ) {
        let mut file = File::from_raw_handle(raw_handle as _);
        std::thread::spawn(move || {
            let mut chunk = [0u8; 8192];
            let mut line_buf: Vec<u8> = Vec::with_capacity(512);
            let mut discarding_overflow = false;
            loop {
                match file.read(&mut chunk) {
                    Ok(0) | Err(_) => {
                        if !line_buf.is_empty() {
                            let line = String::from_utf8_lossy(&line_buf)
                                .trim_end_matches(&['\r', '\n'][..])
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
                                    .trim_end_matches(&['\r', '\n'][..])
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
}

#[cfg(windows)]
pub use win_impl::*;
