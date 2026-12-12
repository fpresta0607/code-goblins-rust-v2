use super::{Authorization, ConnectorOrigins, ConnectorSignIn, Grant, Scope};
use crate::{
    public_network::{PublicResolver, public_addresses, public_host},
    secrets::SecretValue,
    state::now_ms,
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use reqwest_mcp::{Client, Response, StatusCode, header};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{sync::Arc, time::Duration};
use url::Url;

const MAX_BYTES: usize = 64 * 1024;
const NETWORK_ERROR: &str = "The connector's sign-in server did not answer";
const INVALID: &str = "The connector returned invalid sign-in information";

#[derive(Default)]
pub(in crate::mcp) struct Network {
    #[cfg(test)]
    pub(super) mock: Option<std::net::SocketAddr>,
}

#[derive(Deserialize)]
struct Resource {
    resource: String,
    authorization_servers: Vec<String>,
    #[serde(default)]
    scopes_supported: Vec<String>,
}

#[derive(Deserialize)]
struct AuthorizationServer {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
    registration_endpoint: Option<String>,
    revocation_endpoint: Option<String>,
    code_challenge_methods_supported: Vec<String>,
    #[serde(default)]
    authorization_response_iss_parameter_supported: bool,
}

#[derive(Deserialize)]
struct Registration {
    client_id: String,
    client_secret: Option<SecretValue>,
    token_endpoint_auth_method: Option<String>,
    redirect_uris: Vec<String>,
}

#[derive(Deserialize)]
struct Tokens {
    access_token: SecretValue,
    token_type: String,
    refresh_token: Option<SecretValue>,
    expires_in: Option<u64>,
    resource: Option<String>,
    aud: Option<Value>,
    iss: Option<String>,
}

pub(super) fn endpoint(raw: &str) -> Result<Url> {
    let url = Url::parse(raw).map_err(|_| anyhow!(INVALID))?;
    ensure!(
        raw.len() <= 4096
            && url.scheme() == "https"
            && public_host(&url)
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none(),
        "Connector sign-in requires public HTTPS addresses"
    );
    Ok(url)
}

pub(super) fn random() -> Result<String> {
    let mut bytes = [0; 32];
    aws_lc_rs::rand::fill(&mut bytes).map_err(|_| anyhow!("Could not start sign-in"))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn challenge(response: &Response, name: &str) -> Option<String> {
    for value in response.headers().get_all(header::WWW_AUTHENTICATE) {
        let Ok(text) = value.to_str() else { continue };
        let mut bearer = false;
        for part in text.split(',') {
            let mut param = part.trim();
            if let Some((scheme, rest)) = param.split_once(' ')
                && !scheme.contains('=')
                && !rest.trim_start().starts_with('=')
            {
                bearer = scheme.eq_ignore_ascii_case("bearer");
                param = rest;
            }
            if bearer
                && let Some((key, value)) = param.split_once('=')
                && key.trim().eq_ignore_ascii_case(name)
            {
                return Some(value.trim().trim_matches('"').to_owned());
            }
        }
    }
    None
}

async fn decode<T: DeserializeOwned>(mut response: Response) -> Result<T> {
    ensure!(
        response.status().is_success(),
        "The connector refused the sign-in request"
    );
    let mut data = zeroize::Zeroizing::new(Vec::new());
    while let Some(chunk) = response.chunk().await.map_err(|_| anyhow!(NETWORK_ERROR))? {
        ensure!(data.len() + chunk.len() <= MAX_BYTES, INVALID);
        data.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&data).map_err(|_| anyhow!(INVALID))
}

fn client() -> Result<Client> {
    Client::builder()
        .no_proxy()
        .redirect(reqwest_mcp::redirect::Policy::none())
        .retry(reqwest_mcp::retry::never())
        .dns_resolver(Arc::new(PublicResolver))
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|_| anyhow!(NETWORK_ERROR))
}

impl Network {
    pub(in crate::mcp) fn destination(&self, url: &str) -> String {
        #[cfg(test)]
        if let Some(address) = self.mock {
            return format!("http://{address}{}", Url::parse(url).unwrap().path());
        }
        url.to_owned()
    }

    async fn metadata<T: DeserializeOwned>(
        &self,
        client: &Client,
        candidates: Vec<String>,
    ) -> Result<T> {
        for candidate in candidates {
            endpoint(&candidate)?;
            let response = client
                .get(self.destination(&candidate))
                .send()
                .await
                .map_err(|_| anyhow!(NETWORK_ERROR))?;
            if response.status() == StatusCode::NOT_FOUND {
                continue;
            }
            return decode(response).await;
        }
        bail!("This connector does not publish sign-in information")
    }

    pub(super) async fn discover(
        &self,
        scope: &Scope,
        callback: String,
        state: &str,
        confirm: Option<&ConnectorOrigins>,
    ) -> Result<(ConnectorSignIn, Option<Authorization>)> {
        let client = client()?;
        let url = endpoint(&scope.resource)?;
        let response = client
            .get(self.destination(&scope.resource))
            .header(header::ACCEPT, "text/event-stream")
            .send()
            .await
            .map_err(|_| anyhow!(NETWORK_ERROR))?;
        ensure!(
            !response.status().is_redirection(),
            "The connector redirected sign-in"
        );
        let mut scope_hint = challenge(&response, "scope");
        let mut locations = Vec::new();
        if let Some(location) = challenge(&response, "resource_metadata") {
            locations.push(location);
        } else {
            let base = format!(
                "{}/.well-known/oauth-protected-resource",
                url.origin().ascii_serialization()
            );
            if url.path() != "/" {
                locations.push(format!("{base}{}", url.path()));
            }
            locations.push(base);
        }
        drop(response);
        let resource: Resource = self.metadata(&client, locations).await?;
        ensure!(
            resource.resource == scope.resource,
            "The connector named a different resource"
        );
        if scope_hint.is_none() && !resource.scopes_supported.is_empty() {
            scope_hint = Some(resource.scopes_supported.join(" "));
        }
        let issuer = resource.authorization_servers.first().context(INVALID)?;
        let base = endpoint(issuer)?;
        let origin = base.origin().ascii_serialization();
        let path = if base.path() == "/" { "" } else { base.path() };
        let mut locations = vec![
            format!("{origin}/.well-known/oauth-authorization-server{path}"),
            format!("{origin}/.well-known/openid-configuration{path}"),
        ];
        if !path.is_empty() {
            locations.push(format!(
                "{origin}{}/.well-known/openid-configuration",
                path.trim_end_matches('/')
            ));
        }
        let metadata: AuthorizationServer = self.metadata(&client, locations).await?;
        ensure!(&metadata.issuer == issuer, "The sign-in issuer changed");
        ensure!(
            metadata.authorization_response_iss_parameter_supported,
            "The sign-in server must support issuer identification (RFC 9207)"
        );
        ensure!(
            metadata
                .code_challenge_methods_supported
                .iter()
                .any(|s| s == "S256"),
            "The sign-in server does not support PKCE S256"
        );
        let mut link = endpoint(&metadata.authorization_endpoint)?;
        endpoint(&metadata.token_endpoint)?;
        if let Some(revocation) = &metadata.revocation_endpoint {
            endpoint(revocation)?;
        }
        let registration = endpoint(
            metadata
                .registration_endpoint
                .as_deref()
                .context("The sign-in server does not offer public client registration")?,
        )?;
        let origins = ConnectorOrigins {
            resource_origin: url.origin().ascii_serialization(),
            issuer_origin: origin,
        };
        if let Some(confirmed) = confirm {
            ensure!(
                confirmed == &origins,
                "The sign-in addresses changed. Start again."
            );
        } else if origins.resource_origin != origins.issuer_origin {
            return Ok((
                ConnectorSignIn {
                    origins,
                    link: None,
                },
                None,
            ));
        }
        if let Some(url::Host::Domain(host)) = link.host() {
            #[cfg(test)]
            let host = if self.mock.is_some() {
                None
            } else {
                Some(host)
            };
            #[cfg(not(test))]
            let host = Some(host);
            if let Some(host) = host {
                tokio::time::timeout(Duration::from_secs(10), public_addresses(host))
                    .await
                    .map_err(|_| anyhow!(NETWORK_ERROR))?
                    .map_err(|_| anyhow!("Sign-in needs a public address"))?;
            }
        }
        let response = client
            .post(self.destination(registration.as_str()))
            .json(&json!({
                "client_name": "Code Goblins", "application_type": "native",
                "redirect_uris": [&callback], "token_endpoint_auth_method": "none",
                "grant_types": ["authorization_code", "refresh_token"], "response_types": ["code"]
            }))
            .send()
            .await
            .map_err(|_| anyhow!(NETWORK_ERROR))?;
        ensure!(
            response.status().is_success(),
            "The sign-in server refused public client registration"
        );
        let registered: Registration = decode(response).await?;
        ensure!(
            registered.client_secret.is_none()
                && !registered.client_id.is_empty()
                && registered
                    .token_endpoint_auth_method
                    .as_deref()
                    .is_none_or(|method| method == "none")
                && registered.redirect_uris == [callback.as_str()],
            INVALID
        );
        let verifier = random()?;
        link.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", &registered.client_id)
            .append_pair("redirect_uri", &callback)
            .append_pair("resource", &scope.resource)
            .append_pair("state", state)
            .append_pair(
                "code_challenge",
                &URL_SAFE_NO_PAD.encode(Sha256::digest(&verifier)),
            )
            .append_pair("code_challenge_method", "S256");
        if let Some(scopes) = scope_hint {
            link.query_pairs_mut().append_pair("scope", &scopes);
        }
        Ok((
            ConnectorSignIn {
                origins,
                link: Some(link.to_string()),
            },
            Some(Authorization {
                callback,
                verifier,
                issuer: metadata.issuer,
                revocation_endpoint: metadata.revocation_endpoint,
                client_id: registered.client_id,
                token_endpoint: metadata.token_endpoint,
            }),
        ))
    }

    pub(super) async fn revoke(&self, grant: &Grant, replacement: Option<&Grant>) -> Result<()> {
        let address = grant
            .revocation_endpoint
            .as_deref()
            .context("The provider does not offer revocation")?;
        endpoint(address)?;
        let client = client()?;
        let mut succeeded = true;
        for (token, hint) in grant
            .refresh
            .iter()
            .map(|token| (token, "refresh_token"))
            .chain([(&grant.access, "access_token")])
        {
            if replacement
                .is_some_and(|new| new.access == *token || new.refresh.as_ref() == Some(token))
            {
                continue;
            }
            let body = url::form_urlencoded::Serializer::new(String::new())
                .append_pair("client_id", &grant.client_id)
                .append_pair("token_type_hint", hint)
                .append_pair("token", token)
                .finish();
            let result = client
                .post(self.destination(address))
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(body)
                .send()
                .await;
            succeeded &= result.is_ok_and(|response| response.status() == StatusCode::OK);
        }
        ensure!(succeeded, "The provider did not confirm revocation");
        Ok(())
    }

    pub(super) async fn exchange(&self, grant: &mut Grant, flow: &[(&str, &str)]) -> Result<()> {
        endpoint(&grant.token_endpoint)?;
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(flow.iter().copied())
            .append_pair("client_id", &grant.client_id)
            .append_pair("resource", &grant.resource)
            .finish();
        let sent = now_ms();
        let response = client()?
            .post(self.destination(&grant.token_endpoint))
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(body)
            .send()
            .await
            .map_err(|_| anyhow!(NETWORK_ERROR))?;
        let tokens: Tokens = decode(response).await?;
        ensure!(
            tokens.token_type.eq_ignore_ascii_case("bearer")
                && tokens.access_token.is_single_word(),
            INVALID
        );
        ensure!(
            tokens
                .resource
                .as_ref()
                .is_none_or(|value| value == &grant.resource)
                && tokens
                    .iss
                    .as_ref()
                    .is_none_or(|value| value == &grant.issuer)
                && tokens
                    .aud
                    .as_ref()
                    .is_none_or(|aud| aud == &grant.resource || aud == &json!([grant.resource])),
            "The sign-in server returned a token for a different resource or issuer"
        );
        grant.access = tokens.access_token.as_child_value().to_owned();
        if let Some(refresh) = tokens.refresh_token {
            grant.refresh = Some(refresh.as_child_value().to_owned());
        }
        grant.expires = tokens.expires_in.map(|seconds| {
            sent.saturating_add(i64::try_from(seconds.saturating_mul(1000)).unwrap_or(i64::MAX))
        });
        ensure!(
            grant.expires.is_none_or(|expiry| expiry > now_ms()),
            "The connector returned an expired token"
        );
        Ok(())
    }
}
