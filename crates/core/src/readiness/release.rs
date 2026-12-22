use super::{
    CheckId, Finding, Fix, ReadinessFacts, ReleaseFacts, ReleaseMode, Status, finding, ticket_fix,
};

/// The checks that decide whether the factory may release, in screen order.
pub const RELEASE_CHECK_IDS: [CheckId; 7] = [
    CheckId::ReleaseStagingDeploy,
    CheckId::ReleaseStagingAddress,
    CheckId::ReleaseProductionDeploy,
    CheckId::ReleaseVersionInput,
    CheckId::ReleaseCommitEndpoint,
    CheckId::ReleaseLastVersion,
    CheckId::ReleaseRights,
];

const NOT_READ: &str = "The release facts are not read yet. The daily check reads them.";
const UNREAD_TITLES: [&str; 7] = [
    "Staging deploy not read yet",
    "Staging address not read yet",
    "Production deploy not read yet",
    "Version input not read yet",
    "Version endpoint not read yet",
    "Last version not read yet",
    "Rights not read yet",
];

fn ready(id: CheckId, title: &str, detail: impl Into<String>) -> Finding {
    finding(id, Status::Ready, title, detail, None)
}

fn unknown(id: CheckId, title: &str, detail: &str) -> Finding {
    finding(id, Status::Unknown, title, detail, None)
}

fn gap(id: CheckId, title: &str, detail: impl Into<String>, fix: Fix) -> Finding {
    finding(id, Status::Gap, title, detail, Some(fix))
}

fn staging_deploy(id: CheckId, workflow: Option<&str>) -> Finding {
    match workflow {
        None => gap(
            id,
            "Staging does not deploy on every merge",
            "No workflow runs a job with the environment staging on every push to the default branch. \
             A job started by hand or on another branch does not count, \
             so nobody can try a merge before a release.",
            ticket_fix(
                "Deploy staging on every merge to the default branch",
                "Add a workflow that deploys to the environment staging on every push to the default branch, \
                 with the staging address as the environment url.",
            ),
        ),
        Some(path) => ready(
            id,
            "Staging deploys on every merge",
            format!("Workflow {path}, environment staging."),
        ),
    }
}

fn staging_address(id: CheckId, address: Option<&str>) -> Finding {
    match address {
        None => gap(
            id,
            "Staging has no address",
            "No deployment of the environment staging reports an address to open.",
            ticket_fix(
                "Report the staging address from the staging deployment",
                "Make the staging deploy job report the address of the staging site as the environment url \
                 of its deployment.",
            ),
        ),
        Some(address) => ready(id, "Staging address", address),
    }
}

fn production_deploy(id: CheckId, workflow: Option<&str>) -> Finding {
    match workflow {
        None => gap(
            id,
            "No workflow deploys to production",
            "No workflow has a job with the environment production for the factory to start.",
            ticket_fix(
                "Add a production deploy the factory can start",
                "Add a workflow that deploys to the environment production, can be started by hand, \
                 and deploys the build that ran on staging.",
            ),
        ),
        Some(path) => ready(
            id,
            "Production deploys from a workflow",
            format!("Workflow {path}, environment production."),
        ),
    }
}

fn version_input(id: CheckId, facts: &ReleaseFacts) -> Finding {
    let Some(workflow) = &facts.production_workflow else {
        return unknown(
            id,
            "Version input not checked",
            "It needs the production workflow first.",
        );
    };
    if let Some(input) = &facts.version_input {
        return ready(
            id,
            "Production deploy takes a version",
            format!("Input {input}, no rebuild needed."),
        );
    }
    gap(
        id,
        "Production deploy takes no version",
        format!(
            "{workflow} has no input for a version, tag or commit, \
             so it would rebuild instead of deploying the staging build."
        ),
        ticket_fix(
            "Let the production deploy take a version",
            "Add an input named version to the production workflow and make it deploy the existing build \
             of that version without a rebuild.",
        ),
    )
}

fn commit_endpoint(id: CheckId, answers: Option<bool>) -> Finding {
    match answers {
        None => unknown(
            id,
            "Version endpoint not checked",
            "It needs the staging address first.",
        ),
        Some(true) => ready(
            id,
            "Staging shows its commit",
            "The staging address answers with the commit.",
        ),
        Some(false) => gap(
            id,
            "Version endpoint missing",
            "Staging and production must show which commit they run, for example at /api/health. \
             Without it the factory cannot verify a deploy.",
            ticket_fix(
                "Show the running commit at /api/health",
                "Add an endpoint such as /api/health that answers with the version and the commit the site was built from.",
            ),
        ),
    }
}

fn last_version(id: CheckId, version: Option<&str>) -> Finding {
    match version {
        None => gap(
            id,
            "No version found",
            "Neither a tag nor a release with a semantic version exists, so the factory cannot name the next one.",
            ticket_fix(
                "Tag the first version",
                "Tag the current release as v0.1.0 so the factory can count from it.",
            ),
        ),
        Some(version) => ready(
            id,
            "Last version found",
            format!("{version} (tags and releases)."),
        ),
    }
}

fn rights(id: CheckId, allowed: bool) -> Finding {
    if allowed {
        return ready(id, "The factory may start workflows and write releases", "");
    }
    gap(
        id,
        "The factory may not write to the repository",
        "The connection has no write access, so it cannot start the production workflow or write a release.",
        ticket_fix(
            "Give the factory write access",
            "Give the account behind the factory connection write access to this repository.",
        ),
    )
}

/// The seven release checks; none for a Product whose merges go straight to production.
pub fn release_checks(facts: &ReadinessFacts) -> Vec<Finding> {
    if facts.release_mode == ReleaseMode::Direct {
        return Vec::new();
    }
    let [
        staging,
        address,
        production,
        input,
        endpoint,
        version,
        write,
    ] = RELEASE_CHECK_IDS;
    let Some(release) = &facts.release else {
        return RELEASE_CHECK_IDS
            .into_iter()
            .zip(UNREAD_TITLES)
            .map(|(id, title)| unknown(id, title, NOT_READ))
            .collect();
    };
    vec![
        staging_deploy(staging, release.staging_workflow.as_deref()),
        staging_address(address, release.staging_address.as_deref()),
        production_deploy(production, release.production_workflow.as_deref()),
        version_input(input, release),
        commit_endpoint(endpoint, release.commit_endpoint),
        last_version(version, release.last_version.as_deref()),
        rights(write, release.can_write),
    ]
}

/// Whether any release check is not ready.
pub fn release_blocked(findings: &[Finding]) -> bool {
    findings
        .iter()
        .any(|found| RELEASE_CHECK_IDS.contains(&found.id) && found.status != Status::Ready)
}
