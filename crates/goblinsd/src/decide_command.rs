use crate::{call_within, show};
use anyhow::{Context, Result, ensure};
use clap::{Subcommand, ValueEnum};
use serde_json::{Value, json};
use std::{
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};

const SCORE_WAIT: Duration = Duration::from_secs(3600);
const IMPORT_WAIT: Duration = Duration::from_secs(120);
const MAX_INPUT_BYTES: u64 = 16 * 1024 * 1024;
const MICROS_PER_UNIT: f64 = 1_000_000.0;

#[derive(Clone, Copy, ValueEnum)]
pub enum Question {
    Kind,
    Triage,
}

#[derive(Subcommand)]
pub enum DecideCommand {
    #[command(
        about = "Ask the decision model, while the owner has it on, every item of a labelled set of JSON lines with id, project_id, input and label, each project granted, within the daily cap and never spending past the budget at the model's listed price"
    )]
    Score {
        question: Question,
        #[arg(long)]
        set: PathBuf,
        #[arg(
            long,
            help = "The most the scoring record may count, all runs together"
        )]
        budget: f64,
        #[arg(long, default_value_t = 0.8)]
        floor: f64,
    },
}

fn read_bounded(path: &Path) -> Result<String> {
    let mut text = String::new();
    std::fs::File::open(path)
        .with_context(|| format!("open {}", path.display()))?
        .take(MAX_INPUT_BYTES + 1)
        .read_to_string(&mut text)?;
    ensure!(
        text.len() as u64 <= MAX_INPUT_BYTES,
        "{} is larger than its limit",
        path.display()
    );
    Ok(text)
}

fn micros(amount: f64, what: &str) -> Result<u64> {
    ensure!(
        amount.is_finite() && amount > 0.0 && amount <= 1000.0,
        "the {what} is above zero and at most 1000"
    );
    Ok((amount * MICROS_PER_UNIT).round() as u64)
}

pub async fn decide(state: &Path, command: DecideCommand) -> Result<()> {
    match command {
        DecideCommand::Score {
            question,
            set,
            budget,
            floor,
        } => {
            let items = read_bounded(&set)?
                .lines()
                .filter(|line| !line.trim().is_empty())
                .map(serde_json::from_str::<Value>)
                .collect::<std::result::Result<Vec<_>, _>>()
                .context("the set is JSON lines of id, project_id, input and label")?;
            let question = match question {
                Question::Kind => "kind",
                Question::Triage => "triage",
            };
            show(
                call_within(
                    state,
                    "POST",
                    "/v2/decision-model/score",
                    Some(json!({
                        "use": question,
                        "items": items,
                        "budget_micros": micros(budget, "budget")?,
                        "floor": floor,
                    })),
                    SCORE_WAIT,
                )
                .await?,
            )
        }
    }
}

pub async fn v1_import(
    state: &Path,
    from: &Path,
    should_apply: bool,
    is_unbounded_model_allowed: bool,
) -> Result<()> {
    let routing: Value =
        serde_json::from_str(&read_bounded(from)?).context("the V1 routing table is JSON")?;
    show(
        call_within(
            state,
            "POST",
            "/v2/decision-model/v1-import",
            Some(json!({
                "routing": routing,
                "apply": should_apply,
                "allow_unbounded_model": is_unbounded_model_allowed,
            })),
            IMPORT_WAIT,
        )
        .await?,
    )
}
