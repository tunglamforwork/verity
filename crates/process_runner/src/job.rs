//! Windows Job Objects: every process a check starts, and every process
//! those start, is in one job, so a timeout or cancel ends the whole tree.
//!
//! The child is created suspended, put in the job, and only then resumed, so
//! it cannot start a grandchild outside the job first. The job is created
//! with `KILL_ON_JOB_CLOSE`: if Verity itself exits or crashes, the handle
//! closes and Windows ends everything still in it. Break-away is not
//! allowed.

use std::io;

#[cfg(windows)]
pub(crate) use imp::*;

#[cfg(windows)]
mod imp {
    use std::io;
    use std::mem::{size_of, zeroed};
    use std::ptr::null;

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
        QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
    };
    use windows_sys::Win32::System::Threading::{OpenThread, ResumeThread, THREAD_SUSPEND_RESUME};

    pub(crate) const CREATE_SUSPENDED: u32 =
        windows_sys::Win32::System::Threading::CREATE_SUSPENDED;
    pub(crate) const CREATE_NO_WINDOW: u32 =
        windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

    /// An owned job object handle. Closing it ends every process in the job.
    #[derive(Debug)]
    pub(crate) struct Job(HANDLE);

    // The handle is a kernel object reference, usable from any thread.
    unsafe impl Send for Job {}
    unsafe impl Sync for Job {}

    impl Job {
        pub(crate) fn new() -> io::Result<Self> {
            // SAFETY: plain Win32 calls with valid arguments; the handle is
            // owned by the returned value and closed on drop.
            unsafe {
                let handle = CreateJobObjectW(null(), null());
                if handle.is_null() {
                    return Err(io::Error::last_os_error());
                }
                let job = Job(handle);
                let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
                limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                if SetInformationJobObject(
                    job.0,
                    JobObjectExtendedLimitInformation,
                    (&raw const limits).cast(),
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                ) == 0
                {
                    return Err(io::Error::last_os_error());
                }
                Ok(job)
            }
        }

        /// Put a (suspended) process in the job.
        pub(crate) fn assign(&self, process: HANDLE) -> io::Result<()> {
            // SAFETY: `process` is a live handle owned by the caller's child.
            if unsafe { AssignProcessToJobObject(self.0, process) } == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }

        /// End every process in the job.
        pub(crate) fn terminate(&self) {
            // SAFETY: the handle is valid for the life of `self`.
            if unsafe { TerminateJobObject(self.0, 1) } == 0 {
                tracing::warn!(err = %io::Error::last_os_error(), "could not terminate job");
            }
        }

        /// Processes still running in the job.
        pub(crate) fn active_processes(&self) -> io::Result<u32> {
            // SAFETY: the buffer is the size the information class expects.
            unsafe {
                let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = zeroed();
                if QueryInformationJobObject(
                    self.0,
                    JobObjectBasicAccountingInformation,
                    (&raw mut info).cast(),
                    size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                    std::ptr::null_mut(),
                ) == 0
                {
                    return Err(io::Error::last_os_error());
                }
                Ok(info.ActiveProcesses)
            }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: closing the handle we own; KILL_ON_JOB_CLOSE ends the tree.
            unsafe { CloseHandle(self.0) };
        }
    }

    /// Resume every thread of a process created with `CREATE_SUSPENDED`.
    /// (A new process has one thread; the snapshot finds it by owner.)
    pub(crate) fn resume_process(pid: u32) -> io::Result<()> {
        // SAFETY: snapshot and thread handles are closed before returning.
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
            if snapshot == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            let mut entry: THREADENTRY32 = zeroed();
            entry.dwSize = size_of::<THREADENTRY32>() as u32;
            let mut resumed = 0;
            let mut more = Thread32First(snapshot, &mut entry) != 0;
            while more {
                if entry.th32OwnerProcessID == pid {
                    let thread = OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID);
                    if !thread.is_null() {
                        if ResumeThread(thread) != u32::MAX {
                            resumed += 1;
                        }
                        CloseHandle(thread);
                    }
                }
                more = Thread32Next(snapshot, &mut entry) != 0;
            }
            CloseHandle(snapshot);
            if resumed == 0 {
                return Err(io::Error::other("found no thread to resume"));
            }
            Ok(())
        }
    }

    /// Whether this process runs with an elevated (administrator) token.
    pub(crate) fn is_elevated() -> io::Result<bool> {
        use windows_sys::Win32::Security::{
            GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
        };
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
        // SAFETY: the token handle is closed before returning; the buffer is
        // the size TokenElevation expects.
        unsafe {
            let mut token: HANDLE = std::ptr::null_mut();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut elevation: TOKEN_ELEVATION = zeroed();
            let mut len = 0u32;
            let ok = GetTokenInformation(
                token,
                TokenElevation,
                (&raw mut elevation).cast(),
                size_of::<TOKEN_ELEVATION>() as u32,
                &mut len,
            );
            let err = io::Error::last_os_error();
            CloseHandle(token);
            if ok == 0 {
                return Err(err);
            }
            Ok(elevation.TokenIsElevated != 0)
        }
    }
}

/// Elevation cannot be detected off Windows; treat it as not elevated.
#[cfg(not(windows))]
pub(crate) fn is_elevated() -> io::Result<bool> {
    Ok(false)
}

/// Report elevation the way the runner consumes it.
pub fn current_process_is_elevated() -> io::Result<bool> {
    is_elevated()
}
