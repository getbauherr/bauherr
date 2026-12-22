use std::collections::{BTreeMap, HashMap};

use bauherr_core::runs::cost as rules;

use crate::gateway::cost_store::{Attribution, CostRun, Measured, ModelMeasure, RunLink};
use crate::gateway::usage::GatewayRequest;

pub(super) struct RunRules;

fn runs_of(runs: &[CostRun]) -> Vec<rules::CostRun> {
    runs.iter()
        .map(|run| rules::CostRun {
            id: run.id,
            link: match &run.link {
                RunLink::Session(session) => rules::RunLink::Session(session.clone()),
                RunLink::Run => rules::RunLink::Run,
            },
            claimed_at: run.claimed_at,
            ended_at: run.ended_at,
        })
        .collect()
}

fn requests_of(requests: &[GatewayRequest]) -> Vec<rules::GatewayRequest> {
    requests
        .iter()
        .map(|request| rules::GatewayRequest {
            at: request.at,
            cost: request.cost,
            input_tokens: request.input_tokens,
            output_tokens: request.output_tokens,
            session: request.session.clone(),
            run: request.run.clone(),
            model: request.model.clone(),
            failed: request.failed,
        })
        .collect()
}

fn measured_of(measured: rules::Measured) -> Measured {
    Measured {
        cost_usd: measured.cost_usd,
        input_tokens: measured.input_tokens,
        output_tokens: measured.output_tokens,
        models: measured
            .models
            .into_iter()
            .map(|row| ModelMeasure {
                model: row.model,
                connection: row.connection,
                requests: row.requests,
                failed: row.failed,
                cost_usd: row.cost_usd,
                input_tokens: row.input_tokens,
                output_tokens: row.output_tokens,
            })
            .collect(),
    }
}

impl Attribution for RunRules {
    fn attribute(&self, runs: &[CostRun], requests: &[GatewayRequest]) -> HashMap<i64, Measured> {
        rules::attribute(&runs_of(runs), &requests_of(requests))
            .into_iter()
            .map(|(run, measured)| (run, measured_of(measured)))
            .collect()
    }

    fn outside_runs(&self, runs: &[CostRun], requests: &[GatewayRequest]) -> BTreeMap<String, f64> {
        rules::outside_runs(&runs_of(runs), &requests_of(requests))
    }
}
