use bauherr_core::limits::read::{Reader, Text};
use bauherr_core::limits::{NOTE_MAX, js_trim, utf16_prefix};
use serde_json::Value;

pub const ANSWER: &str = "answer";
pub const COMMENT_TO_AGENT: &str = "comment_to_agent";

const SAY_MAX: usize = 1500;

/// What the model said: words for the owner and the tool it picked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SteerReply {
    pub say: String,
    pub tool: String,
    pub note: Option<String>,
    pub criteria: Option<Vec<String>>,
}

fn plain(raw: &str) -> SteerReply {
    SteerReply {
        say: utf16_prefix(js_trim(raw), SAY_MAX).to_owned(),
        tool: ANSWER.to_owned(),
        note: None,
        criteria: None,
    }
}

fn read(value: &Value) -> Option<SteerReply> {
    let mut r = Reader::new();
    let trimmed = Text {
        trim: true,
        ..Text::ANY
    };
    let reply = (|r: &mut Reader| {
        let d = r.object(Some(value))?;
        let say = r.field(d, "say", |r, v| {
            r.optional(v, |r, v| r.text(v, trimmed.max(SAY_MAX)))
        });
        let tool = r.field(d, "tool", |r, v| r.optional(v, |r, v| r.text(v, Text::ID)));
        let note = r.field(d, "note", |r, v| {
            r.optional(v, |r, v| r.text(v, trimmed.max(NOTE_MAX)))
        });
        let criteria = r.field(d, "criteria", |r, v| {
            r.optional(v, |r, v| r.texts(v, 0, None, Text::ID))
        });
        Some(SteerReply {
            say: say?.unwrap_or_default(),
            tool: tool?.unwrap_or_else(|| ANSWER.to_owned()),
            note: note?,
            criteria: criteria?,
        })
    })(&mut r);
    r.finish(reply).ok()
}

/// The reply from the model's text: the object from the first `{` to the last `}`; anything that is no
/// valid reply is taken as a plain answer.
pub fn parse_reply(raw: &str) -> SteerReply {
    let object = raw
        .find('{')
        .zip(raw.rfind('}'))
        .filter(|(start, end)| start <= end)
        .and_then(|(start, end)| serde_json::from_str::<Value>(&raw[start..=end]).ok());
    object.as_ref().and_then(read).unwrap_or_else(|| plain(raw))
}
