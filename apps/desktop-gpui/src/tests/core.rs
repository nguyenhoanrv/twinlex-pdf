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
echo "$*" >> "$here/runs"
trap 'echo "{\"type\":\"error\",\"message\":\"Đã hủy\",\"log_path\":null,\"cancelled\":true}"; exit 130' TERM
echo '{"type":"stage","stage":"glossary","message":"Rút thuật ngữ","cost_usd":0}'
echo "dòng nhật ký" >&2
echo '{"type":"progress","stage":"translate","percent":40,"current":1,"total":2,"message":"Translate Paragraphs","cost_usd":0.02}'
while [ ! -e "$here/go" ]; do sleep 0.02; done
rm "$here/go"
if [ -e "$here/failure" ]; then cat "$here/failure"; rm "$here/failure"; exit 1; fi
cp -R "$here/made/." "$(cat "$here/out")"
echo "{\"type\":\"done\",\"result\":$(cat "$here/made/result.json")}"
"#;

/// One provider with a key and one with an account.
const CATALOG: &str = r#"{"providers":[
{"id":"openai","label":"OpenAI","prefix":"openai","auth":"api_key","billing":"api","fields":[{"name":"OPENAI_API_KEY","label":"API key","secret":true}],"required_sets":[["OPENAI_API_KEY"]],"needs_base_url":false,"default_model":"openai/small","live":true},
{"id":"other","label":"Khác (tương thích OpenAI)","prefix":"other","auth":"none","billing":"api","fields":[{"name":"TWINLEX_CUSTOM_API_KEY","label":"API key","secret":true}],"required_sets":[],"needs_base_url":true,"default_model":null,"live":true}
],"provider":null,"models":null,"source":null}"#;

fn one_line(json: &str) -> String {
    json.replace('\n', "")
}

/// The files of the core, to steer it from a test.
pub struct Core(PathBuf);

impl Core {
    pub fn new(home: &Path) -> Self {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = home.join("core");
        std::fs::create_dir_all(&dir).unwrap();
        let core = Self(dir);
        std::fs::write(core.program(), SCRIPT).unwrap();
        std::fs::set_permissions(core.program(), std::fs::Permissions::from_mode(0o755)).unwrap();
        core.put("catalog.json", &one_line(CATALOG));
        let model = |id: &str, chat: &str| format!(r#"{{"chat":{chat},"id":"openai/{id}","max_input_tokens":null,"name":"{id}","price_in":0.1,"price_out":0.4}}"#);
        let models = format!(r#""provider":"openai","models":[{},{},{}],"source":"live"}}"#, model("small", "true"), model("big", "true"), model("voice", "false"));
        core.put("models-openai.json", &one_line(CATALOG).replace(r#""provider":null,"models":null,"source":null}"#, &models));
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
