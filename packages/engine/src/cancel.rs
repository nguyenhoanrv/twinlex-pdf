//! How a run is stopped: with SIGTERM by the app on Unix; on Windows, which has no such signal, by closing the stdin the app connected, which
//! the command watches when it is told to; and with Ctrl+C in a terminal.
//!
//! The request only sets a token. The work looks at it between its steps, or races its waits against it, and so ends with its files whole;
//! what must not stop half way, such as putting a set of files in place, simply does not look.

use std::io::{self, Read};

pub use tokio_util::sync::CancellationToken;

/// The run was cancelled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("đã hủy")]
pub struct Cancelled;

pub fn check(cancel: &CancellationToken) -> Result<(), Cancelled> {
    if cancel.is_cancelled() { Err(Cancelled) } else { Ok(()) }
}

/// Cancels `token` on Ctrl+C, and on Unix on SIGTERM. Must run inside a Tokio runtime.
pub fn listen(token: &CancellationToken) -> io::Result<()> {
    #[cfg(unix)]
    for kind in [tokio::signal::unix::SignalKind::terminate(), tokio::signal::unix::SignalKind::interrupt()] {
        on_signal(kind, token)?;
    }
    #[cfg(windows)]
    {
        let token = token.clone();
        tokio::spawn(async move {
            if tokio::signal::ctrl_c().await.is_ok() {
                token.cancel();
            }
        });
    }
    Ok(())
}

/// As [`listen`], for the rest of the life of this process, on a thread of its own.
pub fn listen_in_background(token: &CancellationToken) -> io::Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    runtime.block_on(async { listen(token) })?; // from here on a signal no longer ends the process
    std::thread::Builder::new().name("signals".into()).spawn(move || runtime.block_on(std::future::pending::<()>()))?;
    Ok(())
}

/// Cancels `token` when this process gets the signal. Must run inside a Tokio runtime.
#[cfg(unix)]
pub fn on_signal(kind: tokio::signal::unix::SignalKind, token: &CancellationToken) -> io::Result<()> {
    let (mut asked, token) = (tokio::signal::unix::signal(kind)?, token.clone());
    tokio::spawn(async move {
        if asked.recv().await.is_some() {
            token.cancel();
        }
    });
    Ok(())
}

/// Cancels `token` when `input` ends. An input that cannot be read is not watched.
pub fn on_eof(mut input: impl Read + Send + 'static, token: &CancellationToken) {
    let token = token.clone();
    std::thread::spawn(move || {
        if io::copy(&mut input, &mut io::sink()).is_ok() {
            token.cancel();
        }
    });
}

/// Moves stdin to a private handle and leaves the null device in its place. Call it before a thread that keeps reading stdin starts.
///
/// On Windows, while one thread waits in a read of a pipe, every other operation on that pipe waits too, even asking what kind of file it
/// is, and many programs ask that of their stdin while they start: a child process would hang until the app writes or closes the pipe.
/// Child processes do not inherit the private handle.
pub fn take_stdin() -> io::Result<std::fs::File> {
    #[cfg(unix)]
    {
        use std::os::fd::{AsFd, AsRawFd};
        let private = io::stdin().as_fd().try_clone_to_owned()?;
        let null = std::fs::File::open("/dev/null")?;
        // SAFETY: both descriptors are open, and no Rust value owns descriptor 0.
        if unsafe { libc::dup2(null.as_raw_fd(), 0) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(private.into())
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::{AsHandle, IntoRawHandle};
        use windows_sys::Win32::System::Console::{STD_INPUT_HANDLE, SetStdHandle};
        let private = io::stdin().as_handle().try_clone_to_owned()?;
        let null = std::fs::File::open("NUL")?;
        // SAFETY: the handle is open, and stays open for the life of the process, which now has it as its stdin.
        if unsafe { SetStdHandle(STD_INPUT_HANDLE, null.into_raw_handle()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(private.into())
    }
}
