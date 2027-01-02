//! Starts `twinlex translate` as the app does, and reads what it says.

use std::ffi::OsStr;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Condvar, LazyLock, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::documents::Folder;
use crate::env::Env;
use crate::stub::Provider;

pub const NO_FILE: &str = if cfg!(windows) { "NUL" } else { "/dev/null" };
pub const MODEL: &str = "openai/stub";

/// Translations at the same time: each one needs several processors and hundreds of MB.
const AT_ONCE: usize = 2;
static RUNNING: (Mutex<usize>, Condvar) = (Mutex::new(0), Condvar::new());

/// No run of these small documents takes longer, also on a slow machine.
const LIMIT: Duration = Duration::from_secs(300);
/// How long a test may take to fail after its run was killed.
const TO_FAIL: Duration = Duration::from_secs(30);

/// Kills a run that does not end, so that its test fails and says what the run has said. When the test itself hangs, ends all tests and names
/// it: a hang would otherwise take the hour of the whole job and name nothing. Stops watching when the returned value is dropped.
fn watch(process: u32) -> Sender<()> {
    let (over, is_over) = channel();
    let test = std::thread::current().name().unwrap_or("a test").to_owned();
    std::thread::spawn(move || {
        let waited = |time| is_over.recv_timeout(time) == Err(RecvTimeoutError::Timeout);
        let say = |text: &str| drop(writeln!(std::io::stderr(), "{test}: {text}")); // not held back, as what a test prints
        if !waited(LIMIT) {
            return;
        }
        say(&format!("the run has not ended after {LIMIT:?}, and is killed"));
        kill(process);
        if waited(TO_FAIL) {
            say("the test does not end either");
            std::process::exit(1);
        }
    });
    over
}

/// Ends a process and everything it has started.
fn kill(process: u32) {
    let id = process.to_string();
    let args: (&str, &[&str]) = if cfg!(windows) { ("taskkill", &["/F", "/T", "/PID", &id]) } else { ("kill", &["-9", &id]) };
    let _ = Command::new(args.0).args(args.1).stdout(Stdio::null()).stderr(Stdio::null()).status();
}

struct Turn;

impl Turn {
    fn take() -> Self {
        let running = RUNNING.0.lock().unwrap_or_else(PoisonError::into_inner);
        *RUNNING.1.wait_while(running, |running| *running >= AT_ONCE).unwrap_or_else(PoisonError::into_inner) += 1;
        Self
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        *RUNNING.0.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
        RUNNING.1.notify_one();
    }
}

/// The command, without the keys and settings a developer may have and with accounts of its own. No document goes to another engine.
pub fn twinlex() -> Command {
    static ACCOUNTS: LazyLock<tempfile::TempDir> = LazyLock::new(|| tempfile::tempdir().unwrap());
    // The app on Windows gives its path in the canonical form, with `\\?\` in front.
    let packaged = std::env::var_os("TWINLEX_PACKAGE").map(|core| Path::new(&core).join("bin").canonicalize().expect("the folder of a core"));
    let built = || PathBuf::from(env!("CARGO_BIN_EXE_twinlex"));
    let mut command = Command::new(packaged.map_or_else(built, |bin| bin.join(format!("twinlex{}", std::env::consts::EXE_SUFFIX))));
    command.env_clear();
    command.envs(Env::of_this_process().without_secrets().iter().filter(|(name, _)| !name.starts_with("TWINLEX_")));
    command.envs([("TWINLEX_ACCOUNTS_FILE", ACCOUNTS.path().join("accounts.json").as_os_str()), ("TWINLEX_ENGINE", OsStr::new("rust"))]);
    command
}

/// A translation before it starts. It tells its progress as JSON, and is not reviewed unless the test asks for it.
pub struct Translate {
    command: Command,
    is_reviewed: bool,
}

/// What a run has said when it is over.
pub struct Ended {
    pub code: Option<i32>,
    pub events: Vec<Value>,
    pub stdout: String,
    pub stderr: String,
}

impl Translate {
    pub fn new(pdf: &Path, out: &Path) -> Self {
        let mut command = twinlex();
        command.arg("translate").arg(pdf).arg("--out").arg(out).arg("--progress-json");
        Self { command, is_reviewed: false }
    }

    /// With the model of the stand-in, and no configuration file.
    pub fn with(folder: &Folder, provider: &Provider) -> Self {
        Self::at(&folder.pdf, &folder.out, &provider.url(), MODEL)
    }

    pub fn at(pdf: &Path, out: &Path, base: &str, model: &str) -> Self {
        let run = Self::new(pdf, out).args(&["--model", model, "--api-base", base, "--env-file", NO_FILE]);
        run.variables(&[("OPENAI_API_KEY", "stub")])
    }

    pub fn args(mut self, args: &[&str]) -> Self {
        self.command.args(args);
        self
    }

    pub fn file(mut self, name: &str, path: &Path) -> Self {
        self.command.arg(name).arg(path);
        self
    }

    pub fn variables<V: AsRef<OsStr> + Clone>(mut self, variables: &[(&str, V)]) -> Self {
        self.command.envs(variables.iter().cloned());
        self
    }

    pub fn command(&mut self) -> &mut Command {
        &mut self.command
    }

    pub fn in_folder(mut self, folder: &Path) -> Self {
        self.command.current_dir(folder);
        self
    }

    pub fn reviewed(mut self) -> Self {
        self.is_reviewed = true;
        self
    }

    pub fn start(mut self) -> Running {
        if !self.is_reviewed {
            self.command.arg("--no-review");
        }
        let turn = Turn::take();
        // Closing stdin is how the app cancels on Windows.
        self.command.arg("--cancel-on-stdin-eof").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = self.command.spawn().unwrap();
        let mut stderr = child.stderr.take().unwrap();
        let errors = std::thread::spawn(move || {
            let mut text = Vec::new();
            stderr.read_to_end(&mut text).unwrap();
            String::from_utf8_lossy(&text).into_owned()
        });
        let watch = watch(child.id());
        Running { _watch: watch, lines: BufReader::new(child.stdout.take().unwrap()), child, errors, stdout: String::new(), _turn: turn }
    }

    pub fn run(self) -> Ended {
        self.start().end()
    }

    /// Runs, and fails the test when the translation does.
    pub fn succeed(self) -> Ended {
        let ended = self.run();
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        ended
    }
}

pub struct Running {
    pub child: Child,
    lines: BufReader<ChildStdout>,
    errors: JoinHandle<String>,
    stdout: String,
    _watch: Sender<()>,
    _turn: Turn,
}

impl Running {
    /// The next event; none after the last one.
    fn event(&mut self) -> Option<Value> {
        let mut line = String::new();
        self.lines.read_line(&mut line).unwrap();
        self.stdout += &line;
        (!line.is_empty()).then(|| serde_json::from_str(&line).unwrap_or_else(|e| panic!("{line:?} is no event: {e}")))
    }

    /// Reads on until an event the test waits for.
    pub fn until(&mut self, what: &str, is_it: impl Fn(&Value) -> bool) {
        while let Some(event) = self.event() {
            if is_it(&event) {
                return;
            }
        }
        panic!("the run has ended before {what}");
    }

    pub fn until_progress(&mut self, stage: &str) {
        self.until(stage, |event| event["type"] == "progress" && event["stage"] == stage);
    }

    /// Stops the run as the app does (a signal, and on Windows the end of stdin), and waits for its end. Everything it had started is gone
    /// then: nobody holds its stderr any more.
    #[cfg_attr(unix, expect(unused_mut, reason = "Windows takes stdin out"))]
    pub fn cancel(mut self) -> Ended {
        let asked = Instant::now();
        #[cfg(unix)]
        // SAFETY: the process is a child that has not been waited for.
        unsafe {
            libc::kill(self.child.id().try_into().unwrap(), libc::SIGTERM);
        }
        #[cfg(windows)]
        drop(self.child.stdin.take());
        let ended = self.end();
        assert_eq!(ended.code, Some(130), "{}", ended.stderr);
        assert!(asked.elapsed() < Duration::from_secs(10), "it took {:?} to stop", asked.elapsed());
        assert!(ended.last()["type"] == "error" && ended.last()["cancelled"] == true, "{}", ended.last());
        ended
    }

    /// Waits until the run has ended.
    pub fn end(mut self) -> Ended {
        while self.event().is_some() {}
        let code = self.child.wait().unwrap().code();
        let stderr = self.errors.join().unwrap();
        assert!(!stderr.contains("lõi Python"), "another engine ran: {stderr}");
        let events = self.stdout.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        Ended { code, events, stdout: self.stdout, stderr }
    }
}

impl Ended {
    pub fn last(&self) -> &Value {
        self.events.last().expect("an event")
    }

    /// The run failed, and the user is told why.
    pub fn assert_failed(&self, why: &str) {
        let (last, message) = (self.last(), self.last()["message"].as_str().unwrap_or_default());
        assert!(self.code == Some(1) && last["type"] == "error" && message.contains(why), "{why}: {:?} {last}", self.code);
    }

    /// Every event says what was spent so far, never less than before, and the last one as much as the result.
    pub fn assert_costs(&self) {
        let ticks = self.events.iter().filter(|event| event["type"] == "stage" || event["type"] == "progress");
        let costs: Vec<f64> = ticks.map(|event| event["cost_usd"].as_f64().unwrap_or_else(|| panic!("no cost: {event}"))).collect();
        assert!(!costs.is_empty() && costs.is_sorted(), "{costs:?}");
        assert_eq!((&self.last()["type"], self.last()["result"]["cost_usd"].as_f64()), (&"done".into(), costs.last().copied()));
    }

    /// What a stage has told of its progress. It never goes back, and ends at 100.
    pub fn assert_progress(&self, stage: &str) {
        let steps = self.events.iter().filter(|event| event["type"] == "progress" && event["stage"] == stage);
        let percents: Vec<f64> = steps.map(|event| event["percent"].as_f64().unwrap()).collect();
        assert!(percents.is_sorted() && percents.last() == Some(&100.0), "{stage}: {percents:?}");
    }

    /// The stages in their order; a stage that goes on with another message counts once.
    pub fn stages(&self) -> Vec<&str> {
        let stages = self.events.iter().filter(|event| event["type"] == "stage");
        let mut stages: Vec<&str> = stages.map(|event| event["stage"].as_str().unwrap()).collect();
        stages.dedup();
        stages
    }
}
