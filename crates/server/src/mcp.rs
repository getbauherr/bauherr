//! The MCP endpoint: Streamable HTTP without sessions or streams. Every `POST /mcp` is one JSON-RPC
//! exchange, authenticated by an agent key or a personal API key in the `Authorization` header.

use std::sync::Arc;

use axum::Router;
use axum::body::to_bytes;
use axum::extract::{Request, State};
use axum::http::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, WWW_AUTHENTICATE};
use axum::http::{HeaderMap, HeaderName, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use bauherr_core::decisions::Person;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::auth::keys::{may_use, resolve_agent_key, resolve_api_key};
use crate::engine::{Engine, Unwired};
use crate::error::ApiError;
use crate::runs::tools::{
    AGENT_INSTRUCTIONS, Agent, Caller, Deps, Tool, ToolError, call_tool, tool_list,
};
use crate::state::AppState;

pub const PROTOCOL_VERSIONS: [&str; 5] = [
    "2025-11-25",
    "2025-06-18",
    "2025-03-26",
    "2024-11-05",
    "2024-10-07",
];
pub const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_BATCH: usize = 100;

const PROTOCOL_HEADER: HeaderName = HeaderName::from_static("mcp-protocol-version");
const JSON: &str = "application/json";
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

fn engine_of(state: &AppState) -> Engine {
    Engine::new(state, None, Arc::new(Unwired))
}

/// `POST /mcp`. Every other method on the path answers 405: there is no stream to open and no session to end.
pub fn routes() -> Router<AppState> {
    Router::new().route("/mcp", post(handle))
}

#[derive(Serialize)]
struct ServerInfo {
    name: &'static str,
    version: &'static str,
}

#[derive(Serialize)]
struct NoOptions {}

#[derive(Serialize)]
struct Capabilities {
    tools: NoOptions,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Initialized {
    protocol_version: &'static str,
    capabilities: Capabilities,
    server_info: ServerInfo,
    #[serde(skip_serializing_if = "Option::is_none")]
    instructions: Option<&'static str>,
}

#[derive(Serialize)]
struct Tools {
    tools: Vec<&'static Tool>,
}

#[derive(Serialize)]
struct Content<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    text: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Called<'a> {
    content: [Content<'a>; 1],
    #[serde(skip_serializing_if = "Option::is_none")]
    is_error: Option<bool>,
}

struct Call<'a> {
    id: &'a Value,
    method: &'a str,
    params: Option<&'a Map<String, Value>>,
}

enum Message<'a> {
    Request(Call<'a>),
    /// A notification or a response: nothing is answered.
    Silent,
}

fn json<T: Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "null".to_owned())
}

/// The id as the answer echoes it: a number written as a fraction or with an exponent comes back whole.
fn echoed(id: &Value) -> String {
    match (id.as_i64(), id.as_f64()) {
        (None, Some(number)) => format!("{number:.0}"),
        _ => id.to_string(),
    }
}

fn result<T: Serialize>(id: &Value, result: &T) -> String {
    format!(
        "{{\"result\":{},\"jsonrpc\":\"2.0\",\"id\":{}}}",
        json(result),
        echoed(id)
    )
}

fn error(id: &Value, code: i32, message: &str) -> String {
    format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":{},\"error\":{{\"code\":{code},\"message\":{}}}}}",
        echoed(id),
        json(&message)
    )
}

fn answer(status: StatusCode, body: String) -> Response {
    (status, [(CONTENT_TYPE, JSON)], body).into_response()
}

fn refuse(status: StatusCode, code: i32, message: &str) -> Response {
    let body = format!(
        "{{\"jsonrpc\":\"2.0\",\"error\":{{\"code\":{code},\"message\":{}}},\"id\":null}}",
        json(&message)
    );
    answer(status, body)
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(AUTHORIZATION)?.to_str().ok()?.trim();
    let rest = value
        .get(..6)
        .filter(|scheme| scheme.eq_ignore_ascii_case("bearer"))
        .and(value.get(6..))?;
    let token = rest.trim_start();
    (token.len() < rest.len() && !token.is_empty()).then_some(token)
}

async fn caller_of(state: &AppState, headers: &HeaderMap) -> sqlx::Result<Option<Caller>> {
    let Some(token) = bearer(headers) else {
        return Ok(None);
    };
    let now = state.clock.now();
    if let Some(key) = resolve_agent_key(&state.pool, token, now).await? {
        let agent = Caller::Agent(Agent {
            workspace: key.workspace_id,
            key_id: key.key_id,
        });
        return Ok(may_use(&state.pool, &key).await?.then_some(agent));
    }
    let holder = resolve_api_key(&state.pool, token, now).await?;
    Ok(holder.map(|(account, workspace_ids)| {
        Caller::Person(Person {
            id: account.id.to_string(),
            role: account.role.as_str().to_owned(),
            workspace_ids,
            name: None,
        })
    }))
}

fn header<'a>(headers: &'a HeaderMap, name: &HeaderName) -> Option<&'a str> {
    headers.get(name)?.to_str().ok()
}

fn is_json(content_type: &str) -> bool {
    let essence = content_type.split(';').next().unwrap_or_default();
    essence.trim().eq_ignore_ascii_case(JSON)
}

fn is_id(id: &Value) -> bool {
    id.is_string()
        || id
            .as_f64()
            .is_some_and(|number| number.fract() == 0.0 && number.abs() <= MAX_SAFE_INTEGER)
}

/// A result names the request it answers; an error may come without one.
fn is_response(fields: &Map<String, Value>) -> bool {
    let only = |body: &str| {
        fields
            .keys()
            .all(|key| matches!(key.as_str(), "jsonrpc" | "id") || key == body)
    };
    let id = fields.get("id");
    let result = fields.get("result").is_some_and(Value::is_object);
    let error = fields
        .get("error")
        .and_then(Value::as_object)
        .is_some_and(|error| {
            error
                .get("code")
                .is_some_and(|code| code.is_number() && is_id(code))
                && error.get("message").is_some_and(Value::is_string)
        });
    (only("result") && result && id.is_some_and(is_id))
        || (only("error") && error && id.is_none_or(is_id))
}

fn message(value: &Value) -> Option<Message<'_>> {
    let fields = value.as_object()?;
    if fields.get("jsonrpc")?.as_str()? != "2.0" {
        return None;
    }
    let Some(method) = fields.get("method") else {
        return is_response(fields).then_some(Message::Silent);
    };
    let params = match fields.get("params") {
        None => None,
        Some(Value::Object(params)) if params.get("_meta").is_none_or(Value::is_object) => {
            Some(params)
        }
        Some(_) => return None,
    };
    let known = fields
        .keys()
        .all(|key| matches!(key.as_str(), "jsonrpc" | "id" | "method" | "params"));
    let call = Call {
        id: fields.get("id").unwrap_or(&Value::Null),
        method: method.as_str()?,
        params,
    };
    match fields.get("id") {
        _ if !known => None,
        None => Some(Message::Silent),
        Some(id) => is_id(id).then_some(Message::Request(call)),
    }
}

fn is_initialize(message: &Message) -> bool {
    let Message::Request(Call {
        method: "initialize",
        params: Some(params),
        ..
    }) = message
    else {
        return false;
    };
    let client = params.get("clientInfo").and_then(Value::as_object);
    params.get("protocolVersion").is_some_and(Value::is_string)
        && params.get("capabilities").is_some_and(Value::is_object)
        && client.is_some_and(|client| {
            ["name", "version"]
                .iter()
                .all(|key| client.get(*key).is_some_and(Value::is_string))
        })
}

fn initialized(params: &Map<String, Value>, caller: &Caller) -> Initialized {
    let asked = params.get("protocolVersion").and_then(Value::as_str);
    let known = PROTOCOL_VERSIONS
        .iter()
        .find(|version| Some(**version) == asked);
    Initialized {
        protocol_version: known.unwrap_or(&PROTOCOL_VERSIONS[0]),
        capabilities: Capabilities {
            tools: NoOptions {},
        },
        server_info: ServerInfo {
            name: "bauherr",
            version: "0.1.0",
        },
        instructions: matches!(caller, Caller::Agent(_)).then_some(AGENT_INSTRUCTIONS),
    }
}

async fn call(deps: &Deps<'_>, caller: &Caller, asked: &Call<'_>) -> String {
    let none = Value::Object(Map::new());
    let params = asked.params;
    let name = params
        .and_then(|params| params.get("name"))
        .and_then(Value::as_str);
    let arguments = match params.and_then(|params| params.get("arguments")) {
        None => Some(&none),
        Some(given) => Some(given).filter(|given| given.is_object()),
    };
    let (Some(name), Some(arguments)) = (name, arguments) else {
        return error(
            asked.id,
            -32603,
            "Invalid tools/call request: give the name of a tool, and its arguments as an object.",
        );
    };
    let (text, is_error) = match call_tool(deps, caller, name, arguments).await {
        Ok(text) => (text, None),
        Err(ToolError::Refused(sentence)) => (sentence, Some(true)),
        Err(ToolError::Internal(cause)) => {
            tracing::error!(error = %cause, tool = name, "tool failed");
            ("Something went wrong.".to_owned(), Some(true))
        }
    };
    let content = [Content {
        kind: "text",
        text: &text,
    }];
    result(asked.id, &Called { content, is_error })
}

async fn respond(deps: &Deps<'_>, caller: &Caller, asked: &Call<'_>, initialize: bool) -> String {
    match (asked.method, asked.params) {
        ("initialize", Some(params)) if initialize => {
            result(asked.id, &initialized(params, caller))
        }
        ("initialize", _) => error(
            asked.id,
            -32603,
            "Invalid initialize request: give protocolVersion, capabilities and clientInfo.",
        ),
        ("ping", _) => result(asked.id, &NoOptions {}),
        ("tools/list", _) => result(
            asked.id,
            &Tools {
                tools: tool_list(caller),
            },
        ),
        ("tools/call", _) => call(deps, caller, asked).await,
        _ => error(asked.id, -32601, "Method not found"),
    }
}

async fn handle(State(state): State<AppState>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let headers = &parts.headers;
    let caller = match caller_of(&state, headers).await {
        Ok(Some(caller)) => caller,
        Ok(None) => {
            let refusal = refuse(StatusCode::UNAUTHORIZED, -32001, "unauthorized");
            return ([(WWW_AUTHENTICATE, "Bearer")], refusal).into_response();
        }
        Err(error) => return ApiError::from(error).into_response(),
    };
    let accept = header(headers, &ACCEPT).unwrap_or_default();
    if !accept.contains(JSON) || !accept.contains("text/event-stream") {
        return refuse(
            StatusCode::NOT_ACCEPTABLE,
            -32000,
            "Not Acceptable: Client must accept both application/json and text/event-stream",
        );
    }
    if !header(headers, &CONTENT_TYPE).is_some_and(is_json) {
        return refuse(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            -32000,
            "Unsupported Media Type: Content-Type must be application/json",
        );
    }
    let Ok(body) = to_bytes(body, MAX_BODY_BYTES).await else {
        let message =
            format!("Payload Too Large: Request body must not exceed {MAX_BODY_BYTES} bytes");
        return refuse(StatusCode::PAYLOAD_TOO_LARGE, -32000, &message);
    };
    let Ok(raw) = serde_json::from_slice::<Value>(&body) else {
        return refuse(StatusCode::BAD_REQUEST, -32700, "Parse error: Invalid JSON");
    };
    let batch = match &raw {
        Value::Array(batch) => batch.as_slice(),
        single => std::slice::from_ref(single),
    };
    if batch.len() > MAX_BATCH {
        let message = format!("Invalid Request: Batch must not exceed {MAX_BATCH} messages");
        return refuse(StatusCode::BAD_REQUEST, -32600, &message);
    }
    let Some(messages) = batch.iter().map(message).collect::<Option<Vec<_>>>() else {
        return refuse(
            StatusCode::BAD_REQUEST,
            -32700,
            "Parse error: Invalid JSON-RPC message",
        );
    };
    let initialize = messages.iter().any(is_initialize);
    if initialize && messages.len() > 1 {
        return refuse(
            StatusCode::BAD_REQUEST,
            -32600,
            "Invalid Request: Only one initialization request is allowed",
        );
    }
    let version = header(headers, &PROTOCOL_HEADER);
    if let Some(version) =
        version.filter(|version| !initialize && !PROTOCOL_VERSIONS.contains(version))
    {
        let message = format!(
            "Bad Request: Unsupported protocol version: {version} (supported versions: {})",
            PROTOCOL_VERSIONS.join(", ")
        );
        return refuse(StatusCode::BAD_REQUEST, -32000, &message);
    }
    let engine = engine_of(&state);
    let deps = Deps {
        state: &state,
        engine: &engine,
    };
    let mut answers = Vec::new();
    for asked in &messages {
        if let Message::Request(asked) = asked {
            answers.push(respond(&deps, &caller, asked, initialize).await);
        }
    }
    match answers.len() {
        0 => StatusCode::ACCEPTED.into_response(),
        1 => answer(StatusCode::OK, answers.remove(0)),
        _ => answer(StatusCode::OK, format!("[{}]", answers.join(","))),
    }
}
