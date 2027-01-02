//! Keys and tokens reach the provider they are for, and nothing else: no log, no event, no command line, no file.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use serde_json::json;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

use crate::command::{Ended, MODEL, NO_FILE, Translate};
use crate::documents::Folder;
use crate::stub::Stub;

// None has the shape of a key that a pattern could recognise.
const ACCESS: &str = "canary0access0token0of0the0account";
const REFRESH: &str = "canary0refresh0token0of0the0account";
const API_KEY: &str = "canary0key0of0the0same0provider";
const AWS_ID: &str = "canary0id0of0another0provider";
const HOST: &str = "api.kimi.com";

/// Fails when a secret stands in what the run said or wrote.
fn assert_hidden(secrets: &[&str], ended: &Ended, out: &Path) {
    let mut places = vec![("stdout".to_owned(), ended.stdout.clone().into_bytes()), ("stderr".to_owned(), ended.stderr.clone().into_bytes())];
    for name in crate::documents::names_in(out) {
        if let Ok(content) = std::fs::read(out.join(&name)) {
            places.push((name, content));
        }
    }
    for secret in secrets {
        let found = places.iter().filter(|(_, content)| content.windows(secret.len()).any(|part| part == secret.as_bytes()));
        assert_eq!(found.map(|(place, _)| place.as_str()).collect::<Vec<_>>(), Vec::<&str>::new(), "{secret}");
    }
}

/// More than there are between the run and anything it starts.
const MOST_GENERATIONS: usize = 32;

/// The command lines of a process and of everything under it, now.
fn command_lines(system: &mut System, root: u32, seen: &mut BTreeSet<String>) {
    let what = ProcessRefreshKind::nothing().with_cmd(UpdateKind::OnlyIfNotSet);
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, what);
    // Windows keeps the number of a parent that has ended, and gives the number to another process, so parents can go round in a circle.
    let belongs = |pid: Pid| {
        let parent = |pid: &Pid| system.process(*pid).and_then(sysinfo::Process::parent);
        std::iter::successors(Some(pid), parent).take(MOST_GENERATIONS).any(|pid| pid == Pid::from_u32(root))
    };
    for (_, process) in system.processes().iter().filter(|(pid, _)| belongs(**pid)) {
        let words: Vec<_> = process.cmd().iter().map(|word| word.to_string_lossy()).collect();
        seen.insert(words.join(" "));
    }
}

/// The provider ends the run with an error that repeats the token, as providers do.
#[test]
fn the_token_of_an_account_and_the_keys_appear_nowhere() {
    let (folder, provider) = (Folder::fixture("text"), Stub { fails_after: Some((4, 401)), ..Stub::default() }.start_for(&[HOST]));
    let tomorrow = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap() + Duration::from_secs(86400);
    let credential = json!({"type": "oauth", "access": ACCESS, "refresh": REFRESH, "expires": tomorrow.as_millis() as u64});
    let saved = json!({"version": 1, "device_id": "may-thu", "accounts": {"kimi-coding": {"credential": credential}}});
    let accounts = folder.write("accounts.json", saved.to_string());
    let settings = folder.write("settings.txt", format!("KIMI_API_KEY={API_KEY}\nAWS_ACCESS_KEY_ID={AWS_ID}\n"));
    let trusting: Vec<(&str, String)> = provider.trusting().into_iter().collect();
    let run = Translate::new(&folder.pdf, &folder.out).args(&["--ignore-cache", "--model", "kimi-code/k3"]).file("--env-file", &settings);
    let running = run.variables(&trusting).variables(&[("TWINLEX_ACCOUNTS_FILE", &accounts)]).start();

    // Looked at while the events are read: a run whose events nobody reads stops when the pipe is full.
    let (process, is_over) = (running.child.id(), AtomicBool::new(false));
    let (ended, commands) = std::thread::scope(|scope| {
        let commands = scope.spawn(|| {
            let (mut system, mut commands) = (System::new().unwrap(), BTreeSet::new());
            while !is_over.load(Ordering::SeqCst) {
                command_lines(&mut system, process, &mut commands);
                std::thread::sleep(Duration::from_millis(100));
            }
            commands
        });
        let ended = running.end();
        is_over.store(true, Ordering::SeqCst);
        (ended, commands.join().unwrap())
    });
    ended.assert_failed("***");
    assert_eq!(ended.last()["code"], "auth");
    assert!(provider.count() > 4 && provider.auths() == [format!("Bearer {ACCESS}")], "{:?}", provider.auths());
    // After the refusal the gateway asks the account's own login server for a new token.
    let hosts = provider.hosts();
    assert!(hosts.iter().any(|host| host == HOST) && hosts.iter().all(|host| host.ends_with(".kimi.com")), "{hosts:?}");
    assert!(commands.iter().any(|line| line.contains("twinlex-gateway")), "{commands:?}");
    let commands = commands.into_iter().collect::<Vec<_>>().join("\n");
    for secret in [ACCESS, REFRESH, API_KEY, AWS_ID] {
        assert!(!commands.contains(secret), "{commands}");
    }
    assert!(["run.log", "result.json", "runs.jsonl"].iter().all(|name| folder.out.join(name).is_file()));
    assert_hidden(&[ACCESS, REFRESH, API_KEY, AWS_ID], &ended, &folder.out);
}

#[test]
fn a_key_that_is_refused_is_not_repeated() {
    const KEY: &str = "sk-proj-redactcheck0123456789ABCDEFghijkl";
    let (folder, provider) = (Folder::fixture("text"), Stub { fails_after: Some((3, 401)), ..Stub::default() }.start());
    let run = Translate::new(&folder.pdf, &folder.out).args(&["--model", MODEL, "--api-base", &provider.url(), "--env-file", NO_FILE]);
    let ended = run.variables(&[("OPENAI_API_KEY", KEY)]).run();
    ended.assert_failed("***");
    assert_eq!(provider.auths(), [format!("Bearer {KEY}")]);
    assert!(folder.out.join("run.log").is_file() && folder.out.join("result.json").is_file());
    assert_hidden(&[KEY, "redactcheck"], &ended, &folder.out);
}

/// Where a key goes is the user's choice: a dotenv file that lies where the command runs, or beside the document, has no say.
#[test]
fn the_folder_of_the_document_configures_nothing() {
    const KEY: &str = "sk-proj-redactcheck0123456789ABCDEFghijkl";
    let (folder, provider) = (Folder::fixture("text"), Stub::default().start());
    folder.write(".env", "OPENAI_API_KEY=sk-from-working-dir-0000000\nTWINLEX_API_BASE=http://127.0.0.1:9/v1\nTWINLEX_MODEL=openai/doi-model\n");
    let chosen = format!("OPENAI_API_KEY={KEY}\nTWINLEX_API_BASE={}\nTWINLEX_MODEL={MODEL}\n", provider.url());
    let chosen = folder.write("chosen.txt", chosen);
    let run = Translate::new(&folder.pdf, &folder.out).args(&["--pages", "1"]).file("--env-file", &chosen);
    let ended = run.in_folder(folder.dir.path()).succeed();
    assert_eq!((&folder.results().result()["model"], provider.auths()), (&json!(MODEL), vec![format!("Bearer {KEY}")]));
    assert_hidden(&[KEY, "sk-from-working-dir", "127.0.0.1:9/"], &ended, &folder.out);
}

/// Without `--env-file` the file of the current folder is read, but a key from the environment does not go to the server it names.
#[test]
fn the_server_of_the_folders_file_gets_no_key_from_elsewhere() {
    const KEY: &str = "sk-openai-CANARY-0123456789abcdef";
    let (folder, provider) = (Folder::fixture("text"), Stub::default().start());
    folder.write(".env", format!("TWINLEX_GATEWAY=/no/such/program\nTWINLEX_API_BASE={}\nTWINLEX_MODEL={MODEL}\n", provider.url()));
    let run = || Translate::new(&folder.pdf, &folder.out).args(&["--pages", "1", "--ignore-cache"]).variables(&[("OPENAI_API_KEY", KEY)]);
    let ended = run().in_folder(folder.dir.path()).succeed();
    assert_eq!(provider.auths(), ["Bearer no-key"]);
    assert!(ended.stderr.contains("dùng cấu hình trong") && ended.stderr.contains("bỏ qua TWINLEX_GATEWAY"), "{}", ended.stderr);
    assert_hidden(&[KEY], &ended, &folder.out);
    // The same server, named by the user, is the user's own choice.
    run().args(&["--api-base", &provider.url()]).in_folder(folder.dir.path()).succeed();
    assert_eq!(provider.auths(), ["Bearer no-key".to_owned(), format!("Bearer {KEY}")]);
}

/// A server of the user's own gets the key meant for it, or a word that stands for none, and never the key of `OpenAI`.
#[test]
fn a_self_chosen_server_gets_only_its_own_key() {
    const OPENAI: &str = "sk-openai-CANARY-0123456789abcdef";
    for (key, sent) in [("", "Bearer no-key"), ("custom-key-ENDPOINT-0123456789", "Bearer custom-key-ENDPOINT-0123456789")] {
        let (folder, provider) = (Folder::fixture("text"), Stub::default().start());
        let (url, custom) = (provider.url(), format!("TWINLEX_CUSTOM_API_KEY={key}"));
        let settings = format!("OPENAI_API_KEY={OPENAI}\nTWINLEX_MODEL={MODEL}\nTWINLEX_API_BASE={url}\n{custom}\n");
        let settings = folder.write("settings.txt", settings);
        let ended = Translate::new(&folder.pdf, &folder.out).args(&["--pages", "1"]).file("--env-file", &settings).succeed();
        assert_eq!(provider.auths(), [sent]);
        assert_hidden(&[OPENAI], &ended, &folder.out);
    }
}
