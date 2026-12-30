//! Before and after pictures of a visible change, paired per screen and width.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::limits::js_trim;
use crate::limits::read::words;

pub const REQUIRED_WIDTH: i64 = 1280;

words! {
    pub enum ShotKind {
        Before = "before",
        After = "after",
    }
}

/// An uploaded picture; `sha` is the commit it was taken on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Shot {
    pub id: i64,
    pub kind: ShotKind,
    pub screen: String,
    pub width: i64,
    pub sha: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Pair {
    pub screen: String,
    pub width: i64,
    pub before: Option<Shot>,
    pub after: Option<Shot>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairProblem {
    pub screen: String,
    pub message: String,
}

/// The screen a caption names: the part before ` (`.
pub fn screen_of(caption: &str) -> &str {
    js_trim(caption.split(" (").next().unwrap_or(caption))
}

/// One pair per screen and width, the required width first, each with the latest shot of its kind.
pub fn pairs_of(screens: &[String], shots: &[Shot]) -> Vec<Pair> {
    let mut pairs = Vec::new();
    for screen in screens {
        let mine: Vec<&Shot> = shots.iter().filter(|shot| shot.screen == *screen).collect();
        let mut widths = vec![REQUIRED_WIDTH];
        for shot in &mine {
            if !widths.contains(&shot.width) {
                widths.push(shot.width);
            }
        }
        for width in widths {
            let latest = |kind| {
                mine.iter()
                    .rfind(|shot| shot.width == width && shot.kind == kind)
                    .map(|shot| (*shot).clone())
            };
            pairs.push(Pair {
                screen: screen.clone(),
                width,
                before: latest(ShotKind::Before),
                after: latest(ShotKind::After),
            });
        }
    }
    pairs
}

fn problem_of(pair: &Pair, head_sha: &str) -> Option<String> {
    let Pair {
        screen,
        width,
        before,
        after,
    } = pair;
    let name = format!("Screen \"{screen}\"");
    let how = |kind: &str| format!("attach it with kind {kind} and screen \"{screen}\"");
    match (before, after) {
        (None, None) => Some(format!(
            "{name}: attach a before and an after at {width} px, and {}.",
            how("before or after")
        )),
        (None, _) => Some(format!(
            "{name} has no before picture at width {width}: take it on the base, and {}.",
            how("before")
        )),
        (_, None) => Some(format!(
            "{name} has no after picture at width {width}: take it on the head, and {}.",
            how("after")
        )),
        (_, Some(after)) if after.sha != head_sha => Some(format!(
            "{name}: the after picture at width {width} is not of the pull request head: take it again on the head."
        )),
        _ => None,
    }
}

pub fn pair_problems(pairs: &[Pair], head_sha: &str) -> Vec<PairProblem> {
    let problem = |pair: &Pair| {
        Some(PairProblem {
            screen: pair.screen.clone(),
            message: problem_of(pair, head_sha)?,
        })
    };
    pairs.iter().filter_map(problem).collect()
}
