use std::collections::HashMap;
use std::sync::Mutex;

use chrono::{DateTime, TimeDelta, Utc};

pub const ALERTS_PER_MINUTE: u32 = 30;
const WINDOW: TimeDelta = TimeDelta::seconds(60);

/// A fixed window of a minute per Product, in memory, charged per alert.
#[derive(Debug, Default)]
pub struct AlertLimits {
    windows: Mutex<HashMap<i64, (u32, DateTime<Utc>)>>,
}

impl AlertLimits {
    /// Charges `count` alerts to the Product's window; false when the window is over its 30.
    pub fn allow(&self, product: i64, now: DateTime<Utc>, count: u32) -> bool {
        let Ok(mut windows) = self.windows.lock() else {
            return false;
        };
        match windows.get_mut(&product) {
            Some((used, reset)) if now < *reset => {
                *used = used.saturating_add(count);
                *used <= ALERTS_PER_MINUTE
            }
            _ => {
                windows.insert(product, (count, now + WINDOW));
                count <= ALERTS_PER_MINUTE
            }
        }
    }
}
