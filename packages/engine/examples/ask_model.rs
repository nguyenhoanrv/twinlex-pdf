//! Asks the model that a file of variables names, for the evaluations in tools/eval. Costs money, unless the model is a local one.
//!
//!   cargo run --release --example ask_model -- --env-file FILE [--model M] [--workers N] [--review] < REQUESTS.jsonl
//!
//! Every line of the input is a question, `{"messages", "temperature"}`, answered with `{"text"}`. With `--review` it is a translation to
//! review, `{"request", "source", "draft"}`: the review pass of a translation is asked about it, and `{"text", "refusal"}` says why its
//! answer would not be used, null when it would. The answers come in the order of the input; the last line is `{"model", "usage"}`.

use std::io::BufRead;
use std::path::PathBuf;

use anyhow::Context;
use clap::Parser;
use futures_util::{StreamExt, TryStreamExt, stream};
use serde_json::{Value, json};
use twinlex_engine::env::Env;
use twinlex_engine::gateway::Gateways;
use twinlex_engine::llm::{Llm, Options};
use twinlex_engine::review::{guards::refusal, prompt};
use twinlex_engine::settings::Settings;
use twinlex_engine::source_lang::ENGLISH;
use twinlex_engine::text::strip;

/// As in a translation.
const ATTEMPTS: u32 = 3;

#[derive(Parser)]
struct Args {
    /// may be missing, when the variables are set already
    #[arg(long)]
    env_file: PathBuf,
    /// default: the one of the file, with --review its review model
    #[arg(long)]
    model: Option<String>,
    /// how many are asked at a time
    #[arg(long, default_value_t = 1)]
    workers: usize,
    #[arg(long)]
    review: bool,
}

fn text<'a>(line: &'a Value, name: &str) -> anyhow::Result<&'a str> {
    line[name].as_str().with_context(|| format!("no `{name}` in {line}"))
}

async fn answer(llm: &Llm, line: Value) -> anyhow::Result<Value> {
    let messages = line["messages"].as_array().with_context(|| format!("no `messages` in {line}"))?;
    let options = Options { temperature: line["temperature"].as_f64().unwrap_or_default(), ..Options::default() };
    Ok(json!({"text": strip(&llm.complete(messages, options).await?.0)}))
}

async fn review(llm: &Llm, line: Value) -> anyhow::Result<Value> {
    let (source, draft) = (text(&line, "source")?, text(&line, "draft")?);
    let answer = llm.ask(&prompt(ENGLISH, false, text(&line, "request")?, draft), 0.0).await?;
    let edited = strip(&answer);
    Ok(json!({"text": edited, "refusal": refusal(source, draft, edited, ENGLISH)}))
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let mut variables = Env::of_this_process();
    if args.env_file.is_file() {
        variables.load_file(&args.env_file).with_context(|| args.env_file.display().to_string())?;
    }
    if let Some(model) = &args.model {
        variables.set("TWINLEX_REVIEW_MODEL", model);
    }
    let settings = Settings::from_variables(&mut variables, args.model.as_deref())?;
    let (model, api_base) = (if args.review { &settings.review_model } else { &settings.model }, settings.api_base.as_deref());
    let gateways = Gateways::new(variables);
    gateways.check_can_pay(model, api_base).await?;
    let llm = Llm::new(&gateways, model, api_base, settings.qps, ATTEMPTS)?;
    let lines = std::io::stdin().lock().lines().map(|line| Ok(serde_json::from_str(&line?)?)).collect::<anyhow::Result<Vec<Value>>>()?;
    let ask = async |line| if args.review { review(&llm, line).await } else { answer(&llm, line).await };
    let mut answers = stream::iter(lines).map(ask).buffered(args.workers.max(1));
    while let Some(answer) = answers.try_next().await? {
        println!("{answer}");
    }
    println!("{}", json!({"model": model, "usage": llm.usage().to_json()}));
    Ok(())
}
