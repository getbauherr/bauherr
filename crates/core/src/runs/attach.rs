//! Which combinations of fields a proof or picture may have.

pub struct Upload<'a> {
    pub content_type: &'a str,
}

/// The fields of an `attach_proof` call; a field the caller left out is `None`.
pub struct ProofFields<'a> {
    pub kind: &'a str,
    pub criterion: Option<&'a str>,
    pub sha: Option<&'a str>,
    pub body: Option<&'a str>,
    pub url: Option<&'a str>,
    pub upload: Option<Upload<'a>>,
    pub screen: Option<&'a str>,
    pub width: Option<i64>,
}

fn forms_issues(value: &ProofFields) -> Vec<&'static str> {
    let forms = [
        value.body.is_some(),
        value.url.is_some(),
        value.upload.is_some(),
    ];
    if forms.into_iter().filter(|given| *given).count() == 1 {
        Vec::new()
    } else {
        vec!["give exactly one of body, url and upload"]
    }
}

fn mockup_issues(value: &ProofFields) -> Vec<&'static str> {
    if value.upload.is_some() && value.criterion.is_none() && value.sha.is_none() {
        Vec::new()
    } else {
        vec!["a mockup is an upload and has no criterion and no sha"]
    }
}

fn paired_issues(value: &ProofFields) -> Vec<&'static str> {
    let complete = value.upload.is_some()
        && value.screen.is_some_and(|screen| !screen.is_empty())
        && value.width.is_some_and(|width| width != 0)
        && value.sha.is_some_and(|sha| !sha.is_empty())
        && value.criterion.is_none();
    if complete {
        Vec::new()
    } else {
        vec![
            "a before or after is an upload with a screen, a width and a sha, and has no criterion",
        ]
    }
}

fn plain_issues(value: &ProofFields) -> Vec<&'static str> {
    let mut issues = Vec::new();
    if value.screen.is_some() || value.width.is_some() {
        issues.push("a screen and a width belong to a before or after");
    }
    if value.upload.is_some() && value.kind != "screenshot" {
        issues.push("an upload is a mockup, a screenshot, a before or an after");
    }
    issues
}

fn html_issues(value: &ProofFields) -> Vec<&'static str> {
    let html = value
        .upload
        .as_ref()
        .is_some_and(|upload| upload.content_type == "text/html");
    if html && value.kind != "mockup" {
        vec!["only a mockup may be an HTML page"]
    } else {
        Vec::new()
    }
}

/// The reasons the fields cannot be one proof; empty when they can.
pub fn input_issues(value: &ProofFields) -> Vec<&'static str> {
    let html = html_issues(value);
    if !html.is_empty() {
        return html;
    }
    let more = match value.kind {
        "mockup" => mockup_issues(value),
        "before" | "after" => paired_issues(value),
        _ => plain_issues(value),
    };
    [forms_issues(value), more].concat()
}
