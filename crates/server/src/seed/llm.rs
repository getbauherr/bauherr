//! The scripted models of an end-to-end build, told apart by what each prompt says.

use std::collections::HashSet;
use std::sync::Mutex;

use async_trait::async_trait;
use serde_json::{Value, json};

use crate::state::{ChatRole, ChatTurn, Llm, LlmError, Tier};

const REFINE: &str = "You are the factory, refining one ticket Brief";
const STEER: &str = "You are the factory, talking to the Bauherr";
const DRAFT: &str = "The draft now";
const FACTS: &str = "Ticket facts:\n";

/// The model of the end-to-end tests: opens with one proposal that cites the first far-off ticket, then
/// answers with a second one it counts as agreed.
pub struct FakeRetroModel;

fn retro(turns: &[ChatTurn]) -> Option<String> {
    let first = &turns.first()?.content;
    let context: Value = serde_json::from_str(&first[first.find('\n')? + 1..]).ok()?;
    context.get("opening")?;
    if turns.len() > 1 {
        let said: String = turns.last()?.content.chars().take(80).collect();
        return Some(
            json!({
                "message": format!("Understood: {said}. Here is a second point for the workspace."),
                "proposals": [{
                    "id": "p2", "level": "workspace",
                    "title": "Should a question you already answered not be asked again?",
                    "cause": "Questions to you went up.", "evidence": [], "confidence": "medium",
                    "change": {
                        "section": "All stages", "remove": null,
                        "add": "- A question the owner answered is not asked again."
                    }
                }],
                "agreed": ["p2"]
            })
            .to_string(),
        );
    }
    let off = context["opening"]["tickets"].get(0);
    let title = off
        .and_then(|ticket| ticket["title"].as_str())
        .unwrap_or("One ticket");
    let evidence: Vec<Value> = off
        .map(|ticket| ticket["recordId"].clone())
        .into_iter()
        .collect();
    Some(
        json!({
            "message": format!("{title} stands out. What went well from your side, and what did not?"),
            "proposals": [{
                "id": "p1", "level": "product",
                "title": "Should a change that is sent back twice get a mockup before Build?",
                "cause": "The far-off ticket was built without a mockup and came back several times.",
                "evidence": evidence, "confidence": "high",
                "change": {
                    "section": "Brief", "remove": null,
                    "add": "- A change a user sees gets a mockup before Build."
                }
            }],
            "agreed": []
        })
        .to_string(),
    )
}

#[async_trait]
impl Llm for FakeRetroModel {
    async fn complete(
        &self,
        _workspace_id: i64,
        _tier: Tier,
        _system: &str,
        turns: &[ChatTurn],
    ) -> Result<String, LlmError> {
        retro(turns)
            .ok_or_else(|| LlmError::ModelUnavailable("The fake model has no opening.".to_owned()))
    }
}

fn steer(system: &str, said: &str) -> Value {
    if said.trim().ends_with('?') {
        return json!({ "say": "Because the first answer was a draft.", "tool": "answer" });
    }
    let options = system
        .split_once("\"options\":[")
        .and_then(|(_, rest)| rest.split_once(']'))
        .map_or("", |(inside, _)| inside);
    let said_lower = said.to_lowercase();
    let option = options
        .split('"')
        .skip(1)
        .step_by(2)
        .find(|option| !option.is_empty() && said_lower.contains(option));
    match option {
        Some(option) => json!({ "say": "Understood.", "tool": option }),
        None => json!({ "say": "I pass that on.", "tool": "comment_to_agent", "note": said }),
    }
}

fn request(system: &str, turns: &[ChatTurn]) -> Value {
    const TITLE: &str = "Excel export of the full balance stops for large municipalities";
    const SUMMARY: &str = "The export of the CO2 balance stops for big cities.";
    let first_round = system
        .split_once("\"rounds\":")
        .is_none_or(|(_, rest)| rest.starts_with("0,") || rest.starts_with("0}"));
    let said = turns
        .iter()
        .filter(|turn| turn.role == ChatRole::User)
        .map(|turn| turn.content.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let lower = said.to_lowercase();
    let broken = ["break", "broken", "stops"]
        .iter()
        .any(|word| lower.contains(word));
    if said.trim_end().ends_with('?') && !broken {
        return json!({
            "reply": "Exports run nightly.", "type": "question", "title": "When do exports run?",
            "fields": { "question": said }, "answer": "Exports run nightly."
        });
    }
    let question = |field: &str, text: &str, options: &[&str], suggested: &str| json!({ "field": field, "text": text, "options": options, "suggested": suggested });
    if first_round {
        return json!({
            "reply": "That sounds like something that is broken. Three questions so the team can reproduce it:",
            "type": "bug",
            "confirm": "That sounds like something that is broken. Right?",
            "title": TITLE,
            "summary": SUMMARY,
            "fields": { "happened": "The export spinner runs, then nothing.", "where": "CO2 balance, Export" },
            "questions": [
                question("expected", "What did you expect?", &["The file downloads", "A message", "Other"], "The file downloads"),
                question("steps", "Does it work for a small municipality?", &["Yes", "No", "Not tried"], "Not tried"),
                question("frequency", "Every time, or sometimes?", &["Every time", "Sometimes"], "Every time"),
            ]
        });
    }
    json!({
        "reply": "Thank you. The card is complete: send it when you are ready.",
        "type": "bug",
        "title": TITLE,
        "summary": SUMMARY,
        "fields": {
            "expected": "The file downloads",
            "steps": "Open the CO2 balance, press Export for a big city",
            "frequency": "Every time"
        },
        "questions": []
    })
}

fn next_question() -> Value {
    json!({
        "ref": "risk",
        "why": "Risk calls this a two-way door, so a setting is optional.",
        "question": "Ship to everyone at once, or behind a setting?",
        "options": [
            { "label": "Ship at once", "detail": "Revert the commit if something is wrong." },
            { "label": "Behind a setting", "detail": "An extra switch to build and later remove." }
        ],
        "recommended": 1
    })
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn open_decisions(facts: &Value) -> bool {
    list(&facts["decisions"])
        .iter()
        .any(|d| d["answer"].is_null())
}

fn pin_reply(facts: &Value) -> Value {
    let open = open_decisions(facts);
    let mut patch = json!({ "criteria": { "add": [{
        "text": "The progress page names the address.",
        "verify": { "kind": "screenshot", "how": "Screenshot" }
    }] } });
    if let Some(mockup) = facts["brief"]["mockup"].as_str() {
        let line = "<p id=\"address\">Link goes to you@example.com</p></body>";
        patch["mockup"] = json!(mockup.replacen("</body>", line, 1));
    }
    let mut reply = json!({
        "reply": "Updated the mockup: a line under the progress bar names the address.",
        "status": if open { "ask" } else { "done" },
        "topics": [], "refs": ["mockups"], "patch": patch
    });
    if open {
        reply["next"] = next_question();
    }
    reply
}

fn answer_reply(facts: &Value, said: &str) -> Value {
    let answered = list(&facts["decisions"])
        .iter()
        .filter(|d| !d["answer"].is_null())
        .count();
    let done = answered >= 3;
    let last = list(&facts["brief"]["criteria"]).last();
    let patch = match (answered, last) {
        (1, Some(last)) => {
            let text = last["text"].as_str().unwrap_or_default();
            let text = text.strip_suffix('.').unwrap_or(text);
            json!({ "criteria": {
                "change": [{ "id": last["id"], "text": format!("{text}, and the page says where it is stored.") }],
                "add": [{ "text": "A failed export tells the owner why.",
                          "verify": { "kind": "manual", "how": "Try a bad file" } }]
            } })
        }
        (2, _) => json!({ "outOfScope": { "add": ["Anything the owner did not ask for."] } }),
        _ => {
            let remove: &[u8] = if list(&facts["brief"]["plan"]).len() > 1 {
                &[1]
            } else {
                &[]
            };
            json!({ "plan": { "remove": remove } })
        }
    };
    let topics: &[&str] = if done { &[] } else { &["scope", "rollout"] };
    let mut reply = json!({
        "reply": format!("Noted: {said}. Adjusted the Brief to match."),
        "status": if done { "done" } else { "ask" },
        "topics": topics, "refs": [], "patch": patch
    });
    if !done {
        reply["next"] = next_question();
    }
    reply
}

/// The answer of a refine turn, or the model's refusal the last message asks for.
fn refine(system: &str, said: &str, failed: &Mutex<HashSet<String>>) -> Result<Value, LlmError> {
    if said.contains("NOT_CONNECTED") {
        return Err(LlmError::ModelNotConnected(
            "The model gateway is not set up.".to_owned(),
        ));
    }
    if said.contains("FAIL_ONCE")
        && failed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(said.to_owned())
    {
        return Err(LlmError::ModelUnavailable(
            "The fake model is broken.".to_owned(),
        ));
    }
    let facts: Value = system
        .split_once(FACTS)
        .and_then(|(_, json)| serde_json::from_str(json).ok())
        .unwrap_or_default();
    let grill = list(&facts["decisions"]).iter().any(|d| {
        d["question"]
            .as_str()
            .is_some_and(|q| q.starts_with("Where should the export file live"))
    });
    if !grill {
        return Ok(json!({
            "reply": "Noted. Nothing else to ask.", "status": "done", "topics": [], "refs": [], "patch": {}
        }));
    }
    if said.starts_with("Comment on mockup pin") {
        return Ok(pin_reply(&facts));
    }
    let answer = said
        .strip_prefix("My answer to question ")
        .and_then(|rest| rest.split_once(": "))
        .map_or(said, |(_, answer)| answer);
    Ok(answer_reply(&facts, answer))
}

/// Every model of the end-to-end build behind the one `Llm` seam.
#[derive(Default)]
pub struct FakeLlm {
    failed: Mutex<HashSet<String>>,
}

#[async_trait]
impl Llm for FakeLlm {
    async fn complete(
        &self,
        _workspace_id: i64,
        _tier: Tier,
        system: &str,
        turns: &[ChatTurn],
    ) -> Result<String, LlmError> {
        let said = turns.last().map_or("", |turn| turn.content.as_str());
        if system.starts_with(REFINE) {
            return Ok(refine(system, said, &self.failed)?.to_string());
        }
        if system.starts_with(STEER) {
            return Ok(steer(system, said).to_string());
        }
        if system.contains(DRAFT) {
            return Ok(request(system, turns).to_string());
        }
        retro(turns).ok_or_else(|| {
            LlmError::ModelNotConnected("The model gateway is not set up.".to_owned())
        })
    }
}
