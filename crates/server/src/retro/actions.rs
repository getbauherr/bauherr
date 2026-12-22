//! What the Retro's actions answer with, and the start action, which reads its form as text.

use bauherr_core::retro::schema::{Decision, Outcome};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::converse::{StartInput, start_retro};
use super::range::{RangeParams, range_from_params};
use super::{Result, Who};
use crate::error::ApiError;
use crate::state::AppState;

/// HTTP 200 for ok (`{}`) and for a refusal the owner reads (`{error}`).
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, TS)]
pub struct ActionResult {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
}

/// The outcome after a change, or the refusal.
#[derive(Debug, Default, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct OutcomeResult {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(type = "import(\"../types/shared\").Outcome", optional)]
    pub outcome: Option<Outcome>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
}

/// The Retro that was started; neither field when the form did not name a range.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct StartRetroResult {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
}

/// `POST /api/retros`: the fields of the start form, every one as text.
#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct StartRetroRequest {
    pub product: String,
    pub range: String,
    pub tag: String,
    pub from: String,
    pub to: String,
    pub since: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[ts(export)]
pub struct ProposalRef {
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[ts(export)]
pub struct OutcomeDecideRequest {
    pub id: String,
    #[ts(type = "\"undecided\" | \"keep\" | \"discard\"")]
    pub value: Decision,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[ts(export)]
pub struct OutcomeEditRequest {
    pub id: String,
    pub add: String,
}

/// The answer of an action that returns nothing.
pub fn action(result: Result<()>) -> Result<ActionResult, ApiError> {
    match result {
        Ok(()) => Ok(ActionResult::default()),
        Err(error) => Ok(ActionResult {
            error: Some(error.into_action()?),
        }),
    }
}

/// The answer of an action that returns the outcome.
pub fn outcome_result(result: Result<Outcome>) -> Result<OutcomeResult, ApiError> {
    match result {
        Ok(outcome) => Ok(OutcomeResult {
            outcome: Some(outcome),
            error: None,
        }),
        Err(error) => Ok(OutcomeResult {
            outcome: None,
            error: Some(error.into_action()?),
        }),
    }
}

/// A whole number above zero, as `z.coerce.number().int().positive()` reads a form value.
fn product_of(text: &str) -> Option<i64> {
    let number: f64 = text.trim().parse().ok()?;
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::float_cmp
    )]
    let id = number as i64;
    #[allow(clippy::cast_precision_loss, clippy::float_cmp)]
    let whole = id as f64 == number;
    (number > 0.0 && whole).then_some(id)
}

/// Starts a Retro from the form. A product or range the form does not name answers neither field.
pub async fn start_retro_action(
    state: &AppState,
    who: &Who,
    request: &StartRetroRequest,
) -> Result<StartRetroResult, ApiError> {
    let choice = range_from_params(
        &RangeParams {
            range: &request.range,
            tag: &request.tag,
            from: &request.from,
            to: &request.to,
            since: &request.since,
        },
        state.clock.now(),
    );
    let (Some(product), Some(choice)) = (product_of(&request.product), choice) else {
        return Ok(StartRetroResult::default());
    };
    let input = StartInput {
        product,
        range: choice.input,
        label: choice.label,
    };
    match start_retro(state, who, &input).await {
        Ok(id) => Ok(StartRetroResult {
            id: Some(id),
            error: None,
        }),
        Err(error) => Ok(StartRetroResult {
            id: None,
            error: Some(error.into_action()?),
        }),
    }
}
