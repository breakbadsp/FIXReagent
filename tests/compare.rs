use fixreagent::*;

fn diff(left: &[u8], right: &[u8], options: &CompareOptions) -> Vec<Difference> {
    let profile = Profile::standard(Version::Fix44);
    let read = |bytes| profile.validate(Input::text(bytes, b"|", Capture::Unknown));
    compare(&read(left), &read(right), options)
}
#[test]
fn order_and_occurrence() {
    let options = CompareOptions {
        ignore: [34, 52].into(),
        ..Default::default()
    };
    let changes = diff(
        b"34=1|44=1.00|55=X|55=Y|",
        b"34=2|52=X|44=1.0|55=X|55=Y|",
        &options,
    );
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].kind, Change::Changed);
    assert_eq!(changes[0].tag, Some(44));
    let changes = diff(b"55=X|38=1|", b"44=2|55=X|38=1|", &options);
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].kind, Change::Added);
}
#[test]
fn keyed_group_changes() {
    let options = CompareOptions {
        keys: [(453, vec![448])].into(),
        ..Default::default()
    };
    let left = b"35=D|453=2|448=A|452=1|448=B|452=2|";
    let right = b"35=D|453=2|448=B|452=3|448=A|452=1|";
    let changes = diff(left, right, &options);
    let changed: Vec<_> = changes
        .iter()
        .filter(|c| c.kind == Change::Changed)
        .collect();
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].tag, Some(452));
    assert_eq!(changed[0].left.as_ref().unwrap().path[0].index, 2);
    assert!(changes.iter().any(|c| c.kind == Change::Reordered));
    let changes = diff(left, b"35=D|453=2|448=B|452=3|448=B|452=1|", &options);
    assert!(changes.iter().any(|c| c.kind == Change::Ambiguous));
}
