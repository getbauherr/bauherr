use bauherr_core::limits::read::{Bound, Issue, Reader, Text};
use bauherr_core::limits::{js_trim, text_len};
use bauherr_core::runs::attach::{ProofFields, Upload as UploadFields, input_issues};
use bauherr_core::runs::errors::RunError;
use serde::Serialize;
use serde_json::Value;
use sqlx::PgConnection;

use super::input::{Lease, lease, optional_text, text};
use super::{Agent, Deps, Result, own_run};
use crate::api::iso;
use crate::attachments::image::{AttachmentKind, AttachmentType};
use crate::attachments::store::{UploadRequest, request_upload};
use crate::runs::leases::authorize;
use crate::store::records::{StoredRecord, read_record};
use crate::store::runs::Run;
use crate::views::attachments::load_mockups;

pub const BODY_MAX: usize = 20_000;
const URL_MAX: usize = 2000;

const KINDS: &[(&str, &str)] = &[
    ("screenshot", "screenshot"),
    ("recording", "recording"),
    ("output", "output"),
    ("link", "link"),
    ("mockup", "mockup"),
    ("before", "before"),
    ("after", "after"),
];

const TYPES: &[(&str, AttachmentType)] = &[
    ("image/png", AttachmentType::Png),
    ("image/jpeg", AttachmentType::Jpeg),
    ("image/webp", AttachmentType::Webp),
    ("text/html", AttachmentType::Html),
];

const KEYS: [&str; 10] = [
    "runId",
    "leaseToken",
    "criterion",
    "kind",
    "sha",
    "body",
    "url",
    "upload",
    "screen",
    "width",
];

#[derive(Serialize)]
#[serde(untagged)]
pub(super) enum Attached {
    #[serde(rename_all = "camelCase")]
    Address {
        upload_url: String,
        expires_at: String,
    },
    #[serde(rename_all = "camelCase")]
    Proof { proof_id: i64 },
}

struct Upload {
    content_type: AttachmentType,
    caption: String,
}

struct Input {
    lease: Lease,
    criterion: Option<String>,
    kind: &'static str,
    sha: Option<String>,
    body: Option<String>,
    url: Option<String>,
    upload: Option<Upload>,
    screen: Option<String>,
    width: Option<i64>,
}

fn url(r: &mut Reader, value: Option<&Value>) -> Option<String> {
    let given = r.text(value, Text::ANY)?;
    let trimmed = js_trim(&given);
    if reqwest::Url::parse(trimmed).is_err() {
        r.issue("Invalid URL");
    }
    if text_len(trimmed) > URL_MAX {
        r.issue(format!(
            "Too big: expected string to have <={URL_MAX} characters"
        ));
    }
    Some(trimmed.to_owned())
}

fn upload(r: &mut Reader, value: Option<&Value>) -> Option<Upload> {
    let d = r.object(value)?;
    let content_type = r.field(d, "contentType", |r, v| r.choice(v, TYPES));
    let caption = text(r, d, "caption", Text::ID.max(200));
    r.strict(d, &["contentType", "caption"]);
    Some(Upload {
        content_type: content_type?,
        caption: caption?,
    })
}

fn fields_of(input: &Input) -> ProofFields<'_> {
    ProofFields {
        kind: input.kind,
        criterion: input.criterion.as_deref(),
        sha: input.sha.as_deref(),
        body: input.body.as_deref(),
        url: input.url.as_deref(),
        upload: input.upload.as_ref().map(|upload| UploadFields {
            content_type: upload.content_type.as_str(),
        }),
        screen: input.screen.as_deref(),
        width: input.width,
    }
}

fn input(raw: &Value) -> Result<Input, Vec<Issue>> {
    let mut r = Reader::new();
    let Some(d) = r.object(Some(raw)) else {
        return r.finish(None);
    };
    let lease = lease(&mut r, d);
    let criterion = optional_text(&mut r, d, "criterion", Text::ID);
    let kind = r.field(d, "kind", |r, v| r.choice(v, KINDS));
    let sha = optional_text(&mut r, d, "sha", Text::ID.max(100));
    let body = optional_text(&mut r, d, "body", Text::FILLED.max(BODY_MAX));
    let url = r.field(d, "url", |r, v| r.optional(v, url));
    let upload = r.field(d, "upload", |r, v| r.optional(v, upload));
    let screen = optional_text(&mut r, d, "screen", Text::ID.max(200));
    let width = r.field(d, "width", |r, v| {
        r.optional(v, |r, v| r.int(v, &[Bound::Min(200), Bound::Max(4000)]))
    });
    r.strict(d, &KEYS);
    let sound = r.sound_since(0);
    let input = (|| {
        Some(Input {
            lease: lease?,
            criterion: criterion?,
            kind: kind?,
            sha: sha?,
            body: body?,
            url: url?,
            upload: upload?,
            screen: screen?,
            width: width?,
        })
    })();
    if let Some(input) = input.as_ref().filter(|_| sound) {
        for issue in input_issues(&fields_of(input)) {
            r.issue(issue);
        }
    }
    r.finish(input)
}

fn refused<T>(sentence: String) -> Result<T> {
    Err(RunError::ProofRefused(sentence).into())
}

fn proof_fields<'a>(input: &'a Input, stored: &StoredRecord) -> Result<(&'a str, &'a str)> {
    let (Some(criterion), Some(sha)) = (&input.criterion, &input.sha) else {
        return refused("Give the criterion and the sha of the proof.".to_owned());
    };
    if !stored
        .record
        .criteria
        .iter()
        .any(|own| own.id == *criterion)
    {
        return refused(format!(
            "Record {} has no criterion {criterion}: use an id from the record.",
            stored.id
        ));
    }
    Ok((criterion, sha))
}

async fn checked_screen<'a>(
    conn: &mut PgConnection,
    input: &'a Input,
    record_id: i64,
) -> Result<&'a str> {
    let mockups = load_mockups(conn, record_id).await?;
    let screens: Vec<&str> = mockups
        .iter()
        .map(|mockup| mockup.screen.as_str())
        .collect();
    let screen = input.screen.as_deref().unwrap_or_default();
    if screens.contains(&screen) {
        return Ok(screen);
    }
    let known = if screens.is_empty() {
        "the Brief has no mockup screens".to_owned()
    } else {
        format!("use one of: {}", screens.join(", "))
    };
    refused(format!(
        "The Brief has no mockup screen \"{screen}\": {known}."
    ))
}

async fn address(
    deps: &Deps<'_>,
    conn: &mut PgConnection,
    input: &Input,
    upload: &Upload,
    run: &Run,
    stored: &StoredRecord,
) -> Result<Attached> {
    let (kind, criterion, proof_sha, screen, width) = match input.kind {
        "mockup" => (AttachmentKind::Mockup, None, None, None, None),
        "before" | "after" => {
            let kind = if input.kind == "before" {
                AttachmentKind::Before
            } else {
                AttachmentKind::After
            };
            let screen = checked_screen(conn, input, run.record_id).await?;
            let width = input.width.and_then(|width| i32::try_from(width).ok());
            (kind, None, input.sha.as_deref(), Some(screen), width)
        }
        _ => {
            let (criterion, sha) = proof_fields(input, stored)?;
            (
                AttachmentKind::Screenshot,
                Some(criterion),
                Some(sha),
                None,
                None,
            )
        }
    };
    let request = UploadRequest {
        workspace: stored.workspace,
        record_id: run.record_id,
        run_id: run.id,
        stage: run.stage.as_str(),
        lease_token: &input.lease.token,
        kind,
        caption: &upload.caption,
        content_type: upload.content_type,
        criterion,
        proof_sha,
        screen,
        width,
        now: deps.state.clock.now(),
    };
    let requested = request_upload(conn, &request).await?;
    Ok(Attached::Address {
        upload_url: format!(
            "{}/api/attachments/upload/{}",
            deps.state.config.public_url(),
            requested.token
        ),
        expires_at: iso(requested.expires_at),
    })
}

/// Stores a proof for a criterion of the record of the run, or mints the address a picture is sent to.
pub(super) async fn run(deps: &Deps<'_>, agent: Agent, raw: &Value) -> Result<Attached> {
    let input = input(raw)?;
    let pool = &deps.state.pool;
    own_run(pool, agent, input.lease.run_id).await?;
    let mut conn = pool.acquire().await?;
    let run = authorize(&mut conn, input.lease.run_id, &input.lease.token).await?;
    let stored = read_record(&mut *conn, run.record_id).await?;
    if let Some(upload) = &input.upload {
        return address(deps, &mut conn, &input, upload, &run, &stored).await;
    }
    let (criterion, sha) = proof_fields(&input, &stored)?;
    let proof_id = sqlx::query_scalar(
        "INSERT INTO proofs (workspace_id, record_id, criterion, kind, source, sha, body, url)
         VALUES ($1, $2, $3, $4, 'session', $5, $6, $7) RETURNING id",
    )
    .bind(stored.workspace)
    .bind(run.record_id)
    .bind(criterion)
    .bind(input.kind)
    .bind(sha)
    .bind(&input.body)
    .bind(&input.url)
    .fetch_one(&mut *conn)
    .await?;
    Ok(Attached::Proof { proof_id })
}
