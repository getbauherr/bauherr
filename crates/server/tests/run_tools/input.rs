use bauherr_server::runs::tools::{Agent, Caller, Deps, call_tool};
use serde::Deserialize;
use serde_json::Value;
use sqlx::PgPool;

use crate::mcp_support::{Mcp, call};

#[derive(Deserialize)]
struct Refused {
    tool: String,
    input: Value,
    text: String,
}

fn long(text: &str) -> String {
    match text.rsplit_once("x*") {
        Some((head, count)) if count.parse::<usize>().is_ok() => {
            format!("{head}{}", "x".repeat(count.parse().unwrap()))
        }
        _ => text.to_owned(),
    }
}

fn expanded(value: Value) -> Value {
    match value {
        Value::String(text) => Value::String(long(&text)),
        Value::Array(items) => items.into_iter().map(expanded).collect(),
        Value::Object(fields) => fields
            .into_iter()
            .map(|(key, value)| (long(&key), expanded(value)))
            .collect(),
        other => other,
    }
}

/// `refused_input.json` holds what the zod schemas of the TypeScript tools answered, recorded with bun; a
/// text or a key written `x*N` stands for N letters.
#[sqlx::test]
async fn arguments_that_do_not_fit_are_refused_in_the_words_of_the_typescript_schemas(
    pool: PgPool,
) {
    let mcp = Mcp::new(pool).await;
    let cases: Vec<Refused> = serde_json::from_str(include_str!("refused_input.json")).unwrap();
    assert_eq!(cases.len(), 195);
    let deps = Deps {
        state: &mcp.app().state,
        engine: &mcp.rig.engine,
    };
    let agent = Caller::Agent(Agent {
        workspace: mcp.world().workspace,
        key_id: 1,
    });

    for case in cases {
        let label = format!("{} {}", case.tool, case.input);
        let input = expanded(case.input);
        let answer = if input.is_object() {
            let key = if case.tool == "decide" {
                &mcp.owner
            } else {
                &mcp.agent
            };
            call(mcp.app(), key, &case.tool, input).await.unwrap_err()
        } else {
            let refused = call_tool(&deps, &agent, &case.tool, &input).await;
            refused.unwrap_err().to_string()
        };
        assert_eq!(answer, case.text, "{label}");
    }
}
