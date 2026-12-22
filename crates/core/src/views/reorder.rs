//! Dragging a card: the rank writes that put it after another card of its stage.

use serde::Serialize;
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct Ranked {
    pub id: i64,
    pub rank: f64,
}

#[allow(clippy::manual_midpoint)]
fn between(above: Option<f64>, below: Option<f64>) -> Option<f64> {
    match (above, below) {
        (None, None) => Some(0.0),
        (None, Some(below)) => Some(below - 1.0),
        (Some(above), None) => Some(above + 1.0),
        (Some(above), Some(below)) => {
            let middle = (above + below) / 2.0;
            (middle > above && middle < below).then_some(middle)
        }
    }
}

#[allow(clippy::float_cmp)]
fn renumber(order: &[Ranked], base: f64) -> Vec<Ranked> {
    order
        .iter()
        .zip(0_u32..)
        .map(|(card, index)| Ranked {
            id: card.id,
            rank: base + f64::from(index),
        })
        .zip(order)
        .filter(|(renumbered, old)| renumbered.rank != old.rank)
        .map(|(renumbered, _)| renumbered)
        .collect()
}

/// The ranks to write so card `id` sits after `after_id` (first when `None`): none when it already does,
/// one between its new neighbours when there is room, else the whole stage renumbered. `None` when the card or
/// its neighbour is not in the stage.
pub fn rank_changes(stage: &[Ranked], id: i64, after_id: Option<i64>) -> Option<Vec<Ranked>> {
    let moving = *stage.iter().find(|card| card.id == id)?;
    let others: Vec<Ranked> = stage.iter().filter(|card| card.id != id).copied().collect();
    let after = match after_id {
        None => None,
        Some(after_id) => Some(others.iter().position(|card| card.id == after_id)?),
    };
    let at = after.map_or(0, |index| index + 1);
    let mut order = others[..at].to_vec();
    order.push(moving);
    order.extend_from_slice(&others[at..]);
    if order
        .iter()
        .map(|card| card.id)
        .eq(stage.iter().map(|card| card.id))
    {
        return Some(Vec::new());
    }
    let above = at
        .checked_sub(1)
        .and_then(|index| others.get(index))
        .map(|card| card.rank);
    let below = others.get(at).map(|card| card.rank);
    if let Some(rank) = between(above, below) {
        return Some(vec![Ranked { id, rank }]);
    }
    let base = stage
        .iter()
        .map(|card| card.rank)
        .fold(f64::INFINITY, f64::min);
    Some(renumber(&order, base))
}
