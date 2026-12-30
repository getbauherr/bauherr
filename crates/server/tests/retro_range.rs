#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

use axum::http::StatusCode;
use bauherr_core::insights::range::{RangeError, RangeInput};
use bauherr_core::retro::RetroError;
use bauherr_server::error::ApiError;
use bauherr_server::forge_io::writer::WriteError;
use bauherr_server::retro::range::{RangeParams, range_from_params, short_date};
use bauherr_server::retro::{Error, MemoryError};
use bauherr_server::state::LlmError;
use chrono::{DateTime, Utc};

fn at(iso: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(iso).unwrap().to_utc()
}

const NOW: &str = "2026-11-19T10:00:00Z";

#[derive(Default)]
struct Form(
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
);

impl Form {
    fn choice(&self) -> Option<(RangeInput, String)> {
        let params = RangeParams {
            range: self.0,
            tag: self.1,
            from: self.2,
            to: self.3,
            since: self.4,
        };
        range_from_params(&params, at(NOW)).map(|choice| (choice.input, choice.label))
    }
}

#[test]
fn the_form_names_a_tag_two_dates_or_a_start() {
    let day = |iso: &str| at(&format!("{iso}T00:00:00Z"));
    let dates = |from: &str, to: &str| RangeInput::Dates {
        from: day(from),
        to: day(to),
    };
    let cases = [
        (
            Form("tag", "v1.2.0", "", "", ""),
            Some((RangeInput::Tag("v1.2.0".into()), "Since v1.2.0")),
        ),
        (
            Form("tag", "", "", "", ""),
            Some((
                RangeInput::Since(at("2026-10-20T10:00:00Z")),
                "Last 30 days (no earlier Retro)",
            )),
        ),
        (
            Form("dates", "", "2026-11-05", "2026-11-19", ""),
            Some((dates("2026-11-05", "2026-11-19"), "5 Nov to 19 Nov")),
        ),
        (
            Form("dates", "", "2026-09-01", "2026-12-31", ""),
            Some((dates("2026-09-01", "2026-12-31"), "1 Sept to 31 Dec")),
        ),
        (
            Form("dates", "", "2026-02-30", "2026-03-31", ""),
            Some((dates("2026-03-02", "2026-03-31"), "2 Mar to 31 Mar")),
        ),
        (Form("dates", "", "2026-11-19", "2026-11-19", ""), None),
        (Form("dates", "", "2026-11-20", "2026-11-19", ""), None),
        (Form("dates", "", "2026-11-05", "", ""), None),
        (Form("dates", "", "2026-13-05", "2026-11-19", ""), None),
        (Form("dates", "", "2026-02-32", "2026-11-19", ""), None),
        (Form("dates", "", "2026-02-00", "2026-11-19", ""), None),
        (Form("dates", "", "26-11-05", "2026-11-19", ""), None),
        (Form("dates", "", "2026-11-0é", "2026-11-19", ""), None),
        (
            Form("last", "", "", "", "2026-11-12"),
            Some((RangeInput::Since(day("2026-11-12")), "Since the last Retro")),
        ),
        (
            Form("last", "", "", "", "garbage"),
            Some((
                RangeInput::Since(at("2026-10-20T10:00:00Z")),
                "Since the last Retro",
            )),
        ),
        (
            Form("", "", "", "", ""),
            Some((
                RangeInput::Since(at("2026-10-20T10:00:00Z")),
                "Last 30 days (no earlier Retro)",
            )),
        ),
    ];
    for (form, expected) in cases {
        let expected = expected.map(|(input, label)| (input, label.to_owned()));
        assert_eq!(
            form.choice(),
            expected,
            "{:?}",
            (form.0, form.1, form.2, form.3, form.4)
        );
    }
}

#[test]
fn a_date_is_the_day_and_the_short_month() {
    let shown: Vec<_> = (1..=12)
        .map(|month| short_date(at(&format!("2026-{month:02}-05T23:59:59Z"))))
        .collect();
    assert_eq!(
        shown,
        [
            "5 Jan", "5 Feb", "5 Mar", "5 Apr", "5 May", "5 Jun", "5 Jul", "5 Aug", "5 Sept",
            "5 Oct", "5 Nov", "5 Dec"
        ]
    );
}

#[test]
fn an_action_answers_a_refusal_as_a_sentence_and_the_rest_as_an_error() {
    let refusals = [
        Error::Retro(RetroError::Invalid("a".into())),
        Error::Retro(RetroError::Undecided("a".into())),
        Error::Retro(RetroError::NotAllowedToChangeMemory("a".into())),
        Error::Memory(MemoryError::NotFound("a".into())),
        Error::Memory(MemoryError::Invalid("a".into())),
        Error::Memory(MemoryError::NotAllowed("a".into())),
        Error::Model(LlmError::ModelUnavailable("a".into())),
        Error::Model(LlmError::ModelNotConnected("a".into())),
        Error::Write(WriteError::ProductObserving("a".into())),
        Error::Write(WriteError::TargetNotFound("a".into())),
        Error::Write(WriteError::WrongItemKind("a".into())),
        Error::Write(WriteError::HeadMoved("a".into())),
    ];
    for error in refusals {
        assert_eq!(error.into_action().unwrap(), "a");
    }
    assert!(matches!(
        Error::Retro(RetroError::NotFound("a".into())).into_action(),
        Err(ApiError::NotFound)
    ));
    assert!(matches!(
        Error::Range(RangeError::NoTag).into_action(),
        Err(ApiError::Internal(_))
    ));
    assert!(matches!(
        Error::Write(WriteError::Db(sqlx::Error::PoolTimedOut)).into_action(),
        Err(ApiError::Internal(_))
    ));
    assert!(matches!(
        Error::Write(WriteError::MergePending("a".into())).into_action(),
        Err(ApiError::Internal(_))
    ));
    assert!(matches!(
        Error::Db(sqlx::Error::PoolTimedOut).into_action(),
        Err(ApiError::Internal(_))
    ));
}

#[test]
fn a_page_answers_by_the_kind_of_refusal() {
    let status = |error: Error| ApiError::from(error).status();
    assert_eq!(
        status(Error::Retro(RetroError::NotFound("a".into()))),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        status(Error::Memory(MemoryError::NotFound("a".into()))),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        status(Error::Retro(RetroError::Invalid("a".into()))),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        status(Error::Memory(MemoryError::NotAllowed("a".into()))),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        status(Error::Model(LlmError::ModelUnavailable("a".into()))),
        StatusCode::BAD_GATEWAY
    );
    assert_eq!(
        status(Error::Db(sqlx::Error::PoolTimedOut)),
        StatusCode::INTERNAL_SERVER_ERROR
    );
}
