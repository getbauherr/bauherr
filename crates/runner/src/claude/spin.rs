use serde_json::Value;
use sha2::{Digest, Sha256};

pub const SPIN_LIMIT: u32 = 3;

/// Counts identical failing Bash results in a row.
#[derive(Debug, Default)]
pub struct Spin {
    last: Option<(String, i32, Vec<u8>)>,
    count: u32,
}

impl Spin {
    /// Records one finished tool call; the reason to stop when it is the third identical Bash call in a row.
    pub fn track(
        &mut self,
        tool: &str,
        command: &str,
        exit_code: i32,
        output: &Value,
    ) -> Option<String> {
        if tool != "Bash" {
            self.last = None;
            return None;
        }
        let digest = Sha256::digest(output.to_string().as_bytes());
        let key = (command.to_owned(), exit_code, digest.to_vec());
        self.count = if self.last.as_ref() == Some(&key) {
            self.count + 1
        } else {
            1
        };
        self.last = Some(key);
        (self.count >= SPIN_LIMIT).then(|| {
            let shown: String = command.chars().take(200).collect();
            format!("Spinning: `{shown}` ran {SPIN_LIMIT} times in a row with exit code {exit_code} and identical output")
        })
    }
}

pub(super) fn exit_code_in(text: &str) -> i32 {
    text.find("Exit code ")
        .map(|at| {
            text[at + "Exit code ".len()..]
                .chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
        })
        .and_then(|digits| digits.parse().ok())
        .unwrap_or(1)
}

pub(super) fn text_of(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|b| b["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}
