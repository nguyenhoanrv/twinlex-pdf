//! Process tree of one core run: the core starts the model gateway (and one of an earlier version of the app more), so stopping the core
//! means stopping the whole tree, including whatever is left behind after the main process has exited.
//!
//! - Unix: the process runs in its own process group (pgid equal to its pid). A stop request is SIGTERM to the whole group (the core
//!   cleans up, writes `cancelled`, exits with code 130); a forced stop is SIGKILL.
//! - Windows: there are no Unix-style process groups and no SIGTERM. Right after spawn the process is put into a Job Object with the
//!   KILL_ON_JOB_CLOSE flag; its children join the same job automatically. A forced stop terminates the whole job; closing the job
//!   handle, even when the app dies abruptly, also terminates every process still in it. A graceful stop goes another way, owned by the
//!   caller: close the core's stdin (the translate core runs with `--cancel-on-stdin-eof`, the assistant exits at end of stdin). The core
//!   runs with CREATE_NO_WINDOW so no console window pops up; its children share that hidden console.
//!
//! Every function takes the pid of the main process, as returned by `adopt`. Windows reuses pids quickly, so each job carries a
//! generation number: the timed forced stop of `request_stop` only touches the job it targets, never a new job that happens to share the pid.

use std::io;
use std::process::{ExitStatus, Output};
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::process::{Child, Command};

/// How often a child is asked for when nothing said that it has ended.
const ASK_AGAIN_AFTER: Duration = Duration::from_millis(250);

/// Sets up spawning so `adopt` can collect the whole tree: its own process group on Unix, no console window on Windows.
pub fn configure(cmd: &mut Command) {
    #[cfg(unix)]
    cmd.process_group(0);
    // Linux: the kernel stops the core with SIGTERM when the app dies abruptly (SIGKILL, a WebKitGTK crash), so a core never keeps running
    // on files an AppImage has already unmounted. The signal follows the thread that spawned the process, which here is a long-lived
    // runtime thread (not a spawn_blocking thread that can retire).
    #[cfg(target_os = "linux")]
    // SAFETY: the closure only calls async-signal-safe functions (prctl, getppid).
    unsafe {
        cmd.pre_exec(|| {
            let parent = libc::getppid();
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM as libc::c_ulong);
            // The parent may have died between fork and prctl: then the signal never comes, so stop here.
            if libc::getppid() != parent {
                return Err(std::io::Error::other("the app exited while starting the core"));
            }
            Ok(())
        });
    }
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
}

/// Short synchronous commands (core probe, git) do not pop up a console window on Windows; elsewhere this does nothing.
pub fn no_window(cmd: &mut std::process::Command) -> &mut std::process::Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd
}

/// Takes a just-spawned process (already passed through `configure`); returns the pid used by the other functions, None if it has
/// already exited. Windows: if it cannot be attached to a job, kill that process right away and return None, since without a job its tree cannot be stopped.
pub fn adopt(child: &mut Child) -> Option<i32> {
    let pid = child.id()? as i32;
    #[cfg(windows)]
    if !windows::adopt(pid, child.raw_handle()?) {
        let _ = child.start_kill();
        return None;
    }
    Some(pid)
}

/// Waits for a child to end. On Unix tokio learns of it from SIGCHLD alone, one signal for the whole app: when it does not arrive, a job
/// whose core has long ended would look as if it were still running. So the system is asked as well.
#[allow(clippy::disallowed_methods)]
pub async fn ended(child: &mut Child) -> io::Result<ExitStatus> {
    loop {
        if let Ok(status) = tokio::time::timeout(ASK_AGAIN_AFTER, child.wait()).await {
            return status;
        }
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
    }
}

/// Everything a child wrote, and how it ended; see `ended`.
pub async fn output(mut child: Child) -> io::Result<Output> {
    let (out, err) = (child.stdout.take(), child.stderr.take());
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let read_out = async { if let Some(mut pipe) = out { pipe.read_to_end(&mut stdout).await } else { Ok(0) } };
    let read_err = async { if let Some(mut pipe) = err { pipe.read_to_end(&mut stderr).await } else { Ok(0) } };
    let (status, _, _) = tokio::try_join!(ended(&mut child), read_out, read_err)?;
    Ok(Output { status, stdout, stderr })
}

/// Forcibly stops the whole tree right away; false if the tree is gone (or does not belong to us).
pub fn kill(pid: i32) -> bool {
    #[cfg(unix)]
    {
        signal(pid, libc::SIGKILL)
    }
    #[cfg(windows)]
    {
        windows::terminate(pid, None)
    }
}

/// Asks the whole tree to stop (Unix: SIGTERM; Windows: the caller has already closed the core's stdin), then forces a stop if the tree is still alive after `grace`.
pub fn request_stop(pid: i32, grace: Duration) {
    #[cfg(unix)]
    signal(pid, libc::SIGTERM);
    #[cfg(windows)]
    let generation = windows::generation(pid);
    // A thread of its own: a stop is also asked from outside the async runtime.
    std::thread::spawn(move || {
        std::thread::sleep(grace);
        #[cfg(unix)]
        if alive(pid) {
            kill(pid);
        }
        #[cfg(windows)]
        if let Some(generation) = generation {
            windows::terminate(pid, Some(generation));
        }
    });
}

/// SIGTERM to the whole group (Unix only; tests use it to check that the core cleans up after itself).
#[cfg(unix)]
pub fn signal(pid: i32, signal: i32) -> bool {
    // SAFETY: killpg only signals the process group we created ourselves (pgid == the child's pid).
    unsafe { libc::killpg(pid, signal) == 0 }
}

/// Whether any process in the tree is still alive.
pub fn alive(pid: i32) -> bool {
    #[cfg(unix)]
    {
        signal(pid, 0) // signal 0 only checks that the group exists, sends nothing
    }
    #[cfg(windows)]
    {
        windows::alive(pid)
    }
}

/// Cleans up every process left in the tree after the main process has exited, then drops the tree. Unix: SIGTERM, wait up to 2 seconds, then SIGKILL.
/// Windows: the leftovers are orphans whose stdin nobody will close, so terminate the whole job right away.
pub async fn sweep(pid: i32) {
    #[cfg(unix)]
    if alive(pid) {
        signal(pid, libc::SIGTERM);
        for _ in 0..20 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if !alive(pid) {
                return;
            }
        }
        kill(pid);
    }
    #[cfg(windows)]
    {
        if alive(pid) {
            windows::terminate(pid, None);
        }
        windows::forget(pid);
    }
}

#[cfg(windows)]
mod windows {
    use std::collections::HashMap;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Mutex, OnceLock};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
        QueryInformationJobObject, SetInformationJobObject, TerminateJobObject, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    struct Job {
        generation: u64,
        handle: OwnedHandle,
    }

    /// Job of each tree, keyed by the main process's pid. Removing it from the table closes the handle, and KILL_ON_JOB_CLOSE terminates the rest.
    fn jobs() -> &'static Mutex<HashMap<i32, Job>> {
        static JOBS: OnceLock<Mutex<HashMap<i32, Job>>> = OnceLock::new();
        JOBS.get_or_init(Default::default)
    }

    static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);

    pub fn adopt(pid: i32, process: RawHandle) -> bool {
        // SAFETY: Win32 API calls with valid handles (the process handle held by tokio stays alive during the call; the job just created is ours).
        unsafe {
            let raw_job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if raw_job.is_null() {
                return false;
            }
            let handle = OwnedHandle::from_raw_handle(raw_job as RawHandle);
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let job = handle.as_raw_handle() as _;
            let size = std::mem::size_of_val(&limits) as u32;
            if SetInformationJobObject(job, JobObjectExtendedLimitInformation, &limits as *const _ as _, size) == 0
                || AssignProcessToJobObject(job, process as _) == 0
            {
                return false;
            }
            let generation = NEXT_GENERATION.fetch_add(1, Ordering::Relaxed);
            jobs().lock().unwrap().insert(pid, Job { generation, handle });
            true
        }
    }

    pub fn generation(pid: i32) -> Option<u64> {
        jobs().lock().unwrap().get(&pid).map(|j| j.generation)
    }

    /// Terminates the job of `pid`; with `only`, only if that job is still generation `only` (the timer never touches a new job with the same pid).
    pub fn terminate(pid: i32, only: Option<u64>) -> bool {
        let jobs = jobs().lock().unwrap();
        let Some(job) = jobs.get(&pid).filter(|j| only.is_none_or(|g| g == j.generation)) else {
            return false;
        };
        // SAFETY: the job handle is still alive in the table.
        unsafe { TerminateJobObject(job.handle.as_raw_handle() as _, 1) != 0 }
    }

    pub fn alive(pid: i32) -> bool {
        let jobs = jobs().lock().unwrap();
        let Some(job) = jobs.get(&pid) else {
            return false;
        };
        // SAFETY: the job handle is still alive in the table; the buffer has the right type and size for the information class queried.
        unsafe {
            let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = std::mem::zeroed();
            let size = std::mem::size_of_val(&info) as u32;
            let ok = QueryInformationJobObject(job.handle.as_raw_handle() as _, JobObjectBasicAccountingInformation, &mut info as *mut _ as _,
                                               size, std::ptr::null_mut());
            ok != 0 && info.ActiveProcesses > 0
        }
    }

    pub fn forget(pid: i32) {
        jobs().lock().unwrap().remove(&pid);
    }
}
