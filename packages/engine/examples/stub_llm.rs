//! A model provider for trying things without paying: it "translates" a text by putting `[VI]` before it. The tests use the same one.
//!
//!   cargo run --example stub_llm -- --port 9911 [--log requests.jsonl] [--delay SECONDS] [--fails-after N --status 401]
//!   OPENAI_API_KEY=stub target/debug/twinlex translate FILE.pdf --model openai/stub --api-base http://127.0.0.1:9911/v1
//!
//! The first line printed is the address. A question to the assistant with `[SLOW]` in it is answered slowly.

use std::net::TcpListener;
use std::path::PathBuf;
use std::time::Duration;

use clap::Parser;
use twinlex_engine::{drawing, env, pdf_store};

#[allow(dead_code, reason = "not every helper of the unit tests is needed here")]
#[path = "../src/tests/support.rs"]
mod server;
#[allow(dead_code, reason = "the tests look at the requests")]
#[path = "../tests/runs/stub.rs"]
mod stub;

#[derive(Parser)]
struct Args {
    /// 0 lets the system choose
    #[arg(long, default_value_t = 9911)]
    port: u16,
    /// every request is added to this file, as one line of JSON
    #[arg(long)]
    log: Option<PathBuf>,
    /// seconds before every answer
    #[arg(long, default_value_t = 0.0)]
    delay: f64,
    /// this many requests are answered, and the others refused
    #[arg(long)]
    fails_after: Option<usize>,
    /// how they are refused: 401 repeats the key, 402 means that there is no money left, 503 that the provider is down
    #[arg(long, default_value_t = 503)]
    status: u16,
}

fn main() -> std::io::Result<()> {
    let args = Args::parse();
    let listener = TcpListener::bind(("127.0.0.1", args.port))?;
    let stub = stub::Stub {
        log: args.log,
        delay: Duration::from_secs_f64(args.delay),
        fails_after: args.fails_after.map(|count| (count, args.status)),
        ..stub::Stub::default()
    };
    println!("{}", stub.listen(listener, &["localhost"]).url());
    loop {
        std::thread::park();
    }
}
