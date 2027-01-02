//! The end of a child is noticed even when the signal about it never reaches tokio. A test program of its own: the signal belongs to the
//! whole process, and other tests need it.
#![cfg(unix)]

use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::process::Command;
use desktop_core::proc_tree;

extern "C" fn nobody_hears(_: libc::c_int) {}

#[tokio::test]
async fn a_child_that_ended_is_noticed_without_its_signal() {
    // tokio sets its handler with the first child.
    assert!(proc_tree::ended(&mut Command::new("true").spawn().unwrap()).await.unwrap().success());
    // SAFETY: the handler does nothing.
    unsafe { libc::signal(libc::SIGCHLD, nobody_hears as *const () as libc::sighandler_t) };

    let started = Instant::now();
    let mut child = Command::new("sh").args(["-c", "sleep 0.2; exit 3"]).spawn().unwrap();
    assert_eq!(proc_tree::ended(&mut child).await.unwrap().code(), Some(3));

    let child = Command::new("sh").args(["-c", "echo out; echo err >&2; sleep 0.2; exit 4"]).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let output = proc_tree::output(child).await.unwrap();
    assert_eq!((output.status.code(), output.stdout.as_slice(), output.stderr.as_slice()), (Some(4), b"out\n".as_slice(), b"err\n".as_slice()));
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
}
