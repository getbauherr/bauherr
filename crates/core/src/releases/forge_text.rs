//! The release notes as the markdown body of a forge release.

use super::notes::{Kind, NoteItem};

const SECTIONS: [(Kind, &str); 2] = [
    (Kind::New, "## ✨ New and improved"),
    (Kind::Fixed, "## 🔧 Fixed"),
];

fn line(entry: &NoteItem, inert: &dyn Fn(&str) -> String) -> String {
    let area = format!("{} {}", entry.area.emoji(), entry.area.name());
    let text = inert(&entry.text);
    match &entry.title {
        None => format!("- ({area}): {text}"),
        Some(title) => format!("- **{}** ({area}): {text}", inert(title)),
    }
}

fn internal_note(internal: usize) -> String {
    match internal {
        0 => String::new(),
        1 => "; 1 internal change not listed".to_owned(),
        n => format!("; {n} internal changes not listed"),
    }
}

/// The sentence for a release with nothing users see.
pub fn nothing_visible(internal: usize) -> String {
    format!(
        "Nothing visible to users in this version{}.",
        internal_note(internal)
    )
}

/// The body of the forge release. `inert` defuses mentions, closing keywords, links and HTML
/// (`inertBlock` of the request texts); `link` leads to the notes in Bauherr.
pub fn forge_text(
    items: &[NoteItem],
    internal: usize,
    link: &str,
    inert: &dyn Fn(&str) -> String,
) -> String {
    let sections: Vec<String> = SECTIONS
        .iter()
        .filter_map(|(kind, heading)| {
            let mine: Vec<String> = items
                .iter()
                .filter(|entry| !entry.removed && entry.kind == *kind)
                .map(|entry| line(entry, inert))
                .collect();
            (!mine.is_empty()).then(|| format!("{heading}\n\n{}", mine.join("\n")))
        })
        .collect();
    let mut body = if sections.is_empty() {
        vec![nothing_visible(internal)]
    } else {
        sections
    };
    body.push(format!("[Read the full release notes in Bauherr]({link})"));
    body.join("\n\n")
}
