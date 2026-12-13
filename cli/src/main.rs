//! File and console handling stays outside the analysis library.
mod probe;
use clap::{Parser, Subcommand};
use fixreagent::{Capture, CompareOptions, Input, Outcome, Profile, Recording, Version, compare};
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, Read, Write},
    path::PathBuf,
    process::ExitCode,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Parser)]
#[command(version, about = "Check FIX wire messages, logs and recorded sessions")]
struct Options {
    #[arg(long,global=true,default_value="4.4",value_parser=["4.2","4.3","4.4"])]
    fix: String,
    /// Full QuickFIX XML dictionary for the selected version.
    #[arg(long, global = true)]
    dictionary: Option<PathBuf>,
    #[arg(long, global = true)]
    json: bool,
    /// Select a literal text delimiter. The default input is a complete wire frame.
    #[arg(long, global = true)]
    delimiter: Option<String>,
    #[command(subcommand)]
    command: Command,
}
#[derive(Subcommand)]
enum Command {
    /// Check one message. Use - for standard input.
    Validate { file: String },
    /// Compare two messages byte for byte within each field.
    Compare {
        left: String,
        right: String,
        #[arg(long, value_delimiter = ',')]
        ignore: Vec<u32>,
    },
    /// List the supported counterparty scenarios.
    Catalogue,
    /// Score peer behavior in a JSON Lines recording. Never sends traffic.
    Coverage {
        file: String,
        /// Include isolated-session tests in the list of missing cases.
        #[arg(long)]
        isolated: bool,
    },
    /// Evaluate a JSON Lines recording with its original policy.
    Replay { file: String },
    /// Preview or run the Logon and TestRequest suite on an authorized test session.
    Probe(probe::Options),
}

fn read(path: &str) -> Result<Vec<u8>> {
    if path != "-" {
        return Ok(fs::read(path)?);
    }
    let mut bytes = vec![];
    io::stdin().read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn main() -> ExitCode {
    match run(Options::parse()) {
        Ok(Outcome::Pass | Outcome::Observation) => ExitCode::SUCCESS,
        Ok(Outcome::Fail) => ExitCode::from(1),
        Ok(_) => ExitCode::from(2),
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(2)
        }
    }
}
fn run(options: Options) -> Result<Outcome> {
    let version = match options.fix.as_str() {
        "4.2" => Version::Fix42,
        "4.3" => Version::Fix43,
        _ => Version::Fix44,
    };
    let profile = match options.dictionary {
        Some(path) => Profile::quickfix(version, &fs::read_to_string(path)?)?,
        None => Profile::standard(version),
    };
    let delimiter = options.delimiter.as_deref();
    if delimiter == Some("") {
        return Err("A text delimiter cannot be empty".into());
    }
    let (outcome, output) = match options.command {
        Command::Validate { file } => {
            let bytes = read(&file)?;
            let result = profile.validate(input(&bytes, delimiter));
            let fields: Vec<_> = result
                .fields
                .iter()
                .map(|field| {
                    let definition = profile.field(field.tag);
                    let meaning = definition.and_then(|d| d.values.get(field.text()?));
                    let value = field.display_value();
                    json!({
                        "tag": field.tag,
                        "name": definition.map(|d| &d.name),
                        "value": value,
                        "meaning": meaning,
                        "span": field.span,
                        "path": field.path,
                    })
                })
                .collect();
            let output = json!({
                "version": version,
                "profile": profile.digest(),
                "fields": fields,
                "findings": result.findings,
                "outcome": result.outcome(),
            });
            (result.outcome(), output)
        }
        Command::Compare {
            left,
            right,
            ignore,
        } => {
            let a = read(&left)?;
            let b = read(&right)?;
            let settings = CompareOptions {
                ignore: ignore.into_iter().collect(),
                ..Default::default()
            };
            let differences = compare(
                &profile.validate(input(&a, delimiter)),
                &profile.validate(input(&b, delimiter)),
                &settings,
            );
            let outcome = if differences.is_empty() {
                Outcome::Pass
            } else if differences.iter().any(|d| {
                matches!(
                    d.kind,
                    fixreagent::Change::Ambiguous | fixreagent::Change::Inconclusive
                )
            }) {
                Outcome::Inconclusive
            } else {
                Outcome::Fail
            };
            (
                outcome,
                json!({"outcome":outcome,"differences":differences}),
            )
        }
        Command::Catalogue => (
            Outcome::Observation,
            json!({"scenarios":fixreagent::catalogue().collect::<Vec<_>>()}),
        ),
        Command::Coverage { file, isolated } => {
            let recording = Recording::read(read(&file)?.as_slice())?;
            let coverage = recording.coverage(&profile)?;
            let outcome = if coverage.cases.values().any(|r| r.outcome == Outcome::Fail) {
                Outcome::Fail
            } else if coverage
                .cases
                .values()
                .any(|r| !matches!(r.outcome, Outcome::Pass | Outcome::Skipped))
            {
                Outcome::Inconclusive
            } else {
                Outcome::Observation
            };
            (
                outcome,
                json!({"coverage":coverage,"missing":coverage.missing(isolated)}),
            )
        }
        Command::Replay { file } => {
            let bytes = read(&file)?;
            let recording = Recording::read(bytes.as_slice())?;
            evaluate(&profile, &recording)?
        }
        Command::Probe(config) => {
            let Some(recording) = probe::run(&profile, config)? else {
                return Ok(Outcome::Observation);
            };
            evaluate(&profile, &recording)?
        }
    };
    let mut stdout = io::stdout().lock();
    let write_result = if options.json {
        writeln!(stdout, "{}", serde_json::to_string_pretty(&output)?)
    } else {
        summary(&mut stdout, &output, outcome)
    };
    if let Err(error) = write_result
        && error.kind() != io::ErrorKind::BrokenPipe
    {
        return Err(error.into());
    }
    Ok(outcome)
}

fn input<'a>(bytes: &'a [u8], delimiter: Option<&'a str>) -> Input<'a> {
    match delimiter {
        Some(text) => Input::text(
            bytes.strip_suffix(b"\n").unwrap_or(bytes),
            text.as_bytes(),
            Capture::Unknown,
        ),
        None => Input::wire(bytes),
    }
}

fn evaluate(profile: &Profile, recording: &Recording) -> Result<(Outcome, Value)> {
    if recording.header.run.is_some() {
        let (report, certificate) = recording.certify(profile)?;
        return Ok((
            certificate.outcome,
            json!({"report":report,"certificate":certificate}),
        ));
    }
    let report = recording.replay(profile)?;
    let outcome =
        if report
            .checks
            .iter()
            .any(|c| c.finding.outcome == Outcome::Fail)
        {
            Outcome::Fail
        } else if report.checks.iter().any(|c| {
            c.finding.outcome != Outcome::Pass && c.finding.outcome != Outcome::Observation
        }) {
            Outcome::Inconclusive
        } else {
            Outcome::Observation
        };
    Ok((outcome, json!({"report":report,"outcome":outcome})))
}

fn summary(writer: &mut impl Write, output: &Value, outcome: Outcome) -> io::Result<()> {
    writeln!(writer, "{outcome:?}")?;
    for spec in output["scenarios"].as_array().into_iter().flatten() {
        writeln!(
            writer,
            "{} [{}] {}",
            spec["scenario"].as_str().unwrap_or_default(),
            spec["mode"].as_str().unwrap_or_default(),
            spec["expect"].as_str().unwrap_or_default()
        )?;
    }
    if let Some(cases) = output["coverage"]["cases"].as_object() {
        for (name, result) in cases {
            writeln!(
                writer,
                "{name} {}",
                result["outcome"].as_str().unwrap_or_default()
            )?;
        }
        writeln!(writer, "Missing active cases {}", output["missing"])?;
    }
    for field in output["fields"].as_array().into_iter().flatten() {
        writeln!(
            writer,
            "{} {} {} {}",
            field["tag"],
            field["name"].as_str().unwrap_or("unknown"),
            field["value"],
            field["meaning"].as_str().unwrap_or("")
        )?;
    }
    let findings = output["findings"].as_array().into_iter().flatten();
    let session = output["report"]["checks"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|c| &c["finding"]);
    let mut unavailable = 0;
    for finding in findings.chain(session) {
        if finding["outcome"] == "Inconclusive" && finding["observed"] == "insufficient evidence" {
            unavailable += 1;
            continue;
        }
        writeln!(
            writer,
            "{} {} tag {} expected {} observed {}",
            finding["outcome"].as_str().unwrap_or_default(),
            finding["rule"].as_str().unwrap_or_default(),
            finding["tag"],
            finding["expected"],
            finding["observed"]
        )?;
    }
    if unavailable > 0 {
        writeln!(
            writer,
            "{unavailable} checks lack evidence. Use --json for details."
        )?;
    }
    for diff in output["differences"].as_array().into_iter().flatten() {
        writeln!(writer, "{} {}", diff["tag"], diff["kind"])?;
    }
    Ok(())
}
