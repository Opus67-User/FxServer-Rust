use super::*;

fn resource(name: &str, version: Option<&str>) -> Resource {
    Resource {
        name: name.to_owned(),
        aliases: Vec::new(),
        version: version.map(str::to_owned),
    }
}

#[test]
fn malformed_entries_are_skipped_or_kept_without_a_range() {
    for text in [
        "",
        "not json",
        "<html>502 Bad Gateway</html>",
        "{\"advisories\": [",
        "{}",
        "{\"advisories\": 1}",
        "1",
    ] {
        assert!(Advisories::parse(text).is_err(), "{text}");
    }
    assert!(
        Advisories::parse("{\"advisories\": null}")
            .unwrap()
            .list
            .is_empty()
    );
    let result = Advisories::parse(
        r#"{"advisories":[1, null, {}, {"resource_name": "   "}, {"resource_name": "has space"},
        {"resource_name": "^1colored"},
        {"resource_name": "missing"},
        {"resource_name": "blank", "affected_versions": "  "},
        {"resource_name": "empty", "affected_versions": ["", " "]},
        {"resource_name": "typed", "affected_versions": {"a": 1}},
        {"resource_name": "banana", "affected_versions": ">=banana"},
        {"resource_name": "array", "affected_versions": ["1.0.0", ">=2.0.0 <2.1.0"]},
        {"resource_name": "link", "affected_versions": "1", "link": "javascript:alert(1)", "severity": 5}
        ]}"#,
    )
    .unwrap();
    let usable: Vec<_> = result
        .list
        .iter()
        .filter(|advisory| advisory.range.is_some())
        .map(|advisory| advisory.resource.as_str())
        .collect();
    assert_eq!(result.list.len(), 7);
    assert_eq!(usable, ["array", "link"]);
    assert_eq!(result.list[5].affected_versions, "1.0.0 || >=2.0.0 <2.1.0");
    assert!(result.list[6].link.is_empty());
    assert_eq!(result.list[6].severity, Severity::Unknown);
    for advisory in &result.list[..5] {
        let name = resource(&advisory.resource, Some("1.0.0"));
        let found = result.matches(&name);
        assert_eq!(found[0].reason, Reason::InvalidRange);
        assert!(block(&found, i64::MAX).is_none());
    }
}

#[test]
fn matches_names_aliases_and_archive_folders() {
    let list = Advisories::parse(
        r#"[{"resource_name":" Radar ","affected_versions":"<1.3.2","severity":"critical"},
            {"resource_name":"radar","affected_versions":"1.3.2","severity":"low"}]"#,
    )
    .unwrap();
    for name in [
        "radar",
        "RADAR",
        "radar-main",
        "radar-master",
        "radar-v1.3.1",
    ] {
        assert_eq!(list.matches(&resource(name, Some("1.3.1"))).len(), 1);
    }
    for name in ["radar-dev", "radar2", "radar-2", "my_radar", ""] {
        assert!(list.matches(&resource(name, Some("1.3.1"))).is_empty());
    }
    let renamed = Resource {
        aliases: vec![" radar ".to_owned()],
        ..resource("other", Some("1.3.1"))
    };
    assert_eq!(list.matches(&renamed).len(), 1);
    let unversioned = resource("radar", None);
    let found = list.matches(&unversioned);
    assert_eq!(
        found
            .iter()
            .map(|found| (found.advisory.severity, found.reason))
            .collect::<Vec<_>>(),
        [
            (Severity::Critical, Reason::VersionMissing),
            (Severity::Low, Reason::VersionMissing)
        ]
    );
}

#[test]
fn affected_resources_are_blocked_after_the_delay() {
    let created = timestamp("2026-10-28T13:41:32Z").unwrap();
    let list = Advisories::parse(
        r#"[{"resource_name":"critical","affected_versions":"<2","severity":"critical","created_at":"2026-10-28T13:41:32Z"},
            {"resource_name":"high","affected_versions":"<2","severity":"high","created_at":"2026-10-28T13:41:32Z"},
            {"resource_name":"medium","affected_versions":"<2","severity":"medium","created_at":"2026-10-28T13:41:32Z"},
            {"resource_name":"fixed","affected_versions":"<2","severity":"critical","block_at":"2027-01-01T00:00:00Z"},
            {"resource_name":"undated","affected_versions":"<2","severity":"critical","created_at":"soon"}]"#,
    )
    .unwrap();
    let state = |name: &str, version, now| {
        let resource = resource(name, version);
        block(&list.matches(&resource), now).map(|block| block.active)
    };
    let version = Some("1.0");
    assert_eq!(
        state("critical", version, created + 7 * DAY - 1),
        Some(false)
    );
    assert_eq!(state("critical", version, created + 7 * DAY), Some(true));
    assert_eq!(state("critical", Some("2.0"), i64::MAX), None);
    assert_eq!(state("critical", None, i64::MAX), None);
    assert_eq!(state("high", version, created + 30 * DAY - 1), Some(false));
    assert_eq!(state("high", version, created + 30 * DAY), Some(true));
    assert_eq!(state("medium", version, i64::MAX), None);
    assert_eq!(state("fixed", version, created), Some(false));
    assert_eq!(
        state("fixed", version, timestamp("2027-01-01").unwrap()),
        Some(true)
    );
    assert_eq!(state("undated", version, i64::MAX), None);
    assert_eq!(days_until(created + 7 * DAY, created + 1), 7);
    assert_eq!(days_until(created, created + 100), 0);
    assert_eq!(days_until(i64::MAX, i64::MIN), 213_503_982_334_602);
}

#[test]
fn timestamps_accept_the_same_formats_as_the_original() {
    const TIME: i64 = 1_793_194_892;
    for text in [
        "2026-10-28T13:41:32Z",
        "2026-10-28T13:41:32.315255Z",
        "2026-10-28t13:41:32z",
        "  2026-10-28 13:41:32 ",
        "2026-10-28T15:41:32+02:00",
        "2026-10-28T15:41:32+0200",
        "2026-10-28T15:41:32+02",
        "2026-10-28T08:11:32-05:30",
    ] {
        assert_eq!(timestamp(text), Some(TIME), "{text}");
    }
    for (text, time) in [
        ("2026-10-28T13:41Z", TIME - 32),
        ("1970-01-01", 0),
        ("2000-03-01T00:00:00Z", 951_868_800),
        ("2024-02-29T00:00:00Z", 1_709_164_800),
        ("9999-12-31T23:59:59Z", 253_402_300_799),
        ("1970-01-01T00:00:00+23:59", -86_340),
    ] {
        assert_eq!(timestamp(text), Some(time), "{text}");
    }
    for text in [
        "",
        "yesterday",
        "2026-13-01",
        "2026-02-29",
        "2100-02-29",
        "2026-04-31",
        "2026-10-28T24:00:00Z",
        "2026-10-28T13:41:32X",
        "2026-10-28T13:41:32.",
        "2026-10-28T13",
        "2026-10-28T13:41:32Z trailing",
        "1969-12-31",
        "10000-01-01",
        "1793194892",
    ] {
        assert_eq!(timestamp(text), None, "{text}");
    }
    assert_eq!(format_timestamp(TIME), "2026-10-28 13:41 UTC");
    assert_eq!(format_timestamp(-86_340), "1969-12-31 00:01 UTC");
    assert_eq!(format_timestamp(253_402_300_799), "9999-12-31 23:59 UTC");
    assert!(format_timestamp(253_402_300_800).starts_with("unix time"));
    assert!(format_timestamp(i64::MIN).starts_with("unix time"));
}

#[test]
fn text_from_the_list_cannot_control_the_console() {
    for (input, limit, expected) in [
        ("  hello \n\t world  ", 100, "hello world"),
        ("^1red^7 text", 100, "red text"),
        ("\x1b[2Jcleared", 100, "[2Jcleared"),
        ("a\x7fb", 100, "a b"),
        ("a\u{9b}b", 100, "ab"),
        ("^^11red", 100, "red"),
        ("x^^22y", 100, "xy"),
        ("^\u{85}1", 100, ""),
        ("^^", 100, "^^"),
        ("^ 1", 100, "^ 1"),
        ("abcdefghij", 5, "abcde..."),
        ("ab\u{e9}", 3, "ab..."),
    ] {
        assert_eq!(sanitize(input, limit), expected, "{input:?}");
    }
}
