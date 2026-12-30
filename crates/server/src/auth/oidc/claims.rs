use serde_json::{Map, Value};

use crate::api::extract::Role;
use crate::config::OidcConfig;

pub type Claims = Map<String, Value>;

const DEFAULT_ROLE_CLAIM: &str = "realm_access.roles";
const DEFAULT_ADMIN_ROLE: &str = "bauherr-admin";
const DEFAULT_WORKSPACE_CLAIM: &str = "groups";

/// What a sign-in sets on the account; `None` leaves the stored value.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Sync {
    pub role: Option<Role>,
    /// Workspace slugs; an empty list removes every membership.
    pub slugs: Option<Vec<String>>,
}

fn or_default<'a>(value: &'a str, default: &'a str) -> &'a str {
    if value.is_empty() { default } else { value }
}

fn role_claim(oidc: &OidcConfig) -> &str {
    or_default(&oidc.role_claim, DEFAULT_ROLE_CLAIM)
}

fn workspace_claim(oidc: &OidcConfig) -> &str {
    or_default(&oidc.workspace_claim, DEFAULT_WORKSPACE_CLAIM)
}

/// The claim at a dot path such as `realm_access.roles`.
pub fn claim_at<'a>(claims: &'a Claims, path: &str) -> Option<&'a Value> {
    let mut keys = path.split('.');
    let mut value = claims.get(keys.next()?)?;
    for key in keys {
        value = match value {
            Value::Object(fields) => fields.get(key)?,
            Value::Array(items) => items.get(key.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(value)
}

fn strings(value: Option<&Value>) -> Vec<&str> {
    match value {
        Some(Value::String(text)) => vec![text],
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    }
}

/// The role the claims grant: Admin wins over Product owner, which wins over Bauherr. `None` when
/// `OIDC_BAUHERR_ROLE` is set and the claims carry none of the three roles.
pub fn role_from(claims: &Claims, oidc: &OidcConfig) -> Option<Role> {
    let roles = strings(claim_at(claims, role_claim(oidc)));
    let has = |role: &str| roles.contains(&role);
    if has(or_default(&oidc.admin_role, DEFAULT_ADMIN_ROLE)) {
        Some(Role::Admin)
    } else if oidc.product_owner_role.as_deref().is_some_and(has) {
        Some(Role::ProductOwner)
    } else if oidc.bauherr_role.as_deref().is_none_or(has) {
        Some(Role::Bauherr)
    } else {
        None
    }
}

/// Whether a sign-in needs a mapped role: `OIDC_BAUHERR_ROLE` is set.
pub fn role_required(oidc: &OidcConfig) -> bool {
    oidc.bauherr_role.is_some()
}

/// The Workspace slugs of the claims, without a leading slash.
pub fn workspace_slugs_from(claims: &Claims, oidc: &OidcConfig) -> Vec<String> {
    strings(claim_at(claims, workspace_claim(oidc)))
        .into_iter()
        .map(|group| group.strip_prefix('/').unwrap_or(group).to_owned())
        .collect()
}

/// The role is synced when a role is required or the role claim is a list; the Workspaces when the
/// Workspace claim is a list.
pub fn sync_from(claims: &Claims, oidc: &OidcConfig) -> Sync {
    let is_list = |path: &str| claim_at(claims, path).is_some_and(Value::is_array);
    Sync {
        role: (role_required(oidc) || is_list(role_claim(oidc)))
            .then(|| role_from(claims, oidc))
            .flatten(),
        slugs: is_list(workspace_claim(oidc)).then(|| workspace_slugs_from(claims, oidc)),
    }
}

/// An email counts only when the provider says it is verified.
pub fn email_ok(claims: &Claims) -> bool {
    claims
        .get("email")
        .and_then(Value::as_str)
        .is_some_and(|email| !email.is_empty())
        && claims.get("email_verified") == Some(&Value::Bool(true))
}

/// Userinfo claims with the ID token claims on top.
pub fn merge_claims(mut info: Claims, id: Claims) -> Claims {
    info.extend(id);
    info
}

/// A Product owner stays a Product owner whatever the provider sends.
pub fn resync_role(stored: Option<Role>, claimed: Role) -> Role {
    if stored == Some(Role::ProductOwner) {
        Role::ProductOwner
    } else {
        claimed
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser;
    use serde_json::json;

    use super::*;
    use crate::config::Config;

    fn oidc(flags: &[&str]) -> OidcConfig {
        let required = ["bauherr", "--database-url", "postgres://unused"];
        Config::try_parse_from(required.iter().chain(flags))
            .unwrap()
            .normalized()
            .oidc
    }

    fn roles(role_claim: &str, admin: &str, product_owner: &str, bauherr: &str) -> OidcConfig {
        oidc(&[
            "--oidc-role-claim",
            role_claim,
            "--oidc-admin-role",
            admin,
            "--oidc-product-owner-role",
            product_owner,
            "--oidc-bauherr-role",
            bauherr,
        ])
    }

    fn claims(value: Value) -> Claims {
        serde_json::from_value(value).unwrap()
    }

    fn keycloak() -> Claims {
        claims(json!({
            "realm_access": { "roles": ["offline_access", "bauherr-admin"] },
            "groups": ["/acme", "beta", 7],
        }))
    }

    #[test]
    fn a_claim_is_read_at_its_dot_path() {
        let claims = keycloak();
        assert_eq!(
            claim_at(&claims, "realm_access.roles"),
            Some(&json!(["offline_access", "bauherr-admin"]))
        );
        assert_eq!(claim_at(&claims, "groups.1"), Some(&json!("beta")));
        assert_eq!(claim_at(&claims, "a.b.c"), None);
        assert_eq!(claim_at(&claims, "groups.name"), None);
    }

    #[test]
    fn the_role_is_admin_then_product_owner_then_bauherr() {
        let cases = [
            (
                keycloak(),
                roles("realm_access.roles", "bauherr-admin", "", ""),
                Some(Role::Admin),
            ),
            (
                keycloak(),
                roles("realm_access.roles", "other", "", ""),
                Some(Role::Bauherr),
            ),
            (
                claims(json!({})),
                roles("realm_access.roles", "bauherr-admin", "", ""),
                Some(Role::Bauherr),
            ),
            (
                claims(json!({ "role": "bauherr-admin" })),
                roles("role", "bauherr-admin", "", ""),
                Some(Role::Admin),
            ),
            (
                claims(json!({ "r": ["po-role"] })),
                roles("r", "adm", "po-role", ""),
                Some(Role::ProductOwner),
            ),
            (
                claims(json!({ "r": ["po-role"] })),
                roles("r", "adm", "", ""),
                Some(Role::Bauherr),
            ),
            (
                claims(json!({ "r": ["po-role", "adm"] })),
                roles("r", "adm", "po-role", ""),
                Some(Role::Admin),
            ),
            (
                claims(json!({ "r": ["x"] })),
                roles("r", "adm", "", "bh"),
                None,
            ),
            (
                claims(json!({ "r": ["bh"] })),
                roles("r", "adm", "", "bh"),
                Some(Role::Bauherr),
            ),
            (
                claims(json!({ "r": ["bh", "adm"] })),
                roles("r", "adm", "po", "bh"),
                Some(Role::Admin),
            ),
            (
                claims(json!({ "r": ["bh", "po"] })),
                roles("r", "adm", "po", "bh"),
                Some(Role::ProductOwner),
            ),
            (
                claims(json!({ "r": ["po"] })),
                roles("r", "adm", "po", "bh"),
                Some(Role::ProductOwner),
            ),
            (claims(json!({})), roles("r", "adm", "", "bh"), None),
            (
                claims(json!({})),
                roles("r", "adm", "", ""),
                Some(Role::Bauherr),
            ),
        ];
        for (claims, oidc, role) in cases {
            assert_eq!(role_from(&claims, &oidc), role, "{claims:?}");
        }
    }

    #[test]
    fn workspace_slugs_lose_the_leading_slash_and_skip_what_is_no_text() {
        let groups = oidc(&[]);
        assert_eq!(workspace_slugs_from(&keycloak(), &groups), ["acme", "beta"]);
        assert_eq!(
            workspace_slugs_from(&claims(json!({})), &groups),
            Vec::<String>::new()
        );
    }

    #[test]
    fn only_claims_that_are_present_are_synced() {
        let open = oidc(&[]);
        let cases = [
            (json!({}), Sync::default()),
            (json!({ "other": 1 }), Sync::default()),
            (
                json!({ "realm_access": { "roles": [] } }),
                Sync {
                    role: Some(Role::Bauherr),
                    slugs: None,
                },
            ),
            (
                json!({ "groups": [] }),
                Sync {
                    role: None,
                    slugs: Some(Vec::new()),
                },
            ),
            (
                Value::Object(keycloak()),
                Sync {
                    role: Some(Role::Admin),
                    slugs: Some(vec!["acme".to_owned(), "beta".to_owned()]),
                },
            ),
        ];
        for (value, sync) in cases {
            assert_eq!(sync_from(&claims(value.clone()), &open), sync, "{value}");
        }
    }

    #[test]
    fn a_required_role_syncs_nothing_for_unmapped_or_absent_claims() {
        let required = oidc(&["--oidc-bauherr-role", "bh"]);
        assert!(role_required(&required));
        assert!(!role_required(&oidc(&[])));
        let cases = [
            (json!({}), None),
            (
                json!({ "realm_access": { "roles": ["offline_access"] } }),
                None,
            ),
            (
                json!({ "realm_access": { "roles": ["bh"] } }),
                Some(Role::Bauherr),
            ),
        ];
        for (value, role) in cases {
            assert_eq!(
                sync_from(&claims(value.clone()), &required).role,
                role,
                "{value}"
            );
        }
    }

    #[test]
    fn an_email_counts_only_when_verified_is_exactly_true() {
        let cases = [
            (json!({ "email": "a@x.io", "email_verified": true }), true),
            (json!({ "email": "a@x.io", "email_verified": false }), false),
            (json!({ "email": "a@x.io" }), false),
            (
                json!({ "email": "a@x.io", "email_verified": "true" }),
                false,
            ),
            (json!({ "email": "a@x.io", "email_verified": 1 }), false),
            (json!({ "email_verified": true }), false),
            (json!({ "email": "", "email_verified": true }), false),
        ];
        for (value, ok) in cases {
            assert_eq!(email_ok(&claims(value.clone())), ok, "{value}");
        }
    }

    #[test]
    fn id_token_claims_win_over_userinfo() {
        let merged = merge_claims(
            claims(json!({ "email": "info", "a": 1 })),
            claims(json!({ "email": "id" })),
        );
        assert_eq!(Value::Object(merged), json!({ "email": "id", "a": 1 }));
    }

    #[test]
    fn a_resync_never_raises_a_product_owner() {
        let cases = [
            (Some(Role::ProductOwner), Role::Bauherr, Role::ProductOwner),
            (Some(Role::ProductOwner), Role::Admin, Role::ProductOwner),
            (
                Some(Role::ProductOwner),
                Role::ProductOwner,
                Role::ProductOwner,
            ),
            (Some(Role::Bauherr), Role::ProductOwner, Role::ProductOwner),
            (Some(Role::Admin), Role::Bauherr, Role::Bauherr),
            (None, Role::Bauherr, Role::Bauherr),
        ];
        for (stored, claimed, role) in cases {
            assert_eq!(resync_role(stored, claimed), role, "{stored:?} {claimed:?}");
        }
    }
}
