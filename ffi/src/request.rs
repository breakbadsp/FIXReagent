use engine::{
    CompareOptions, Mutation, PlanOptions, Profile, RecordedMessage, Recording, Scenario, Version,
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct Request {
    version: Version,
    dictionary: Option<String>,
    #[serde(flatten)]
    operation: Operation,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Operation {
    Catalogue,
    Validate {
        message: RecordedMessage,
    },
    Compare {
        left: RecordedMessage,
        right: RecordedMessage,
        #[serde(default)]
        ignore: Vec<u32>,
    },
    Replay {
        recording: Recording,
    },
    Coverage {
        recording: Recording,
        #[serde(default)]
        isolated: bool,
    },
    Plan {
        scenario: Scenario,
        options: PlanOptions,
        recording: Option<Recording>,
    },
    Simulate {
        scenario: Scenario,
        options: PlanOptions,
        seed: u64,
        max_delay_ms: u32,
        replies: Vec<Vec<RecordedMessage>>,
    },
    Mutate {
        message: RecordedMessage,
        edit: Mutation,
    },
    CoveringRows {
        rows: Vec<Vec<u32>>,
        strength: u32,
        seed: u64,
    },
    Differences {
        left: Recording,
        right: Recording,
    },
    Reduce {
        recording: Recording,
        scenario: Scenario,
    },
}

pub(super) fn execute(input: &[u8]) -> Result<Value, String> {
    let request: Request = serde_json::from_slice(input).map_err(|e| e.to_string())?;
    let profile = match request.dictionary {
        Some(xml) => Profile::quickfix(request.version, &xml)?,
        None => Profile::standard(request.version),
    };
    use Operation::*;
    Ok(match request.operation {
        Catalogue => {
            json!({"profile":profile.digest(),"scenarios":engine::catalogue().collect::<Vec<_>>()})
        }
        Validate { message } => {
            let analysis = profile.validate(message.input());
            json!({"outcome":analysis.outcome(),"findings":analysis.findings})
        }
        Compare {
            left,
            right,
            ignore,
        } => json!(engine::compare(
            &profile.validate(left.input()),
            &profile.validate(right.input()),
            &CompareOptions {
                ignore: ignore.into_iter().collect(),
                ..Default::default()
            }
        )),
        Replay { recording } => json!(recording.replay(&profile)?),
        Coverage {
            recording,
            isolated,
        } => {
            let report = recording.coverage(&profile)?;
            json!({"coverage":report,"missing":report.missing(isolated)})
        }
        Plan {
            scenario,
            options,
            recording,
        } => {
            let plan = profile.plan(scenario, &options)?;
            let log = recording.unwrap_or_else(|| plan.recording());
            json!({"plan":plan,"next":plan.next(&profile,&log)?,"recording":log})
        }
        Simulate {
            scenario,
            options,
            seed,
            max_delay_ms,
            replies,
        } => {
            let plan = profile.plan(scenario, &options)?;
            let mut script = replies.into_iter();
            let (log, outcome) = plan.simulate(&profile, seed, max_delay_ms, |_, _| {
                script
                    .next()
                    .ok_or("Missing reply batch")?
                    .into_iter()
                    .map(|frame| {
                        if frame.flow != engine::Flow::Received
                            || frame.capture != engine::Capture::Complete
                            || frame.delimiter.is_some()
                            || !frame.masked_tags.is_empty()
                        {
                            return Err("Supply complete received wire frames".into());
                        }
                        Ok(frame.bytes)
                    })
                    .collect()
            })?;
            json!({"recording":log,"outcome":outcome})
        }
        Mutate { message, edit } => {
            if message.capture != engine::Capture::Complete
                || message.delimiter.is_some()
                || !message.masked_tags.is_empty()
            {
                return Err("Mutation requires a complete wire frame".into());
            }
            json!(RecordedMessage::wire(
                engine::Flow::Unconfirmed,
                profile.mutate(&message.bytes, &edit)?
            ))
        }
        CoveringRows {
            rows,
            strength,
            seed,
        } => json!(engine::covering_rows(&rows, strength, seed)?),
        Differences { left, right } => json!(
            left.coverage(&profile)?
                .differences(&right.coverage(&profile)?)?
        ),
        Reduce {
            recording,
            scenario,
        } => json!(recording.reduce_failure(&profile, scenario)?),
    })
}
