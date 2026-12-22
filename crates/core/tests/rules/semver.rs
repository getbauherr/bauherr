use bauherr_core::readiness::{
    highest_version, is_release, is_version, releases_only, sort_versions, version_input_of,
};
use serde_json::{Value, json};

use crate::support::{same, strings, to_json, vectors};

fn section(name: &str) -> Vec<Value> {
    vectors("semver")
        .into_iter()
        .find_map(|group| group.get(name).and_then(|rows| rows.as_array().cloned()))
        .unwrap()
}

#[test]
fn tells_versions_and_releases_from_other_names_like_the_typescript() {
    for row in section("names") {
        let name = row["name"].as_str().unwrap();
        assert_eq!(
            is_version(name),
            row["version"].as_bool().unwrap(),
            "{name}"
        );
        assert_eq!(
            is_release(name),
            row["release"].as_bool().unwrap(),
            "{name}"
        );
    }
}

#[test]
fn sorts_versions_newest_first_like_the_typescript() {
    for row in section("lists") {
        let list = strings(&row["list"]);
        assert_eq!(to_json(&sort_versions(&list)), row["sorted"], "{row}");
        assert_eq!(to_json(&highest_version(&list)), row["highest"], "{row}");
    }
}

#[test]
fn ranks_a_pre_release_below_its_final_version_and_ignores_names_that_are_no_version() {
    let found = |names: &[&str]| {
        highest_version(
            &names
                .iter()
                .map(|name| (*name).to_owned())
                .collect::<Vec<_>>(),
        )
    };
    assert_eq!(
        found(&["v0.3.0-rc.1", "v0.3.0", "v0.2.9", "latest"]).as_deref(),
        Some("v0.3.0")
    );
    assert_eq!(found(&["v0.10.0", "v0.9.0"]).as_deref(), Some("v0.10.0"));
    assert_eq!(found(&["latest"]), None);
    let releases = releases_only(&strings(&json!([
        "v1.0.0",
        "v1.0.0-rc.1",
        "nope",
        "2.0.0+b"
    ])));
    assert_eq!(releases, ["v1.0.0", "2.0.0+b"]);
}

#[test]
fn counts_only_whole_input_names_as_a_version() {
    for row in section("inputs") {
        let found = version_input_of(&strings(&row["list"]));
        same(&to_json(&found), &row["out"], &row);
    }
}

#[test]
fn orders_pre_releases_that_differ_in_zero_padding_and_case_without_panicking() {
    let names = |tags: &[&str]| strings(&json!(tags));
    assert_eq!(
        sort_versions(&names(&["v1.0.0-01a", "v1.0.0-1A"])),
        names(&["v1.0.0-1A", "v1.0.0-01a"])
    );
    let tags = [
        "1A", "01a", "1a", "01A", "001a", "1Ab", "01ab", "a1A", "a01a", "A1a",
    ];
    let many: Vec<String> = (0..80)
        .map(|at| format!("v1.0.0-{}", tags[(at * 7) % tags.len()]))
        .collect();
    assert_eq!(sort_versions(&many).len(), 80);
}
