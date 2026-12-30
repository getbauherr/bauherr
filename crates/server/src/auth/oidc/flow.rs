use std::collections::HashMap;
use std::error::Error;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use constant_time_eq::constant_time_eq;
use openidconnect::core::{CoreAuthenticationFlow, CoreClient, CoreProviderMetadata};
use openidconnect::{
    AuthType, AuthorizationCode, ClientId, ClientSecret, CsrfToken, EndpointMaybeSet,
    EndpointNotSet, EndpointSet, HttpRequest, HttpResponse, IssuerUrl, Nonce, OAuth2TokenResponse,
    PkceCodeChallenge, PkceCodeVerifier, RedirectUrl, Scope, TokenResponse,
};
use serde_json::Value;

use super::claims::{Claims, merge_claims};
use super::{insecure_issuer, redirect_uri};
use crate::config::Config;

pub type Failure = Box<dyn Error + Send + Sync>;

type Client = CoreClient<
    EndpointSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointMaybeSet,
    EndpointMaybeSet,
>;

const HTTP_TIMEOUT: Duration = Duration::from_secs(30);

static PROVIDERS: LazyLock<Mutex<HashMap<String, CoreProviderMetadata>>> =
    LazyLock::new(Mutex::default);

/// What a sign-in has to remember between the redirect to the provider and the callback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transaction {
    pub state: String,
    pub nonce: String,
    pub verifier: String,
}

impl Transaction {
    /// The value of the `bauherr-oidc` cookie.
    pub fn to_cookie(&self) -> String {
        format!("{}.{}.{}", self.state, self.nonce, self.verifier)
    }

    pub fn from_cookie(value: &str) -> Option<Self> {
        let mut parts = value.split('.').map(str::to_owned);
        let transaction = Self {
            state: parts.next()?,
            nonce: parts.next()?,
            verifier: parts.next()?,
        };
        parts.next().is_none().then_some(transaction)
    }
}

/// The address at the provider that starts an authorization code sign-in with PKCE.
pub async fn begin(config: &Config) -> Result<(String, Transaction), Failure> {
    let http = http_client(config)?;
    let client = client(config, provider(config, &http).await?)?;
    let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
    let (url, state, nonce) = client
        .authorize_url(
            CoreAuthenticationFlow::AuthorizationCode,
            CsrfToken::new_random,
            Nonce::new_random,
        )
        .add_scope(Scope::new("email".to_owned()))
        .add_scope(Scope::new("profile".to_owned()))
        .set_pkce_challenge(challenge)
        .url();
    let transaction = Transaction {
        state: state.secret().clone(),
        nonce: nonce.secret().clone(),
        verifier: verifier.secret().clone(),
    };
    Ok((url.to_string(), transaction))
}

/// Trades the code of the callback for tokens, verifies the ID token and reads userinfo. Returns the
/// userinfo claims with the ID token claims on top.
pub async fn finish(
    config: &Config,
    code: &str,
    state: &str,
    transaction: Transaction,
) -> Result<Claims, Failure> {
    if !constant_time_eq(state.as_bytes(), transaction.state.as_bytes()) {
        return Err("the state of the callback is not the state of the sign-in".into());
    }
    let http = http_client(config)?;
    let metadata = provider(config, &http).await?;
    let userinfo_endpoint = metadata
        .userinfo_endpoint()
        .ok_or("the provider names no userinfo endpoint")?
        .url()
        .clone();
    let client = client(config, metadata)?;
    let send = |request: HttpRequest| execute(http.clone(), request);
    let tokens = client
        .exchange_code(AuthorizationCode::new(code.to_owned()))
        .map_err(chain)?
        .set_pkce_verifier(PkceCodeVerifier::new(transaction.verifier))
        .request_async(&send)
        .await
        .map_err(chain)?;
    let id_token = tokens.id_token().ok_or("the provider sent no ID token")?;
    let verified = id_token
        .claims(&client.id_token_verifier(), &Nonce::new(transaction.nonce))
        .map_err(|error| {
            forget(config);
            chain(error)
        })?;
    let id = payload_of(&id_token.to_string())?;
    let info = http
        .get(userinfo_endpoint)
        .bearer_auth(tokens.access_token().secret())
        .send()
        .await?
        .error_for_status()?
        .json::<Claims>()
        .await?;
    if info.get("sub").and_then(Value::as_str) != Some(verified.subject().as_str()) {
        return Err("userinfo is about another subject than the ID token".into());
    }
    Ok(merge_claims(info, id))
}

fn http_client(config: &Config) -> Result<reqwest::Client, reqwest::Error> {
    reqwest::Client::builder()
        .https_only(!insecure_issuer(&config.oidc))
        .redirect(reqwest::redirect::Policy::none())
        .timeout(HTTP_TIMEOUT)
        .build()
}

async fn execute(
    http: reqwest::Client,
    request: HttpRequest,
) -> Result<HttpResponse, reqwest::Error> {
    let response = http.execute(request.try_into()?).await?;
    let mut answer = HttpResponse::new(Vec::new());
    *answer.status_mut() = response.status();
    *answer.headers_mut() = response.headers().clone();
    *answer.body_mut() = response.bytes().await?.to_vec();
    Ok(answer)
}

fn issuer(config: &Config) -> &str {
    config.oidc.issuer.as_deref().unwrap_or_default()
}

async fn provider(
    config: &Config,
    http: &reqwest::Client,
) -> Result<CoreProviderMetadata, Failure> {
    let issuer = issuer(config);
    let known = PROVIDERS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(issuer)
        .cloned();
    if let Some(metadata) = known {
        return Ok(metadata);
    }
    let send = |request: HttpRequest| execute(http.clone(), request);
    let metadata = CoreProviderMetadata::discover_async(IssuerUrl::new(issuer.to_owned())?, &send)
        .await
        .map_err(chain)?;
    PROVIDERS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(issuer.to_owned(), metadata.clone());
    Ok(metadata)
}

fn forget(config: &Config) {
    PROVIDERS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(issuer(config));
}

fn client(config: &Config, metadata: CoreProviderMetadata) -> Result<Client, Failure> {
    let oidc = &config.oidc;
    let id = oidc.client_id.clone().ok_or("OIDC_CLIENT_ID is not set")?;
    let secret = oidc
        .client_secret()?
        .ok_or("OIDC_CLIENT_SECRET is not set")?;
    let client = CoreClient::from_provider_metadata(
        metadata,
        ClientId::new(id),
        Some(ClientSecret::new(secret.expose().to_owned())),
    )
    .set_redirect_uri(RedirectUrl::new(redirect_uri(config))?)
    .set_auth_type(AuthType::RequestBody);
    Ok(client)
}

fn payload_of(jwt: &str) -> Result<Claims, Failure> {
    let payload = jwt.split('.').nth(1).ok_or("the ID token is no JWT")?;
    Ok(serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload)?)?)
}

fn chain(error: impl Error) -> Failure {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text.into()
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;

    #[tokio::test]
    async fn a_request_over_plain_http_is_refused_before_it_is_sent() {
        let flags = ["bauherr", "--database-url", "postgres://unused"];
        let config = Config::try_parse_from(flags).unwrap().normalized();

        let refused = http_client(&config)
            .unwrap()
            .get("http://127.0.0.1:9/token")
            .send()
            .await
            .unwrap_err();

        assert!(refused.is_builder(), "{refused:?}");
    }

    #[test]
    fn a_transaction_survives_its_cookie() {
        let transaction = Transaction {
            state: "s-1".to_owned(),
            nonce: "n_2".to_owned(),
            verifier: "v".to_owned(),
        };
        assert_eq!(transaction.to_cookie(), "s-1.n_2.v");
        assert_eq!(Transaction::from_cookie("s-1.n_2.v"), Some(transaction));
        for broken in ["", "s.n", "s.n.v.x"] {
            assert_eq!(Transaction::from_cookie(broken), None, "{broken}");
        }
    }
}
