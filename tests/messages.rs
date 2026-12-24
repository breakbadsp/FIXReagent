use fixreagent::*;

mod common;
use common::frame;

#[test]
fn rejected_order_reports_both_errors() {
    let bytes = frame(
        "FIX.4.4",
        "35=D|49=B|56=S|34=1042|52=20261213-10:00:00|11=X|55=ABC|54=Z|60=20261213-10:00:00|38=ABC|40=1|",
    );
    let result = Profile::standard(Version::Fix44).validate(Input::wire(&bytes));
    assert_eq!(
        result
            .findings
            .iter()
            .map(|f| (f.rule.as_str(), f.tag))
            .collect::<Vec<_>>(),
        [("field.enum", Some(54)), ("field.type", Some(38))]
    );
}

#[test]
fn standard_profiles_validate_wire_and_detect_corruption() {
    for (version, fields, messages) in [
        (Version::Fix42, 405, 46),
        (Version::Fix43, 635, 68),
        (Version::Fix44, 912, 93),
    ] {
        let profile = Profile::standard(version);
        assert_eq!(profile.dictionary().fields.len(), fields);
        assert_eq!(profile.dictionary().messages.len(), messages);
        assert_eq!(profile.field(54).unwrap().values["1"], "Buy");
        let mut wire = frame(
            version.begin_string(),
            "35=0|49=A|56=B|34=1|52=20240229-23:59:59.001|",
        );
        let result = profile.validate(Input::wire(&wire));
        assert!(result.findings.is_empty(), "{:?}", result.findings);
        wire[12] = b'9';
        let result = profile.validate(Input::wire(&wire));
        for rule in ["frame.length", "frame.checksum"] {
            assert!(
                result
                    .findings
                    .iter()
                    .any(|f| f.rule == rule && f.outcome == Outcome::Fail)
            )
        }
    }
}

#[test]
fn binary_payload_is_not_a_field() {
    for version in Version::ALL {
        let wire = frame(
            version.begin_string(),
            "35=A|49=A|56=B|34=1|52=20261213-00:00:00|98=0|108=30|95=6|96=A|54=Z|",
        );
        let profile = Profile::standard(version);
        let result = profile.validate(Input::wire(&wire));
        assert_eq!(result.value(96), Some(&b"A\x0154=Z"[..]));
        assert_eq!(result.value(54), None);
        assert!(result.findings.is_empty(), "{:?}", result.findings);
        let short = &wire[..wire.len() - 12];
        let truncated = profile.validate(Input {
            capture: Capture::Truncated,
            ..Input::wire(short)
        });
        assert_eq!(truncated.outcome(), Outcome::Inconclusive);
        assert!(
            profile
                .validate(Input::wire(short))
                .findings
                .iter()
                .any(|f| f.rule == "data.length" && f.outcome == Outcome::Fail)
        );
    }
}

#[test]
fn logs_preserve_locations_and_do_not_claim_wire_integrity() {
    for delimiter in ["|", "^A", "~~"] {
        let text = [
            "35=D",
            "54=Z",
            "38=ABC",
            "54=1",
            "55=",
            "40=2",
            "52=20230229-00:00:00",
        ]
        .join(delimiter);
        let profile = Profile::standard(Version::Fix44);
        let result = profile.validate(Input::text(
            text.as_bytes(),
            delimiter.as_bytes(),
            Capture::Unknown,
        ));
        for rule in ["field.enum", "field.duplicate", "field.empty", "field.type"] {
            assert!(
                result
                    .findings
                    .iter()
                    .any(|f| f.rule == rule && f.outcome == Outcome::Fail)
            )
        }
        let side = &result.fields[1];
        assert_eq!(&text[side.value_span.clone()], "Z");
        for rule in ["frame.length", "frame.checksum", "order.price"] {
            assert!(
                result
                    .findings
                    .iter()
                    .any(|f| f.rule == rule && f.outcome == Outcome::Inconclusive)
            )
        }
    }
}

#[test]
fn nested_groups_preserve_scope() {
    let profile = Profile::standard(Version::Fix44);
    let text = b"35=D|453=2|448=A|447=D|452=1|802=1|523=X|803=1|448=B|447=D|452=1|";
    let result = profile.validate(Input::text(text, b"|", Capture::Unknown));
    assert_eq!(
        result.fields[6].path,
        [
            Entry {
                group: 453,
                index: 1
            },
            Entry {
                group: 802,
                index: 1
            }
        ]
    );
    assert_eq!(
        result.fields[8].path,
        [Entry {
            group: 453,
            index: 2
        }]
    );
    assert!(
        !result.findings.iter().any(|f| f.outcome == Outcome::Fail),
        "{:?}",
        result.findings
    );
}

#[test]
fn malformed_inputs_never_escape_the_original_buffer() {
    let profile = Profile::standard(Version::Fix44);
    for input in [
        b"8=FIX.4.4\x019=8\x0135=0\x0110=011\x01".as_slice(),
        b"95=4294967295\x0196=\xff",
        b"=\x01\x01\x00\xff=1\x01",
    ] {
        for length in 0..=input.len() {
            let result = profile.validate(Input::wire(&input[..length]));
            for field in result.fields {
                assert_eq!(field.value, &input[field.value_span])
            }
        }
    }
}

#[test]
fn required_fields_and_versions_are_checked_independently() {
    for version in Version::ALL {
        let profile = Profile::standard(version);
        for (kind, tag, field) in [("2", 44, "44=1.00|"), ("3", 99, "99=1.00|")] {
            let prefix = format!(
                "35=D|49=A|56=B|34=1|52=20261213-01:00:00|11=ABC|21=1|55=TEST|54=1|60=20261213-01:00:00|38=25|40={kind}|"
            );
            let missing = frame(version.begin_string(), &prefix);
            let complete = frame(version.begin_string(), &(prefix + field));
            let issues = profile.validate(Input::wire(&missing)).findings;
            assert_eq!(issues.len(), 1, "{version:?} {issues:?}");
            assert_eq!(issues[0].tag, Some(tag));
            assert_eq!(issues[0].rule, "order.price");
            assert_eq!(
                profile.validate(Input::wire(&complete)).outcome(),
                Outcome::Pass
            );
        }
    }
    let result = Profile::standard(Version::Fix42).validate(Input::text(
        b"35=0|447=B|11=XYZ|999999=Z|",
        b"|",
        Capture::Unknown,
    ));
    for rule in ["field.version", "field.disallowed", "field.unknown"] {
        assert!(result.findings.iter().any(|f| f.rule == rule))
    }
}

#[test]
fn damaged_group_and_clock_errors_are_located() {
    let profile = Profile::standard(Version::Fix44);
    let result = profile.validate(Input::text(
        b"35=D|52=20250101-12:00:00|122=20250101-12:00:01|453=2|447=D|452=1|447=D|55=XYZ|",
        b"|",
        Capture::Complete,
    ));
    for rule in [
        "time.original",
        "group.delimiter",
        "group.order",
        "field.duplicate",
        "group.count",
    ] {
        assert!(result.findings.iter().any(|f| f.rule == rule), "{rule}");
    }
}

#[test]
fn an_empty_venue_header_cannot_bypass_wire_framing() {
    let venue = Profile::standard(Version::Fix44).derive(|d| {
        d.header.clear();
        d.trailer.clear();
    });
    if let Ok(profile) = venue {
        assert_eq!(profile.validate(Input::wire(b"")).outcome(), Outcome::Fail);
    }
}

#[test]
fn unknown_capture_does_not_claim_the_last_wire_value_is_complete() {
    let input = Input {
        capture: Capture::Truncated,
        ..Input::wire(b"35=D\x0154=Z")
    };
    let result = Profile::standard(Version::Fix44).validate(input);
    assert!(result.value(54).is_none());
    assert_eq!(result.outcome(), Outcome::Inconclusive);
}

#[test]
fn wire_values_can_contain_printable_separators() {
    let bytes = frame(
        "FIX.4.4",
        "35=5|49=A|56=B|34=1|52=20261213-10:00:00|58=one:two|",
    );
    let mut bytes = bytes;
    let colon = bytes.windows(7).position(|s| s == b"one:two").unwrap() + 3;
    bytes[colon] = b'|';
    let result = Profile::standard(Version::Fix44).validate(Input::wire(&bytes));
    assert_eq!(result.text(58), Some("one|two"));
    assert_eq!(
        &bytes[result
            .fields
            .iter()
            .find(|f| f.tag == 58)
            .unwrap()
            .value_span
            .clone()],
        b"one|two"
    );
    assert_eq!(result.findings.len(), 1);
    assert_eq!(result.findings[0].rule, "frame.checksum");
}

#[test]
fn same_corrupt_frame_is_inconclusive_when_capture_is_incomplete() {
    let mut bytes = frame("FIX.4.3", "35=0|49=A|56=B|34=1|52=20261213-10:00:00|");
    let index = bytes.len() - 2;
    bytes[index] = if bytes[index] == b'1' { b'2' } else { b'1' };
    let profile = Profile::standard(Version::Fix43);
    let wire = Input::wire(&bytes);
    assert_eq!(profile.validate(wire).outcome(), Outcome::Fail);
    assert_eq!(
        profile
            .validate(Input {
                capture: Capture::Unknown,
                ..wire
            })
            .outcome(),
        Outcome::Inconclusive
    );
}

#[test]
fn standard_dictionaries_pass_reference_and_length_pair_checks() {
    for version in Version::ALL {
        let profile = Profile::standard(version);
        assert!(
            profile.derive(|_| {}).is_ok(),
            "{version:?} built-in dictionary failed integrity check"
        );
        assert_eq!(profile.dictionary().lengths.get(&95), Some(&96));
    }
    let fix42 = Profile::standard(Version::Fix42);
    let fix43 = Profile::standard(Version::Fix43);
    let fix44 = Profile::standard(Version::Fix44);
    assert_eq!(fix42.field(22).unwrap().name, "IDSource");
    assert_eq!(fix43.field(22).unwrap().name, "SecurityIDSource");
    assert_eq!(fix44.field(22).unwrap().name, "SecurityIDSource");
    assert_eq!(fix43.field(447).unwrap().name, "PartyIDSource");
}

#[test]
fn agreed_tags_do_not_break_parties_or_change_standard_validation() {
    for version in [Version::Fix43, Version::Fix44] {
        let standard = Profile::standard(version);
        let bytes = frame(
            version.begin_string(),
            "35=D|49=B|56=S|34=1|52=20261213-10:00:00|11=X|21=1|55=ABC|54=1|60=20261213-10:00:00|38=2|40=1|9002=x|453=2|448=A|9001=a|447=D|452=3|448=B|9001=b|447=D|452=1|",
        );
        let strict = standard.validate(Input::wire(&bytes));
        assert!(
            strict
                .findings
                .iter()
                .any(|f| f.rule == "field.unknown" && f.tag == Some(9001))
        );
        let agreed = standard.with_custom_tags(&[9001, 9002]).unwrap();
        let result = agreed.validate(Input::wire(&bytes));
        assert_eq!(result.outcome(), Outcome::Pass, "{:?}", result.findings);
        for tag in [447, 9001] {
            let paths: Vec<_> = result
                .fields
                .iter()
                .filter(|f| f.tag == tag)
                .map(|f| f.path.clone())
                .collect();
            assert_eq!(
                paths,
                [
                    vec![Entry {
                        group: 453,
                        index: 1
                    }],
                    vec![Entry {
                        group: 453,
                        index: 2
                    }]
                ]
            );
        }
        assert_ne!(standard.digest(), agreed.digest());
    }
}

#[test]
fn party_source_in_execution_reports_respects_the_version_and_group_order() {
    for version in [Version::Fix43, Version::Fix44] {
        let strict = Profile::standard(version);
        let agreed = strict.with_custom_tags(&[9001]).unwrap();
        for (profile, body, expected) in [
            (&strict, "453=1|448=P|447=D|452=3|", None),
            (&agreed, "453=1|448=P|9001=X|447=D|452=3|", None),
            (
                &agreed,
                "453=1|448=P|9001=X|447=Z|452=3|",
                Some(("field.enum", 447)),
            ),
            (
                &agreed,
                "453=1|448=P|452=3|9001=X|447=D|",
                Some(("group.order", 447)),
            ),
            (
                &agreed,
                "453=2|448=P|9001=X|447=D|452=3|",
                Some(("group.count", 453)),
            ),
            (
                &agreed,
                "453=1|448=P|9001=|447=D|452=3|",
                Some(("field.empty", 9001)),
            ),
            (
                &agreed,
                "453=1|448=P|9001=X|447=D|452=3|9002=Y|",
                Some(("field.unknown", 9002)),
            ),
        ] {
            let bytes = frame(
                version.begin_string(),
                &format!(
                    "35=8|49=B|56=S|34=1|52=20261213-10:00:00|37=O|17=E|150=0|39=0|55=ABC|54=1|151=2|14=0|6=0|{body}"
                ),
            );
            let result = profile.validate(Input::wire(&bytes));
            assert_eq!(
                result
                    .findings
                    .iter()
                    .map(|f| (f.rule.as_str(), f.tag.unwrap()))
                    .collect::<Vec<_>>(),
                expected.into_iter().collect::<Vec<_>>(),
                "{version:?} {body}"
            );
        }
    }
}

#[test]
fn custom_tags_are_explicit_and_part_of_the_replay_profile() {
    let base = Profile::standard(Version::Fix42);
    for tag in [0, 35, 447, 453] {
        assert!(base.with_custom_tags(&[tag]).is_err());
    }
    let profile = base.with_custom_tags(&[9002, 9001, 9001]).unwrap();
    assert_eq!(
        profile.digest(),
        base.with_custom_tags(&[9001, 9002]).unwrap().digest()
    );
    assert_eq!(
        base.digest(),
        profile.with_custom_tags(&[]).unwrap().digest()
    );
    let derived = profile.derive(|_| {}).unwrap();
    let mut bytes = frame(
        "FIX.4.2",
        "35=0|49=B|56=S|34=1|52=20261213-10:00:00|9001=x|",
    );
    assert_eq!(
        derived.validate(Input::wire(&bytes)).outcome(),
        Outcome::Pass
    );
    let index = bytes.len() - 9;
    bytes[index] = b'y';
    assert!(
        derived
            .validate(Input::wire(&bytes))
            .findings
            .iter()
            .any(|f| f.rule == "frame.checksum")
    );
    let log = Recording::new(&profile, Policy::default(), 0, vec![]);
    assert!(log.replay(&base).is_err());
    assert!(log.replay(&profile).is_ok());
}

#[test]
fn standard_digests_still_match_recordings_saved_before_custom_tags() {
    let expected = [
        "70ecde835309809c98fe8f342227209363b2096b4118b812043261796abe88cc",
        "b3f5d7a95be43e35c57167336d3d4e4494ed3c70e0611d9d547f2d4f3f7521cf",
        "4ad6495a7e08b8461ae36a9ace1875cec553f8369176eea67bf99835022ec296",
    ];
    assert_eq!(
        Version::ALL.map(|v| Profile::standard(v).digest().to_owned()),
        expected
    );
}

#[test]
fn agreed_tag_after_a_group_belongs_to_the_scope_that_continues() {
    let profile = Profile::standard(Version::Fix44)
        .with_custom_tags(&[9001, 9002])
        .unwrap();
    let head =
        "35=D|49=B|56=S|34=1|52=20261213-10:00:00|11=X|55=ABC|54=1|60=20261213-10:00:00|38=2|40=1|";
    let paths = |body: &str, tag| {
        let bytes = frame("FIX.4.4", &format!("{head}{body}"));
        let result = profile.validate(Input::wire(&bytes));
        assert_eq!(result.outcome(), Outcome::Pass, "{:?}", result.findings);
        result
            .fields
            .iter()
            .filter(|f| f.tag == tag)
            .map(|f| f.path.iter().map(|e| (e.group, e.index)).collect())
            .collect::<Vec<Vec<_>>>()
    };
    // The last entry ends, so the tag is in the body, also when it occurs in the entry.
    for tail in ["", "58=note|"] {
        let body = format!("453=1|448=A|9001=x|447=D|452=1|9002=y|9001=z|{tail}");
        assert_eq!(paths(&body, 9001), [vec![(453, 1)], vec![]]);
        assert_eq!(paths(&body, 9002), [vec![]]);
        let bytes = frame("FIX.4.4", &format!("{head}{body}"));
        assert_eq!(
            profile.validate(Input::wire(&bytes)).value(9002),
            Some(&b"y"[..])
        );
    }
    // Another entry follows, so the tag stays in the first one.
    assert_eq!(
        paths("453=2|448=A|447=D|452=1|9001=x|448=B|447=D|452=3|", 9001),
        [vec![(453, 1)]]
    );
    // A nested group ends, and the next outer entry follows.
    assert_eq!(
        paths(
            "453=2|448=A|447=D|452=1|802=1|523=S|803=1|9001=x|448=B|447=D|452=3|",
            9001
        ),
        [vec![(453, 1)]]
    );
}
