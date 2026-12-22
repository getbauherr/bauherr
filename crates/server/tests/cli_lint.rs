#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use bauherr_server::cli::{Finding, avoid_terms, format_findings, lint_pack};

const CONTEXT: &str = "**Bauherr**:\nA person.\n_Avoid_: Project owner, owner (bare), Operator\n";

struct Fixture {
    pack: PathBuf,
    context: PathBuf,
}

fn fixture(files: &[(&str, &str)]) -> Fixture {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let root = std::env::temp_dir().join(format!(
        "bauherr-lint-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let defaults = [
        ("rules/a.md", "# A\nSee `skills/s/SKILL.md`.\n"),
        ("skills/s/SKILL.md", "# S\n"),
    ];
    for (name, text) in defaults.iter().chain(files) {
        let path = root.join("pack").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    fs::write(root.join("CONTEXT.md"), CONTEXT).unwrap();
    Fixture {
        pack: root.join("pack"),
        context: root.join("CONTEXT.md"),
    }
}

fn messages(f: &Fixture) -> Vec<String> {
    lint_pack(&f.pack, &f.context)
        .unwrap()
        .iter()
        .map(|finding| {
            let file = finding.file.strip_prefix(&f.pack).unwrap_or(&finding.file);
            format!("{}:{}: {}", file.display(), finding.line, finding.msg)
        })
        .collect()
}

#[test]
fn a_clean_pack_has_no_findings_and_an_empty_stacks_folder_is_fine() {
    assert_eq!(
        messages(&fixture(&[("stacks/.gitkeep.md", "")])),
        Vec::<String>::new()
    );
}

#[test]
fn size_caps_cover_lines_and_bytes() {
    let big = "x\n".repeat(41);
    let fat = format!("{}\n", "y".repeat(4001));
    let f = fixture(&[("roles/big.md", &big), ("rules/fat.md", &fat)]);
    assert_eq!(
        messages(&f),
        [
            "roles/big.md:41: The role profile has 41 lines; the cap for a role profile is 40. Split it or cut it.",
            "rules/fat.md:1: The rule is 4002 bytes; the cap for a rule is 4000. Split it or cut it.",
        ]
    );
}

#[test]
fn cited_paths_find_missing_pack_paths_and_broken_links_but_not_product_paths() {
    let f = fixture(&[(
        "rules/b.md",
        "Read `rules/nope.md`, [x](../skills/gone/SKILL.md), `docs/ui.md`, `.bauherr/plan.md`, [spec](../../docs/spec.md).\n",
    )]);
    assert_eq!(
        messages(&f),
        [
            "rules/b.md:1: It cites rules/nope.md, which does not exist in the pack.",
            "rules/b.md:1: It links ../skills/gone/SKILL.md, which does not exist in the pack.",
        ]
    );
}

#[test]
fn avoid_terms_keep_only_unqualified_multi_word_terms() {
    assert_eq!(
        avoid_terms(
            "_Avoid_: Project owner, owner (bare), Operator, Depends on, Screen state (x, y)\n"
        )
        .unwrap(),
        ["Project owner", "Depends on"]
    );
    let f = fixture(&[(
        "rules/b.md",
        "Ask the project  owner. The owner of a lane. An operator.\n",
    )]);
    assert_eq!(
        messages(&f),
        [format!(
            "rules/b.md:1: It uses \"Project owner\", which {} lists under Avoid.",
            f.context.display()
        )]
    );
}

#[test]
fn a_missing_glossary_is_a_finding() {
    let f = fixture(&[]);
    fs::remove_file(&f.context).unwrap();
    assert_eq!(
        messages(&f),
        [format!(
            "{}:1: The glossary was not found, so its Avoid terms were not checked.",
            f.context.display()
        )]
    );
}

#[test]
fn stack_names_are_found_in_the_core_and_allowed_under_stacks() {
    let f = fixture(&[
        (
            "roles/x.md",
            "Write TypeScript or Next.js, not JavaScripty things.\n",
        ),
        ("stacks/laravel/rules/l.md", "Use PHP and Laravel.\n"),
    ]);
    assert_eq!(
        messages(&f),
        [
            "roles/x.md:1: It names TypeScript; stack names belong under stacks/, not in the core pack.",
            "roles/x.md:1: It names Next.js; stack names belong under stacks/, not in the core pack.",
        ]
    );
}

#[test]
fn rust_is_not_a_stack_name_in_the_core_pack() {
    assert_eq!(
        messages(&fixture(&[("roles/x.md", "Run cargo test for Rust.\n")])),
        Vec::<String>::new()
    );
}

#[test]
fn findings_print_as_file_line_sentence() {
    let finding = Finding {
        file: Path::new("pack/a.md").into(),
        line: 3,
        msg: "Bad.".into(),
    };
    assert_eq!(format_findings(&[finding]), "pack/a.md:3: Bad.");
}

#[test]
fn the_real_pack_lints_clean() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let findings = lint_pack(&root.join("pack"), &root.join("CONTEXT.md")).unwrap();
    assert_eq!(format_findings(&findings), "");
}
