//! A fake HTTP server, and the environment the tests work with.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mupdf::{DestinationKind, Font, Point, Rect, Size};
use mupdf::pdf::{LinkAction, PdfDestination, PdfDocument, PdfLink};
use mupdf::shape::{Shape, TextOptions};
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::{ServerConfig, ServerConnection, StreamOwned};
use serde_json::{Value, json};

use crate::drawing::PageText;
use crate::env::Env;
use crate::pdf_store;

pub const TEXT_PDF: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/golden/fixtures/text.pdf");

pub fn contracts(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../contracts").join(path)
}

/// The environment of this process without the keys and settings a developer may have, with `variables` added.
pub fn variables(variables: &[(&str, &str)]) -> Env {
    let mut clean = Env::default();
    for (name, value) in Env::of_this_process().without_secrets().iter().filter(|(name, _)| !name.starts_with("TWINLEX_")) {
        clean.set(name, value);
    }
    variables.iter().for_each(|(name, value)| clean.set(name, value));
    clean
}

#[derive(Clone, Debug)]
pub struct Request {
    pub method: String,
    pub path: String,
    /// The `Authorization` header; empty when there is none.
    pub auth: String,
    /// The `User-Agent` header; empty when there is none.
    pub agent: String,
    pub body: Value,
}

pub struct Reply {
    pub status: u16,
    pub body: Vec<u8>,
    /// What the header says, when it is not the truth.
    pub length: Option<usize>,
    pub delay: Duration,
    /// After each event of a streamed answer.
    pub pause: Duration,
}

impl Reply {
    pub fn new(status: u16, body: impl Into<Vec<u8>>) -> Self {
        Self { status, body: body.into(), length: None, delay: Duration::ZERO, pause: Duration::ZERO }
    }

    pub fn json(status: u16, body: &Value) -> Self {
        Self::new(status, body.to_string())
    }
}

type Handler = dyn Fn(&Request) -> Reply + Send + Sync;

/// How long the server waits for a caller that says nothing.
const PATIENCE: Duration = Duration::from_secs(60);

/// Answers every request with what `handler` returns, until the test process ends. It is also a proxy that stands in for every HTTPS
/// server: `trusting` makes the gateway send its calls here.
pub struct FakeServer {
    pub port: u16,
    requests: Arc<Mutex<Vec<Request>>>,
    /// The hosts the gateway wanted to reach.
    hosts: Arc<Mutex<Vec<String>>>,
    hung_up: Arc<AtomicUsize>,
    authority: tempfile::NamedTempFile,
}

impl FakeServer {
    pub fn start(handler: impl Fn(&Request) -> Reply + Send + Sync + 'static) -> Self {
        Self::with_hosts(&["localhost"], handler)
    }

    pub fn with_hosts(hosts: &[&str], handler: impl Fn(&Request) -> Reply + Send + Sync + 'static) -> Self {
        Self::listen(TcpListener::bind("127.0.0.1:0").unwrap(), hosts, handler)
    }

    pub fn listen(listener: TcpListener, hosts: &[&str], handler: impl Fn(&Request) -> Reply + Send + Sync + 'static) -> Self {
        let (tls, authority) = certificates(hosts);
        let port = listener.local_addr().unwrap().port();
        let (requests, hosts) = (Arc::<Mutex<Vec<_>>>::default(), Arc::<Mutex<Vec<_>>>::default());
        let hung_up = Arc::<AtomicUsize>::default();
        let server = Self { port, requests: requests.clone(), hosts: hosts.clone(), hung_up: hung_up.clone(), authority };
        let handler: Arc<Handler> = Arc::new(handler);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (handler, requests, hosts, tls) = (handler.clone(), requests.clone(), hosts.clone(), tls.clone());
                let hung_up = hung_up.clone();
                std::thread::spawn(move || {
                    stream.set_read_timeout(Some(PATIENCE)).ok()?;
                    stream.set_write_timeout(Some(PATIENCE)).ok()?;
                    let mut stream = BufReader::new(stream);
                    let request = read_request(&mut stream)?;
                    if request.method != "CONNECT" {
                        let answered = answer(stream.get_mut(), request, &handler, &requests);
                        hung_up.fetch_add(answered.is_none().into(), Ordering::SeqCst);
                        return answered;
                    }
                    hosts.lock().unwrap().push(request.path.rsplit_once(':')?.0.to_owned());
                    let mut stream: TcpStream = stream.into_inner();
                    stream.write_all(b"HTTP/1.1 200 OK\r\n\r\n").ok()?;
                    let mut stream = BufReader::new(StreamOwned::new(ServerConnection::new(tls).ok()?, stream));
                    let request = read_request(&mut stream)?;
                    answer(stream.get_mut(), request, &handler, &requests)?;
                    stream.get_mut().conn.send_close_notify();
                    stream.get_mut().flush().ok()
                });
            }
        });
        server
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    pub fn requests(&self) -> Vec<Request> {
        self.requests.lock().unwrap().clone()
    }

    pub fn paths(&self) -> Vec<String> {
        self.requests().into_iter().map(|request| request.path).collect()
    }

    pub fn auths(&self) -> Vec<String> {
        self.requests().into_iter().map(|request| request.auth).collect()
    }

    pub fn hosts(&self) -> Vec<String> {
        self.hosts.lock().unwrap().clone()
    }

    /// How many callers closed the connection before the end of their answer.
    pub fn hung_up(&self) -> usize {
        self.hung_up.load(Ordering::SeqCst)
    }

    /// Variables that send a gateway's calls here, whatever host they are for.
    pub fn trusting(&self) -> [(&'static str, String); 2] {
        [("HTTPS_PROXY", self.url("")), ("NODE_EXTRA_CA_CERTS", self.authority.path().to_str().unwrap().to_owned())]
    }
}

fn read_request(stream: &mut impl BufRead) -> Option<Request> {
    let mut line = || {
        let mut line = String::new();
        (stream.read_line(&mut line).ok()? > 0).then(|| line.trim_end().to_owned())
    };
    let first = line()?;
    let mut words = first.split(' ');
    let (method, path) = (words.next()?.to_owned(), words.next()?.to_owned());
    let (mut auth, mut agent, mut length) = (String::new(), String::new(), 0);
    loop {
        let header = line()?;
        let Some((name, value)) = header.split_once(':') else { break };
        match name.to_lowercase().as_str() {
            "authorization" => auth = value.trim().to_owned(),
            "user-agent" => agent = value.trim().to_owned(),
            "content-length" => length = value.trim().parse().ok()?,
            _ => {}
        }
    }
    let mut body = vec![0; length];
    stream.read_exact(&mut body).ok()?;
    Some(Request { method, path, auth, agent, body: serde_json::from_slice(&body).unwrap_or_default() })
}

fn answer(stream: &mut impl Write, request: Request, handler: &Arc<Handler>, requests: &Mutex<Vec<Request>>) -> Option<()> {
    requests.lock().unwrap().push(request.clone());
    let reply = handler(&request);
    std::thread::sleep(reply.delay);
    let kind = if reply.body.starts_with(b"data:") { "text/event-stream" } else { "application/json" };
    let length = reply.length.unwrap_or(reply.body.len());
    let status = reply.status;
    write!(stream, "HTTP/1.1 {status} X\r\nContent-Type: {kind}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n").ok()?;
    if reply.pause.is_zero() {
        stream.write_all(&reply.body).ok()?;
        return stream.flush().ok();
    }
    for event in String::from_utf8(reply.body).unwrap().split_inclusive("\n\n") {
        stream.write_all(event.as_bytes()).ok()?;
        stream.flush().ok()?;
        std::thread::sleep(reply.pause);
    }
    Some(())
}

fn certificates(hosts: &[&str]) -> (Arc<ServerConfig>, tempfile::NamedTempFile) {
    let (ca_key, key) = (rcgen::KeyPair::generate().unwrap(), rcgen::KeyPair::generate().unwrap());
    let mut ca = rcgen::CertificateParams::default();
    ca.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
    ca.distinguished_name.push(rcgen::DnType::CommonName, "Twinlex test CA");
    let mut authority = tempfile::NamedTempFile::new().unwrap();
    authority.write_all(ca.self_signed(&ca_key).unwrap().pem().as_bytes()).unwrap();
    let issuer = rcgen::Issuer::new(ca, ca_key);
    let names: Vec<String> = hosts.iter().map(|host| (*host).to_owned()).collect();
    let leaf = rcgen::CertificateParams::new(names).unwrap().signed_by(&key, &issuer).unwrap();
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der()));
    #[expect(deprecated, reason = "the provider the HTTP client uses too; a second one only for tests would take long to compile")]
    let tls = ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![leaf.der().clone()], key)
        .unwrap();
    (Arc::new(tls), authority)
}

/// An OpenAI-compatible provider that answers every question with "xin chào", in one piece or streamed, and lists two models.
pub fn provider(cost: Option<f64>) -> impl Fn(&Request) -> Reply + Send + Sync {
    move |request| {
        if request.method == "GET" {
            let models = json!({"object": "list", "data": [{"id": "llama3.2"}, {"id": "openai/qwen2.5"}, {"id": "nomic-embed-text"}]});
            return if request.path == "/v1/models" { Reply::json(200, &models) } else { Reply::json(404, &json!({})) };
        }
        let mut usage = json!({"prompt_tokens": 12, "completion_tokens": 3, "total_tokens": 15});
        if let Some(cost) = cost {
            usage["cost"] = cost.into();
        }
        let base = |choice: Value| json!({"id": "x", "object": "chat.completion", "created": 1, "model": "stub", "choices": [choice]});
        if request.body["stream"] != true {
            let mut whole = base(json!({"index": 0, "message": {"role": "assistant", "content": "xin chào"}, "finish_reason": "stop"}));
            whole["usage"] = usage;
            return Reply::json(200, &whole);
        }
        let mut last = base(json!({"index": 0, "delta": {}, "finish_reason": "stop"}));
        last["usage"] = usage;
        let text = base(json!({"index": 0, "delta": {"role": "assistant", "content": "xin chào"}, "finish_reason": null}));
        Reply::new(200, format!("data: {text}\n\ndata: {last}\n\ndata: [DONE]\n\n"))
    }
}

/// A provider that refuses every key, and repeats it as real ones do.
pub fn refusing(request: &Request) -> Reply {
    let key = request.auth.trim_start_matches("Bearer ");
    Reply::json(401, &json!({"error": {"message": format!("Incorrect API key provided: {key}."), "code": "invalid_api_key"}}))
}

/// Writes lines (x, baseline, size, text) in Helvetica on a page.
pub fn put(document: &mut PdfDocument, page: i32, lines: &[(f32, f32, f32, &str)]) {
    let mut page = document.load_pdf_page(page).unwrap();
    let mut shape = Shape::new(&mut page).unwrap();
    for (x, y, size, text) in lines {
        shape.insert_text(Point::new(*x, *y), text, &TextOptions { fontsize: *size, ..TextOptions::default() }).unwrap();
    }
    shape.commit(document, true).unwrap();
}

/// The document as another program gets it: saved and opened again.
pub fn reopened(document: &PdfDocument) -> PdfDocument {
    let mut bytes = Vec::new();
    document.write_to(&mut bytes).unwrap();
    pdf_store::from_bytes(&bytes).unwrap()
}

/// The lines of a page, in the order of the alphabet.
pub fn text_of(document: &PdfDocument, page: i32) -> Vec<String> {
    let text = PageText::read(&reopened(document).load_page(page).unwrap()).unwrap();
    let mut lines: Vec<String> = text.lines.iter().map(|line| line.text().trim().to_owned()).collect();
    lines.sort();
    lines
}

/// Writes on the first page of a document, in Times.
pub struct Writer {
    pub document: PdfDocument,
    fonts: HashMap<&'static str, Font>,
}

impl Writer {
    pub fn new(pages: usize, size: Size) -> Self {
        let mut document = pdf_store::new();
        for _ in 0..pages {
            document.new_page(size).unwrap();
        }
        let font = |name, font| (name, Font::new(font).unwrap());
        let fonts = [font("tiro", "Times-Roman"), font("tiit", "Times-Italic"), font("tibo", "Times-Bold")];
        Self { document, fonts: fonts.into() }
    }

    pub fn width(&self, text: &str, font: &str, size: f32) -> f32 {
        let font = &self.fonts[font];
        text.chars().map(|c| font.advance_glyph(font.encode_character(c as i32).unwrap()).unwrap()).sum::<f32>() * size
    }

    /// Returns where the text ends.
    pub fn text(&mut self, x: f32, y: f32, text: &str, font: &str, size: f32) -> f32 {
        let mut page = self.document.load_pdf_page(0).unwrap();
        let mut shape = Shape::new(&mut page).unwrap();
        let options = TextOptions { fontname: font.into(), fontsize: size, ..TextOptions::default() };
        shape.insert_text(Point::new(x, y), text, &options).unwrap();
        shape.commit(&mut self.document, true).unwrap();
        x + self.width(text, font, size)
    }

    pub fn shape(&mut self, draw: impl FnOnce(&mut Shape<'_>)) {
        let mut page = self.document.load_pdf_page(0).unwrap();
        let mut shape = Shape::new(&mut page).unwrap();
        draw(&mut shape);
        shape.commit(&mut self.document, true).unwrap();
    }
}

/// A link on `bounds` to a page.
pub fn goto(page: u32, bounds: Rect) -> PdfLink {
    PdfLink { bounds, action: LinkAction::Dest(PdfDestination::Page { page, kind: DestinationKind::Fit }) }
}

/// A page as the place an outline entry leads to.
pub fn at(page: u32) -> mupdf::link::LinkDestination {
    let loc = mupdf::document::Location { chapter: 0, page_in_chapter: page, page_number: page };
    mupdf::link::LinkDestination { loc, kind: DestinationKind::Fit }
}
