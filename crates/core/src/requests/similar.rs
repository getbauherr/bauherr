use std::collections::BTreeSet;

use super::draft::Similar;

const STOP: [&str; 12] = [
    "that", "this", "with", "from", "have", "does", "what", "when", "they", "them", "there", "the",
];

fn words(text: &str) -> BTreeSet<String> {
    text.to_lowercase()
        .split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit() || "äöüß".contains(c)))
        .filter(|word| word.chars().count() >= 3 && !STOP.contains(word))
        .map(str::to_owned)
        .collect()
}

/// An open issue of the product that can be offered as the same request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimilarItem {
    pub number: i64,
    pub title: String,
    pub url: Option<String>,
}

/// The open issue whose title shares at least three words with the text and at least 60 % of its own words; the
/// best share wins, the first of equals.
pub fn similar_open(text: &str, open: &[SimilarItem]) -> Option<Similar> {
    let mine = words(text);
    let mut best: Option<(usize, usize, &SimilarItem)> = None;
    for item in open {
        let theirs = words(&item.title);
        let shared = theirs.intersection(&mine).count();
        if shared < 3 || shared * 5 < theirs.len() * 3 {
            continue;
        }
        let better = best.is_none_or(|(top, size, _)| shared * size > top * theirs.len());
        if better {
            best = Some((shared, theirs.len(), item));
        }
    }
    best.map(|(_, _, item)| Similar {
        number: item.number,
        title: item.title.clone(),
        url: item.url.clone().unwrap_or_default(),
    })
}
