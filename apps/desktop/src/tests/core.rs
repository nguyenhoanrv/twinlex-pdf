//! A core made of a shell script: it answers what the app asks before it trusts a core, and translates by handing over a translation made in
//! advance.

use std::path::{Path, PathBuf};

use super::Ui;

const SCRIPT: &str = r#"#!/bin/sh
here=$(dirname "$0")
case "$1 $2" in
  "translate --help") echo "--progress-json"; exit 0 ;;
  *" --help") exit 0 ;;
  "--version "*) echo "twinlex 0-test"; exit 0 ;;
esac
if [ "$1" = catalog ]; then
  if [ "$2" = --provider ]; then cat "$here/models-$3.json"; else cat "$here/catalog.json"; fi
  exit 0
fi
if [ "$1" = check ]; then
  echo '{"ok":true,"model":"openai/small","latency_s":1.44,"price_known":true,"error":null}'
  exit 0
fi
if [ "$1" = assist ]; then
  # Answers with the lines of `begin`, and with those of `finish` once that file is there. `@` stands for the id of the question.
  say() { sed "s/@/$id/g" "$1"; }
  trap 'kill $waiting 2>/dev/null' EXIT
  echo '{"type":"ready","version":"0-test"}'
  while IFS= read -r line; do
    printf '%s\n' "$line" >> "$here/asked"
    id=$(printf '%s' "$line" | sed 's/^{"id":"\([^"]*\)".*/\1/')
    case "$line" in
      *'"type":"cancel"'*)
        kill $waiting 2>/dev/null
        echo "{\"id\":\"$id\",\"event\":{\"type\":\"RUN_ERROR\",\"message\":\"đã dừng\",\"code\":\"cancelled\"}}" ;;
      *)
        say "$here/begin"
        # Not left behind by a core that was killed: `$$` is that core, also in here.
        (while [ ! -e "$here/finish" ]; do kill -0 $$ 2>/dev/null || exit; sleep 0.02; done; say "$here/finish"; rm "$here/finish") &
        waiting=$! ;;
    esac
  done
  exit 0
fi
echo "$*" >> "$here/runs"
trap 'echo "{\"type\":\"error\",\"message\":\"Đã hủy\",\"log_path\":null,\"cancelled\":true}"; exit 130' TERM
echo '{"type":"stage","stage":"glossary","message":"Rút thuật ngữ","cost_usd":0}'
echo "dòng nhật ký" >&2
echo '{"type":"progress","stage":"translate","percent":40,"current":1,"total":2,"message":"Translate Paragraphs","cost_usd":0.02}'
while [ ! -e "$here/go" ]; do [ -d "$here" ] || exit 1; sleep 0.02; done
rm "$here/go"
if [ -e "$here/failure" ]; then cat "$here/failure"; rm "$here/failure"; exit 1; fi
cp -R "$here/made/." "$(cat "$here/out")"
echo "{\"type\":\"done\",\"result\":$(cat "$here/made/result.json")}"
"#;

/// A gateway made of a shell script, in place of the real one for every test. Its account is signed in once `login` was allowed to end.
const GATEWAY: &str = r#"#!/bin/sh
state=$(dirname "$TWINLEX_ACCOUNTS_FILE")
case "$1" in
  accounts)
    if [ -e "$state/signed-in" ]; then signed=true; else signed=false; fi
    echo "{\"accounts\":[{\"id\":\"claude\",\"label\":\"Claude\",\"billing\":\"plan\",\"signed_in\":$signed,\"expired\":false}]}" ;;
  login)
    echo '{"event":"device_code","user_code":"AB-12","url":"https://example.test/device","expires_in":600}'
    echo '{"event":"paste_allowed"}'
    if ! read -r address; then echo '{"event":"error","code":"cancelled","message":"đã hủy"}'; exit 1; fi
    touch "$state/signed-in"
    echo '{"event":"done","account":"claude"}' ;;
  logout) rm -f "$state/signed-in"; echo '{"account":"claude","signed_in":false}' ;;
esac
"#;

/// Puts the gateway in place, and a core for the tests that do not bring their own, so that none starts a real one. The directory stays until
/// the process ends.
pub fn use_fakes() {
    static HOME: std::sync::LazyLock<tempfile::TempDir> = std::sync::LazyLock::new(|| {
        let home = tempfile::tempdir().unwrap();
        let gateway = home.path().join("core/gateway/twinlex-gateway");
        std::fs::create_dir_all(gateway.parent().unwrap()).unwrap();
        script(&gateway, GATEWAY);
        let core = Core::new(home.path());
        // The app starts the core that comes with it as `python3 -B -s launch.py …`.
        let python = home.path().join("core/python/bin");
        std::fs::create_dir_all(&python).unwrap();
        script(&python.join("python3"), "#!/bin/sh\nshift 3\nexec \"$(dirname \"$0\")/../../twinlex\" \"$@\"\n");
        core.put("launch.py", "");
        desktop_core::core_locator::set_resource_dir(home.path().into());
        std::fs::create_dir(home.path().join("accounts")).unwrap();
        desktop_core::accounts::set_accounts_file(home.path().join("accounts/accounts.json"));
        home
    });
    std::sync::LazyLock::force(&HOME);
}

fn script(path: &Path, text: &str) {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// One provider with a key, one with an account, and a server of the user's own.
const CATALOG: &str = r#"{"providers":[
{"id":"openai","label":"OpenAI","prefix":"openai","auth":"api_key","billing":"api","fields":[{"name":"OPENAI_API_KEY","label":"API key","secret":true}],"required_sets":[["OPENAI_API_KEY"]],"needs_base_url":false,"default_model":"openai/small","live":true},
{"id":"claude","label":"Claude","prefix":"claude","auth":"account","billing":"plan","fields":[],"required_sets":[],"needs_base_url":false,"default_model":"claude/quick","live":true},
{"id":"other","label":"Khác (tương thích OpenAI)","prefix":"other","auth":"none","billing":"api","fields":[{"name":"TWINLEX_CUSTOM_API_KEY","label":"API key","secret":true}],"required_sets":[],"needs_base_url":true,"default_model":null,"live":true}
],"provider":null,"models":null,"source":null}"#;

fn one_line(json: &str) -> String {
    json.replace('\n', "")
}

fn lines(events: &[serde_json::Value]) -> String {
    events.iter().map(|event| format!("{}\n", serde_json::json!({"id": "@", "event": event}))).collect()
}

/// The files of the core, to steer it from a test.
pub struct Core(PathBuf);

impl Core {
    pub fn new(home: &Path) -> Self {
        let dir = home.join("core");
        std::fs::create_dir_all(&dir).unwrap();
        let core = Self(dir);
        script(&core.program(), SCRIPT);
        core.put("catalog.json", &one_line(CATALOG));
        let model = |id: &str, chat: &str| format!(r#"{{"chat":{chat},"id":"{id}","max_input_tokens":null,"name":"{id}","price_in":0.1,"price_out":0.4}}"#);
        for (provider, models) in [
            ("openai", [model("openai/small", "true"), model("openai/big", "true"), model("openai/voice", "false")].join(",")),
            ("claude", [model("claude/quick", "true"), model("claude/clever", "true")].join(",")),
        ] {
            let end = format!(r#""provider":"{provider}","models":[{models}],"source":"live"}}"#);
            core.put(&format!("models-{provider}.json"), &one_line(CATALOG).replace(r#""provider":null,"models":null,"source":null}"#, &end));
        }
        core
    }

    pub fn program(&self) -> PathBuf {
        self.0.join("twinlex")
    }

    pub fn put(&self, name: &str, text: &str) {
        std::fs::write(self.0.join(name), text).unwrap();
    }

    /// The translation `<name>-vi` beside a PDF becomes what the core makes.
    pub fn makes(&self, pdf: &Path) {
        let out = pdf.with_file_name(format!("{}-vi", pdf.file_stem().unwrap().to_str().unwrap()));
        let made = self.0.join("made");
        let _ = std::fs::remove_dir_all(&made);
        std::fs::rename(&out, &made).unwrap();
        std::fs::create_dir(&out).unwrap();
        self.put("out", out.to_str().unwrap());
    }

    /// Lets the run that waits come to its end.
    pub fn go(&self) {
        self.put("go", "");
    }

    /// The run that waits fails.
    pub fn fail(&self, code: &str) {
        self.put("failure", &format!("{{\"type\":\"error\",\"message\":\"nhà cung cấp từ chối\",\"log_path\":null,\"code\":\"{code}\"}}\n"));
        self.go();
    }

    /// The next question gets `begin` at once and `finish` when `answer_ends` is called: the events of the core, one by one.
    pub fn answers(&self, begin: &[serde_json::Value]) {
        self.put("begin", &lines(begin));
    }

    pub fn answer_ends(&self, finish: &[serde_json::Value]) {
        self.put("finish.new", &lines(finish));
        std::fs::rename(self.0.join("finish.new"), self.0.join("finish")).unwrap();
    }

    /// The lines the assistant was sent.
    pub fn asked(&self) -> Vec<serde_json::Value> {
        let lines = std::fs::read_to_string(self.0.join("asked")).unwrap_or_default();
        lines.lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    }

    /// The arguments of every run.
    pub fn runs(&self) -> Vec<String> {
        std::fs::read_to_string(self.0.join("runs")).unwrap_or_default().lines().map(str::to_owned).collect()
    }
}

impl Ui<'_> {
    /// Gives the app a core and a model with its key.
    pub fn with_core(&mut self) -> Core {
        let core = Core::new(self.home.path());
        let program = core.program().to_str().unwrap().to_owned();
        self.state(|state, cx| {
            let file = state.backend().model_config_path().path;
            std::fs::create_dir_all(Path::new(&file).parent().unwrap()).unwrap();
            std::fs::write(&file, "OPENAI_API_KEY=not-a-real-key\n").unwrap();
            state.change_settings(cx, |s| {
                (s.core_path, s.env_file, s.provider, s.model) = (Some(program), Some(file), Some("openai".into()), "openai/small".into());
            });
        });
        self.frame();
        core
    }
}

#[test]
fn the_core_of_an_appimage_is_found_wherever_it_was_unpacked() {
    for root in ["/tmp/.mount_appXYZ", "/tmp/appimage_extracted_1f2e", "/home/a/squashfs-root"] {
        let exe = Path::new(root).join("usr/bin/app");
        assert_eq!(crate::startup::appimage_resources(&exe), Some(Path::new(root).join("usr/lib/app")));
    }
}
