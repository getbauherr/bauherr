mod issue;
mod pull;
mod repo;

pub use issue::{WireComment, WireIssue, WireReview};
pub use pull::WirePull;
pub use repo::*;

use serde::{Deserialize, Deserializer};

pub(super) fn nn<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

const UNRESERVED: &[u8] = b"-_.!~*'()";
const HEX: &[u8; 16] = b"0123456789ABCDEF";

pub fn enc(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || UNRESERVED.contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push('%');
            out.push(char::from(HEX[usize::from(byte >> 4)]));
            out.push(char::from(HEX[usize::from(byte & 15)]));
        }
    }
    out
}

pub fn encode_path(path: &str) -> String {
    path.split('/').map(enc).collect::<Vec<_>>().join("/")
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct User {
    #[serde(deserialize_with = "nn")]
    pub login: String,
    #[serde(rename = "type")]
    #[serde(deserialize_with = "nn")]
    pub kind: String,
}

#[derive(Deserialize)]
#[serde(untagged)]
pub enum Label {
    Text(String),
    Named {
        #[serde(default, deserialize_with = "nn")]
        name: String,
    },
}

pub(super) fn label_names(labels: Vec<Label>) -> Vec<String> {
    labels
        .into_iter()
        .map(|l| match l {
            Label::Text(name) | Label::Named { name } => name,
        })
        .collect()
}

pub(super) fn logins(users: Vec<User>) -> Vec<String> {
    users.into_iter().map(|u| u.login).collect()
}

pub(super) fn trusted(association: &str) -> bool {
    matches!(association, "OWNER" | "MEMBER" | "COLLABORATOR")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enc_matches_encode_uri_component() {
        assert_eq!(enc("a b/c#d?é~*'()!-_."), "a%20b%2Fc%23d%3F%C3%A9~*'()!-_.");
        assert_eq!(encode_path("dir x/a#b.md"), "dir%20x/a%23b.md");
        assert_eq!(encode_path("bauherr/9-epic"), "bauherr/9-epic");
    }
}
