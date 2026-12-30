use std::collections::BTreeMap;

/// The raw strings of a form body: every field a list, as docs/api.md 1.3 sends them.
#[derive(Debug, Clone, Default)]
pub struct Form(BTreeMap<String, Vec<String>>);

impl Form {
    #[must_use]
    pub fn new(values: BTreeMap<String, Vec<String>>) -> Self {
        Self(values)
    }

    #[must_use]
    pub fn with(mut self, key: &str, value: &str) -> Self {
        self.0
            .entry(key.to_owned())
            .or_default()
            .push(value.to_owned());
        self
    }

    /// The first value, or an empty string.
    #[must_use]
    pub fn text(&self, key: &str) -> &str {
        self.0
            .get(key)
            .and_then(|values| values.first())
            .map_or("", String::as_str)
    }

    #[must_use]
    pub fn all(&self, key: &str) -> &[String] {
        self.0.get(key).map_or(&[], Vec::as_slice)
    }

    /// A checked checkbox sends `on`.
    #[must_use]
    pub fn checked(&self, key: &str) -> bool {
        self.text(key) == "on"
    }
}
