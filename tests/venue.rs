use fixreagent::*;

const VENUE: &str = r#"<fix major="4" minor="4">
<header><field name="BeginString" required="Y"/><field name="BodyLength" required="Y"/><field name="MsgType" required="Y"/></header><trailer><field name="CheckSum" required="Y"/></trailer>
<messages><message name="Heartbeat" msgtype="0"><component name="Broker" required="Y"/></message></messages>
<components><component name="Broker"><field name="Desk" required="Y"/></component></components>
<fields><field number="10" name="CheckSum" type="STRING"/><field number="8" name="BeginString" type="STRING"/><field number="9" name="BodyLength" type="LENGTH"/><field number="35" name="MsgType" type="STRING"/>
<field number="9001" name="Desk" type="CHAR"><value enum="A" description="Asia"/></field></fields>
</fix>"#;

#[test]
fn import_is_atomic_and_isolated() {
    let standard = Profile::standard(Version::Fix44);
    let venue = Profile::quickfix(Version::Fix44, VENUE).unwrap();
    assert_ne!(standard.digest(), venue.digest());
    for invalid in [
        VENUE.replacen("Desk", "Undefined", 1),
        VENUE.replace(
            r#"<field name="Desk" required="Y"/>"#,
            r#"<component name="Broker" required="Y"/>"#,
        ),
        VENUE.replace("minor=\"4\"", "minor=\"3\""),
    ] {
        assert!(Profile::quickfix(Version::Fix44, &invalid).is_err());
    }
    let input = Input::text(
        b"8=FIX.4.4|9=12|35=0|9001=A|10=000|",
        b"|",
        Capture::Complete,
    );
    assert!(
        standard
            .validate(input)
            .findings
            .iter()
            .any(|f| f.rule == "field.unknown")
    );
    assert!(
        !venue
            .validate(input)
            .findings
            .iter()
            .any(|f| f.outcome == Outcome::Fail)
    );
    assert!(
        venue
            .validate(Input::text(b"35=0|", b"|", Capture::Complete))
            .findings
            .iter()
            .any(|f| f.tag == Some(9001) && f.source == Source::Venue)
    );
    assert!(
        venue
            .validate(Input::text(b"35=D|", b"|", Capture::Complete))
            .findings
            .iter()
            .any(|f| f.outcome == Outcome::Unsupported)
    );
}

#[test]
fn derived_profile_keeps_other_definitions() {
    let base = Profile::standard(Version::Fix42);
    let venue = base
        .derive(|dictionary| {
            dictionary.fields.insert(
                9001,
                Definition {
                    name: "Desk".into(),
                    kind: "STRING".into(),
                    values: Default::default(),
                },
            );
            dictionary
                .messages
                .get_mut("0")
                .unwrap()
                .members
                .push(Member::Field(9001, true));
        })
        .unwrap();
    assert!(venue.field(9001).is_some());
    assert!(base.field(9001).is_none());
}

#[test]
fn quickfix_rejects_dtd_and_external_xml_resources() {
    let internal_dtd = format!(
        "<!DOCTYPE fix [<!ENTITY desk \"Desk\">]>{}",
        VENUE.replace("name=\"Desk\"", "name=\"&desk;\"")
    );
    let external_entity =
        format!("<!DOCTYPE fix [<!ENTITY ext SYSTEM \"file:///etc/passwd\">]>{VENUE}");
    for xml in [internal_dtd, external_entity] {
        assert!(
            Profile::quickfix(Version::Fix44, &xml).is_err(),
            "DTD or external XML entity must be rejected"
        );
    }
}
