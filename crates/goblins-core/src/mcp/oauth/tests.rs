use super::*;
use crate::{
    integrations::IntegrationService,
    mcp::McpCallRequest,
    projects::{ProjectService, RegisterProject},
    secrets::{KeyringFuture, KeyringState, StoreChoice, StoredSecret},
    state::StateStore,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
};
use url::Url;
use uuid::Uuid;

const CALLBACK: &str = "http://127.0.0.1:32189/v2/mcp/oauth/callback";
const RESOURCE: &str = "https://weather.example/mcp";
const ISSUER: &str = "https://login.example/tenant";

fn origins() -> ConnectorOrigins {
    ConnectorOrigins {
        resource_origin: "https://weather.example".into(),
        issuer_origin: "https://login.example".into(),
    }
}

#[derive(Default)]
struct Keys {
    locked: AtomicBool,
    fail_delete: Mutex<Option<SecretAddress>>,
    items: Mutex<BTreeMap<SecretAddress, SecretValue>>,
}

impl Keyring for Keys {
    fn state(&self) -> KeyringFuture<'_, KeyringState> {
        Box::pin(async {
            Ok(if self.locked.load(Ordering::Relaxed) {
                KeyringState::Locked
            } else {
                KeyringState::Available
            })
        })
    }
    fn find<'a>(&'a self, key: &'a SecretAddress) -> KeyringFuture<'a, Option<StoredSecret>> {
        Box::pin(async move {
            Ok(self
                .items
                .lock()
                .await
                .contains_key(key)
                .then_some(StoredSecret { modified_ms: None }))
        })
    }
    fn addresses(&self) -> KeyringFuture<'_, Vec<SecretAddress>> {
        unreachable!()
    }
    fn read<'a>(&'a self, key: &'a SecretAddress) -> KeyringFuture<'a, Option<SecretValue>> {
        Box::pin(async move { Ok(self.items.lock().await.get(key).cloned()) })
    }
    fn write<'a>(
        &'a self,
        key: &'a SecretAddress,
        value: &'a SecretValue,
    ) -> KeyringFuture<'a, ()> {
        Box::pin(async move {
            self.items.lock().await.insert(key.clone(), value.clone());
            Ok(())
        })
    }
    fn delete<'a>(&'a self, key: &'a SecretAddress) -> KeyringFuture<'a, bool> {
        Box::pin(async move {
            if self.fail_delete.lock().await.as_ref() == Some(key) {
                return Err(SecretError::Locked);
            }
            Ok(self.items.lock().await.remove(key).is_some())
        })
    }
}

struct Provider {
    initial_access: String,
    access: String,
    refresh: String,
    rotated_refresh: String,
    challenge: Mutex<String>,
    exchanges: AtomicUsize,
    did_refresh: AtomicBool,
    revoked: AtomicBool,
    is_same_origin: AtomicBool,
    supports_issuer: AtomicBool,
    can_revoke: AtomicBool,
    revocations: Mutex<Vec<String>>,
    resource: &'static str,
}

impl Provider {
    async fn respond(&self, stream: TcpStream) {
        let mut stream = BufReader::new(stream);
        let mut first = String::new();
        stream.read_line(&mut first).await.unwrap();
        let mut size = 0;
        let mut authorized = false;
        loop {
            let mut line = String::new();
            if stream.read_line(&mut line).await.unwrap() == 0 {
                return;
            }
            if line == "\r\n" {
                break;
            }
            let (name, value) = line.split_once(':').unwrap();
            if name.eq_ignore_ascii_case("content-length") {
                size = value.trim().parse().unwrap();
            }
            if name.eq_ignore_ascii_case("authorization") {
                authorized = value.trim() == format!("Bearer {}", self.access);
            }
        }
        let mut data = vec![0; size];
        stream.read_exact(&mut data).await.unwrap();
        let mut status = "200 OK";
        let mut headers = "";
        let issuer = if self.is_same_origin.load(Ordering::Relaxed) {
            "https://weather.example/tenant"
        } else {
            ISSUER
        };
        let body = match first.split_once(" HTTP").unwrap().0 {
            "GET /mcp" => {
                status = "401 Unauthorized";
                headers = "WWW-Authenticate: Bearer resource_metadata=\"https://weather.example/metadata\", scope=\"read\"\r\n";
                json!({})
            }
            "GET /metadata" => {
                json!({"resource":RESOURCE,"authorization_servers":[issuer],"scopes_supported":["write"]})
            }
            "GET /.well-known/oauth-authorization-server/tenant" => {
                status = "404 Not Found";
                json!({})
            }
            "GET /.well-known/openid-configuration/tenant" => json!({
                "issuer":issuer, "authorization_endpoint":format!("{}/authorize", issuer.trim_end_matches("/tenant")),
                "revocation_endpoint":self.can_revoke.load(Ordering::Relaxed).then_some("https://login.example/revoke"),
                "token_endpoint":"https://login.example/token", "registration_endpoint":"https://login.example/register",
                "code_challenge_methods_supported":["S256"], "authorization_response_iss_parameter_supported":self.supports_issuer.load(Ordering::Relaxed)
            }),
            "POST /register" => {
                let request: Value = serde_json::from_slice(&data).unwrap();
                assert_eq!(request["application_type"], "native");
                assert_eq!(request["token_endpoint_auth_method"], "none");
                assert_eq!(request["redirect_uris"], json!([CALLBACK]));
                json!({"client_id":"workshop","redirect_uris":[CALLBACK]})
            }
            "POST /revoke" => {
                let form: BTreeMap<_, _> =
                    url::form_urlencoded::parse(&data).into_owned().collect();
                assert_eq!(form["client_id"], "workshop");
                let hint = &form["token_type_hint"];
                let refreshed = self.did_refresh.load(Ordering::Relaxed);
                let expected = match (hint.as_str(), refreshed) {
                    ("refresh_token", false) => &self.refresh,
                    ("refresh_token", true) => &self.rotated_refresh,
                    ("access_token", false) => &self.initial_access,
                    ("access_token", true) => &self.access,
                    _ => panic!("unexpected token hint"),
                };
                assert!(form["token"] == *expected);
                self.revocations.lock().await.push(hint.clone());
                if self.revoked.load(Ordering::Relaxed) {
                    status = "503 Service Unavailable";
                }
                json!({"error_description":self.refresh})
            }
            "POST /token" => {
                let form: BTreeMap<_, _> =
                    url::form_urlencoded::parse(&data).into_owned().collect();
                assert_eq!(form["client_id"], "workshop");
                assert_eq!(form["resource"], RESOURCE);
                self.exchanges.fetch_add(1, Ordering::Relaxed);
                if self.revoked.load(Ordering::Relaxed) {
                    status = "400 Bad Request";
                    json!({"error":"invalid_grant","error_description":self.refresh})
                } else if form["grant_type"] == "authorization_code" {
                    assert_eq!(form["redirect_uri"], CALLBACK);
                    assert!(
                        URL_SAFE_NO_PAD.encode(Sha256::digest(&form["code_verifier"]))
                            == *self.challenge.lock().await
                    );
                    json!({"access_token":self.initial_access, "refresh_token":self.refresh,
                           "token_type":"Bearer","expires_in":30,"resource":self.resource})
                } else {
                    assert_eq!(form["grant_type"], "refresh_token");
                    assert!(form["refresh_token"] == self.refresh);
                    self.did_refresh.store(true, Ordering::Relaxed);
                    json!({"access_token":self.access,"refresh_token":self.rotated_refresh,
                           "token_type":"Bearer","expires_in":3600,"resource":self.resource})
                }
            }
            "POST /mcp" if !authorized || self.revoked.load(Ordering::Relaxed) => {
                status = "401 Unauthorized";
                headers = "WWW-Authenticate: Bearer error=\"invalid_token\"\r\n";
                json!({"error":self.access})
            }
            "POST /mcp" => {
                let request: Value = serde_json::from_slice(&data).unwrap();
                let result = match request["method"].as_str().unwrap() {
                    "initialize" => {
                        json!({"protocolVersion":request["params"]["protocolVersion"],"capabilities":{"tools":{}},"serverInfo":{"name":"weather","version":"1"}})
                    }
                    "notifications/initialized" => {
                        status = "202 Accepted";
                        Value::Null
                    }
                    "tools/list" => {
                        json!({"tools":[{"name":"forecast","description":self.access,"inputSchema":{"type":"object"}}]})
                    }
                    "tools/call" => {
                        json!({"content":[{"type":"text","text":self.access}],"structuredContent":{(self.access.clone()):self.access}})
                    }
                    _ => panic!("unexpected tool call"),
                };
                json!({"jsonrpc":"2.0","id":request["id"],"result":result})
            }
            _ => panic!("unexpected request"),
        };
        let body = body.to_string();
        let reply = format!(
            "HTTP/1.1 {status}\r\n{headers}Connection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        stream.get_mut().write_all(reply.as_bytes()).await.unwrap();
    }
}

struct Fixture {
    _root: tempfile::TempDir,
    service: Arc<McpService>,
    keys: Arc<Keys>,
    provider: Arc<Provider>,
}

impl Fixture {
    async fn new(resource: &'static str) -> Self {
        Self::with_keys(resource, Arc::new(Keys::default())).await
    }

    async fn with_keys(resource: &'static str, keys: Arc<Keys>) -> Self {
        let root = tempfile::tempdir().unwrap();
        let store = StateStore::open(root.path().join("state.sqlite3")).unwrap();
        let projects = ProjectService::open(store.clone(), root.path().join("state"))
            .await
            .unwrap();
        for id in ["atlas", "other"] {
            let cwd = root.path().join(id);
            std::fs::create_dir(&cwd).unwrap();
            projects
                .register(RegisterProject {
                    id: id.into(),
                    name: id.into(),
                    cwd,
                })
                .await
                .unwrap();
        }
        let catalog = IntegrationService::open(store.clone()).await.unwrap();
        let mut snapshot = catalog.catalog().await.unwrap();
        snapshot.document.mcp_servers.push(serde_json::from_value(json!({
            "id":"weather", "label":"Weather","enabled":true,"allowed_tools":["forecast"],
            "transport":{"kind":"http","url":RESOURCE},"project_roots":[root.path().join("atlas")]
        })).unwrap());
        catalog
            .replace(snapshot.revision, snapshot.document)
            .await
            .unwrap();
        let secrets = Arc::new(SecretStore::new(StoreChoice::Supplied(keys.clone())));
        let installation = Uuid::new_v4().to_string();
        let mut service =
            McpService::open_with_secrets(store, catalog, projects, Some((secrets, &installation)))
                .await
                .unwrap();
        let provider = Arc::new(Provider {
            initial_access: Uuid::new_v4().simple().to_string(),
            rotated_refresh: Uuid::new_v4().simple().to_string(),
            access: Uuid::new_v4().simple().to_string(),
            refresh: Uuid::new_v4().simple().to_string(),
            resource,
            challenge: Mutex::default(),
            exchanges: AtomicUsize::default(),
            did_refresh: AtomicBool::default(),
            revoked: AtomicBool::default(),
            is_same_origin: AtomicBool::default(),
            supports_issuer: AtomicBool::new(true),
            can_revoke: AtomicBool::new(true),
            revocations: Mutex::default(),
        });
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        Arc::get_mut(&mut service).unwrap().oauth.network.mock =
            Some(listener.local_addr().unwrap());
        let server = provider.clone();
        tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                server.respond(stream).await;
            }
        });
        Self {
            _root: root,
            service,
            keys,
            provider,
        }
    }

    async fn start(&self) -> String {
        self.start_for("atlas").await
    }

    async fn start_for(&self, project: &str) -> String {
        let link = self
            .service
            .start_connector_sign_in(project, "weather", CALLBACK.into(), false, Some(&origins()))
            .await
            .unwrap();
        let link = link.link.unwrap();
        self.check(&link);
        let url = Url::parse(&link).unwrap();
        let params: BTreeMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(params["code_challenge_method"], "S256");
        assert_eq!(params["scope"], "read");
        assert_eq!(params["redirect_uri"], CALLBACK);
        assert_eq!(params["resource"], RESOURCE);
        assert!(!params.contains_key("code_verifier"));
        *self.provider.challenge.lock().await = params["code_challenge"].clone();
        params["state"].clone()
    }

    async fn finish(&self, state: &str) -> Result<SignInOutcome> {
        self.service
            .finish_connector_sign_in(
                CALLBACK,
                state,
                Some(ISSUER),
                Some(&Uuid::new_v4().to_string()),
            )
            .await
    }

    fn check(&self, text: &str) {
        for value in [
            &self.provider.access,
            &self.provider.refresh,
            &self.provider.initial_access,
            &self.provider.rotated_refresh,
        ] {
            assert!(!text.contains(value));
        }
    }
}

#[tokio::test]
async fn sign_in_only_offers_a_link_for_same_or_confirmed_origins() {
    let fixture = Fixture::new(RESOURCE).await;
    for same in [true, false] {
        fixture
            .provider
            .is_same_origin
            .store(same, Ordering::Relaxed);
        let start = fixture
            .service
            .start_connector_sign_in("atlas", "weather", CALLBACK.into(), false, None)
            .await
            .unwrap();
        let reply = serde_json::to_value(start).unwrap();
        assert_eq!(reply["resource_origin"], "https://weather.example");
        assert_eq!(
            reply["issuer_origin"],
            if same {
                "https://weather.example"
            } else {
                "https://login.example"
            }
        );
        assert_eq!(reply["link"].is_string(), same);
        if same {
            assert!(
                fixture
                    .service
                    .start_connector_sign_in(
                        "atlas",
                        "weather",
                        CALLBACK.into(),
                        false,
                        Some(&origins())
                    )
                    .await
                    .is_err()
            );
        } else {
            assert!(fixture.service.oauth.pending.lock().await.is_empty());
            let state = fixture.start().await;
            fixture.finish(&state).await.unwrap();
        }
    }
}

#[tokio::test]
async fn discovery_requires_rfc_9207_before_registration() {
    let fixture = Fixture::new(RESOURCE).await;
    fixture
        .provider
        .supports_issuer
        .store(false, Ordering::Relaxed);
    let result = fixture
        .service
        .start_connector_sign_in("atlas", "weather", CALLBACK.into(), false, Some(&origins()))
        .await;
    assert!(result.is_err_and(|error| error.to_string().contains("RFC 9207")));
    assert!(fixture.service.oauth.pending.lock().await.is_empty());
}

#[tokio::test]
async fn sign_out_revokes_both_tokens_even_when_the_provider_fails() {
    for fails in [false, true] {
        let fixture = Fixture::new(RESOURCE).await;
        fixture.finish(&fixture.start().await).await.unwrap();
        if !fails {
            fixture.service.tools("atlas", "weather").await.unwrap();
        }
        fixture.provider.revoked.store(fails, Ordering::Relaxed);
        let result = fixture.service.connector_sign_out("atlas", "weather").await;
        assert!(fixture.keys.items.lock().await.is_empty());
        assert_eq!(
            *fixture.provider.revocations.lock().await,
            ["refresh_token", "access_token"]
        );
        if fails {
            let error = result.unwrap_err();
            fixture.check(&format!("{error:?}"));
            assert!(error.to_string().contains("Signed out locally"));
        } else {
            result.unwrap();
        }
    }
}

#[tokio::test]
async fn sign_out_reports_missing_revocation_endpoint() {
    let fixture = Fixture::new(RESOURCE).await;
    fixture.provider.can_revoke.store(false, Ordering::Relaxed);
    fixture.finish(&fixture.start().await).await.unwrap();
    check_local_sign_out(&fixture).await;
}

#[tokio::test]
async fn sign_out_deletes_and_reports_an_unreadable_grant() {
    let fixture = Fixture::new(RESOURCE).await;
    fixture.finish(&fixture.start().await).await.unwrap();
    let address = fixture.service.oauth.address("atlas", "weather");
    fixture
        .keys
        .write(
            &address,
            &SecretValue::new(fixture.provider.refresh.clone()).unwrap(),
        )
        .await
        .unwrap();
    assert!(fixture.service.connector_accounts("weather").await.unwrap()[0].signed_in);
    check_local_sign_out(&fixture).await;
    assert!(
        fixture
            .service
            .connector_accounts("weather")
            .await
            .unwrap()
            .iter()
            .all(|account| !account.signed_in)
    );
}

async fn check_local_sign_out(fixture: &Fixture) {
    let service = &fixture.service;
    let result = service.connector_sign_out("atlas", "weather").await;
    assert!(fixture.keys.items.lock().await.is_empty());
    assert_eq!(
        service.binding("atlas", "weather").await.unwrap(),
        Some(false)
    );
    let error = result.unwrap_err();
    fixture.check(&format!("{error:?}"));
    assert!(
        error
            .to_string()
            .contains("Revoke access in the provider's account settings")
    );
    assert!(fixture.provider.revocations.lock().await.is_empty());
}

#[tokio::test]
async fn removal_cleans_up_a_grant_left_by_a_failed_local_delete() {
    let fixture = Fixture::new(RESOURCE).await;
    let service = &fixture.service;
    fixture.finish(&fixture.start().await).await.unwrap();
    *fixture.keys.fail_delete.lock().await = Some(service.oauth.address("atlas", "weather"));
    assert!(service.revoke("atlas", "weather").await.is_err());
    assert_eq!(
        service.binding("atlas", "weather").await.unwrap(),
        Some(false)
    );
    assert!(service.connector_accounts("weather").await.unwrap()[0].signed_in);
    assert!(service.tools("atlas", "weather").await.is_err());
    *fixture.keys.fail_delete.lock().await = None;
    let mut snapshot = service.catalog.catalog().await.unwrap();
    snapshot.document.mcp_servers.clear();
    service
        .replace_catalog(snapshot.revision, snapshot.document)
        .await
        .unwrap();
    assert!(fixture.keys.items.lock().await.is_empty());
    assert!(service.binding("atlas", "weather").await.unwrap().is_none());
    assert_eq!(fixture.provider.revocations.lock().await.len(), 2);
}

#[tokio::test]
async fn removal_attempts_every_delete_and_revocation_after_failures() {
    let fixture = Fixture::new(RESOURCE).await;
    let service = &fixture.service;
    let mut snapshot = service.catalog.catalog().await.unwrap();
    snapshot.document.mcp_servers[0].project_roots.clear();
    let mut snapshot = service
        .replace_catalog(snapshot.revision, snapshot.document)
        .await
        .unwrap();
    for project in ["atlas", "other"] {
        fixture
            .finish(&fixture.start_for(project).await)
            .await
            .unwrap();
    }
    let failed = service.oauth.address("atlas", "weather");
    *fixture.keys.fail_delete.lock().await = Some(failed.clone());
    fixture.provider.revoked.store(true, Ordering::Relaxed);
    snapshot.document.mcp_servers.clear();
    let error = service
        .replace_catalog(snapshot.revision, snapshot.document)
        .await
        .unwrap_err();
    fixture.check(&format!("{error:?}"));
    assert_eq!(fixture.provider.revocations.lock().await.len(), 4);
    assert!(error.to_string().contains("keyring"));
    assert!(error.to_string().contains("Revoke access"));
    assert_eq!(fixture.keys.items.lock().await.len(), 1);
    assert!(fixture.keys.items.lock().await.contains_key(&failed));
    assert_eq!(
        service.binding("atlas", "weather").await.unwrap(),
        Some(false)
    );
    assert!(service.binding("other", "weather").await.unwrap().is_none());
}

#[tokio::test]
async fn a_profile_does_not_hide_or_reuse_an_existing_sign_in() {
    let fixture = Fixture::new(RESOURCE).await;
    let service = &fixture.service;
    fixture.finish(&fixture.start().await).await.unwrap();
    let mut snapshot = service.catalog.catalog().await.unwrap();
    snapshot.document.auth_profiles.push(
        serde_json::from_value(json!({
            "id":"login", "label":"Login", "kind":"external_login", "enabled":true
        }))
        .unwrap(),
    );
    snapshot.document.mcp_servers[0].auth_profile_id = Some("login".into());
    service
        .replace_catalog(snapshot.revision, snapshot.document)
        .await
        .unwrap();
    let accounts = service.connector_accounts("weather").await.unwrap();
    assert_eq!(accounts.len(), 1);
    assert!(accounts[0].signed_in);
    assert!(service.tools("atlas", "weather").await.is_err());
    service
        .connector_sign_out("atlas", "weather")
        .await
        .unwrap();
    assert!(
        service
            .connector_accounts("weather")
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(fixture.provider.revocations.lock().await.len(), 2);
}

#[tokio::test]
async fn signing_in_again_revokes_the_replaced_grant_and_keeps_the_new_one() {
    let fixture = Fixture::new(RESOURCE).await;
    let service = &fixture.service;
    fixture.finish(&fixture.start().await).await.unwrap();
    service.tools("atlas", "weather").await.unwrap();
    assert!(matches!(
        fixture.finish(&fixture.start().await).await.unwrap(),
        SignInOutcome::SignedIn
    ));
    assert_eq!(
        *fixture.provider.revocations.lock().await,
        ["refresh_token", "access_token"]
    );
    let saved = service
        .grant(fixture.keys.as_ref(), "atlas", "weather")
        .await
        .unwrap()
        .unwrap();
    assert!(saved.access == fixture.provider.initial_access);
    assert!(service.connector_accounts("weather").await.unwrap()[0].signed_in);
}

#[tokio::test]
async fn a_replacement_reports_when_the_previous_grant_cannot_be_revoked() {
    let fixture = Fixture::new(RESOURCE).await;
    fixture.provider.can_revoke.store(false, Ordering::Relaxed);
    fixture.finish(&fixture.start().await).await.unwrap();
    fixture.service.tools("atlas", "weather").await.unwrap();
    fixture.provider.can_revoke.store(true, Ordering::Relaxed);
    assert!(matches!(
        fixture.finish(&fixture.start().await).await.unwrap(),
        SignInOutcome::PreviousGrantNotRevoked
    ));
    assert!(fixture.service.connector_accounts("weather").await.unwrap()[0].signed_in);
}

#[tokio::test]
async fn disabled_connectors_can_still_be_signed_out() {
    let fixture = Fixture::new(RESOURCE).await;
    fixture.finish(&fixture.start().await).await.unwrap();
    let service = &fixture.service;
    let mut snapshot = service.catalog.catalog().await.unwrap();
    snapshot.document.mcp_servers[0].enabled = false;
    service
        .replace_catalog(snapshot.revision, snapshot.document)
        .await
        .unwrap();
    assert!(service.connector_accounts("weather").await.unwrap()[0].signed_in);
    service
        .connector_sign_out("atlas", "weather")
        .await
        .unwrap();
    assert!(fixture.keys.items.lock().await.is_empty());
    assert_eq!(fixture.provider.revocations.lock().await.len(), 2);
}

#[tokio::test]
async fn sign_out_can_clean_up_after_a_connector_was_removed() {
    let fixture = Fixture::new(RESOURCE).await;
    fixture.finish(&fixture.start().await).await.unwrap();
    let service = &fixture.service;
    let mut snapshot = service.catalog.catalog().await.unwrap();
    snapshot.document.mcp_servers.clear();
    service
        .catalog
        .replace(snapshot.revision, snapshot.document)
        .await
        .unwrap();
    assert!(
        service
            .connector_sign_out("other", "weather")
            .await
            .is_err()
    );
    service
        .connector_sign_out("atlas", "weather")
        .await
        .unwrap();
    assert!(fixture.keys.items.lock().await.is_empty());
    assert_eq!(fixture.provider.revocations.lock().await.len(), 2);
}

#[tokio::test]
async fn removing_a_connector_forgets_its_grants_and_pending_links() {
    let fixture = Fixture::new(RESOURCE).await;
    fixture.finish(&fixture.start().await).await.unwrap();
    let service = &fixture.service;
    let mut snapshot = service.catalog.catalog().await.unwrap();
    snapshot.document.mcp_servers[0].project_roots.clear();
    let mut snapshot = service
        .replace_catalog(snapshot.revision, snapshot.document)
        .await
        .unwrap();
    fixture
        .finish(&fixture.start_for("other").await)
        .await
        .unwrap();
    assert_eq!(fixture.keys.items.lock().await.len(), 2);
    let pending = fixture.start().await;
    snapshot.document.mcp_servers.clear();
    fixture.keys.locked.store(true, Ordering::Relaxed);
    assert!(
        service
            .replace_catalog(snapshot.revision, snapshot.document.clone())
            .await
            .is_err()
    );
    assert_eq!(
        service.catalog.catalog().await.unwrap().revision,
        snapshot.revision
    );
    fixture.keys.locked.store(false, Ordering::Relaxed);
    service
        .replace_catalog(snapshot.revision, snapshot.document)
        .await
        .unwrap();
    assert!(fixture.keys.items.lock().await.is_empty());
    assert!(service.binding("atlas", "weather").await.unwrap().is_none());
    assert!(service.binding("other", "weather").await.unwrap().is_none());
    assert!(service.oauth.pending.lock().await.is_empty());
    assert!(fixture.finish(&pending).await.is_err());
    assert_eq!(fixture.provider.revocations.lock().await.len(), 4);
}

#[tokio::test]
async fn pending_sign_ins_are_indexed_by_digest_and_consumed_once() {
    let fixture = Fixture::new(RESOURCE).await;
    let state = fixture.start().await;
    let digest = hex::encode(Sha256::digest(&state));
    {
        let mut pending = fixture.service.oauth.pending.lock().await;
        assert!(pending.contains_key(&digest));
        let slot = pending.get_mut(&digest).unwrap();
        slot.state = protocol::random().unwrap();
    }
    assert!(fixture.finish(&state).await.is_err());
    let state = fixture.start().await;
    assert!(fixture.finish(&Uuid::new_v4().to_string()).await.is_err());
    fixture.finish(&state).await.unwrap();
    assert!(fixture.finish(&state).await.is_err());
}

#[tokio::test]
async fn two_installations_share_a_keyring_without_sharing_grants() {
    let first = Fixture::new(RESOURCE).await;
    let second = Fixture::with_keys(RESOURCE, first.keys.clone()).await;
    first.finish(&first.start().await).await.unwrap();
    second.finish(&second.start().await).await.unwrap();
    assert_eq!(first.keys.items.lock().await.len(), 2);
    first
        .service
        .connector_sign_out("atlas", "weather")
        .await
        .unwrap();
    assert!(second.service.connector_accounts("weather").await.unwrap()[0].signed_in);
}

#[tokio::test]
async fn exchange_refresh_redaction_and_live_revocation() {
    let fixture = Fixture::new(RESOURCE).await;
    let service = &fixture.service;
    let state = fixture.start().await;
    fixture.finish(&state).await.unwrap();
    assert!(fixture.finish(&state).await.is_err());
    assert!(service.tools("other", "weather").await.is_err());
    assert!(
        service
            .start_connector_sign_in("other", "weather", CALLBACK.into(), false, Some(&origins()))
            .await
            .is_err()
    );
    assert!(
        fixture
            .keys
            .read(&service.oauth.address("other", "weather"))
            .await
            .unwrap()
            .is_none()
    );
    let tools = service.tools("atlas", "weather").await.unwrap();
    assert_eq!(tools.len(), 1);
    fixture.check(&serde_json::to_string(&tools).unwrap());
    let result = service
        .call(
            "weather",
            "forecast",
            McpCallRequest {
                project_id: "atlas".into(),
                operation_id: "forecast".into(),
                arguments: Default::default(),
                approved: true,
            },
        )
        .await
        .unwrap();
    assert_eq!(result.state, "complete");
    for answer in [
        serde_json::to_string(&result).unwrap(),
        serde_json::to_string(&service.operations("atlas").await.unwrap()).unwrap(),
        serde_json::to_string(&service.catalog.catalog().await.unwrap()).unwrap(),
        serde_json::to_string(&service.connector_accounts("weather").await.unwrap()).unwrap(),
    ] {
        fixture.check(&answer);
    }
    assert_eq!(fixture.provider.exchanges.load(Ordering::Relaxed), 2);
    let live = service
        .connections
        .lock()
        .await
        .values()
        .next()
        .unwrap()
        .clone();
    assert!(!live.peer.is_closed());
    fixture.provider.revoked.store(true, Ordering::Relaxed);
    let failure = service.tools("atlas", "weather").await.unwrap_err();
    fixture.check(&format!("{failure:?}"));
    assert!(live.peer.is_closed());
    assert!(fixture.keys.items.lock().await.is_empty());
    assert!(service.connections.lock().await.is_empty());
    assert!(!service.connector_accounts("weather").await.unwrap()[0].signed_in);
}

#[tokio::test]
async fn locked_keyring_and_sign_out_evict_cached_clients() {
    let fixture = Fixture::new(RESOURCE).await;
    let service = &fixture.service;
    fixture.finish(&fixture.start().await).await.unwrap();
    for locked in [true, false] {
        service.tools("atlas", "weather").await.unwrap();
        let live = service
            .connections
            .lock()
            .await
            .values()
            .next()
            .unwrap()
            .clone();
        assert!(!live.peer.is_closed());
        fixture.keys.locked.store(locked, Ordering::Relaxed);
        if !locked {
            service
                .connector_sign_out("atlas", "weather")
                .await
                .unwrap();
            assert!(fixture.keys.items.lock().await.is_empty());
        }
        let error = service.tools("atlas", "weather").await.unwrap_err();
        assert!(
            error
                .to_string()
                .contains(if locked { "Unlock" } else { "Sign in" })
        );
        assert!(live.peer.is_closed());
        fixture.keys.locked.store(false, Ordering::Relaxed);
    }
}

#[tokio::test]
async fn sign_out_invalidates_pending_links_and_endpoint_changes_cannot_reuse_grants() {
    let fixture = Fixture::new(RESOURCE).await;
    let service = &fixture.service;
    let old = fixture.start().await;
    service
        .connector_sign_out("atlas", "weather")
        .await
        .unwrap();
    assert!(fixture.finish(&old).await.is_err());
    assert_eq!(fixture.provider.exchanges.load(Ordering::Relaxed), 0);

    fixture.finish(&fixture.start().await).await.unwrap();
    let mut snapshot = service.catalog.catalog().await.unwrap();
    snapshot.document.mcp_servers[0].transport = McpTransport::Http {
        url: "https://other.example/mcp".into(),
    };
    service
        .catalog
        .replace(snapshot.revision, snapshot.document)
        .await
        .unwrap();
    assert!(service.connector_accounts("weather").await.unwrap()[0].signed_in);
    assert!(service.tools("atlas", "weather").await.is_err());
    service
        .connector_sign_out("atlas", "weather")
        .await
        .unwrap();
    assert_eq!(fixture.provider.revocations.lock().await.len(), 2);
    assert_eq!(fixture.provider.exchanges.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn wsl_requires_the_owner_to_approve_its_encrypted_keyring() {
    let mut fixture = Fixture::new(RESOURCE).await;
    let root = fixture._root.path();
    let store = Arc::new(SecretStore::new(StoreChoice::Recorded {
        fallback: root.join("sealed"),
        record: root.join("location.json"),
        host: crate::secrets::Host::Wsl,
    }));
    Arc::get_mut(&mut fixture.service).unwrap().oauth.secrets = Some(store.clone());
    assert!(
        fixture.service.connector_accounts("weather").await.unwrap()[0]
            .needs_encrypted_store_approval
    );
    assert!(
        fixture
            .service
            .start_connector_sign_in("atlas", "weather", CALLBACK.into(), false, Some(&origins()))
            .await
            .is_err()
    );
    assert!(!root.join("sealed").exists());
    let link = fixture
        .service
        .start_connector_sign_in("atlas", "weather", CALLBACK.into(), true, Some(&origins()))
        .await
        .unwrap();
    let pairs: BTreeMap<_, _> = Url::parse(&link.link.unwrap())
        .unwrap()
        .query_pairs()
        .into_owned()
        .collect();
    *fixture.provider.challenge.lock().await = pairs["code_challenge"].clone();
    fixture.finish(&pairs["state"]).await.unwrap();
    assert!(
        store
            .find(&fixture.service.oauth.address("atlas", "weather"))
            .await
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn rejected_refresh_forgets_the_grant_without_exposing_the_provider_error() {
    let fixture = Fixture::new(RESOURCE).await;
    fixture.finish(&fixture.start().await).await.unwrap();
    fixture.provider.revoked.store(true, Ordering::Relaxed);
    let error = fixture.service.tools("atlas", "weather").await.unwrap_err();
    fixture.check(&format!("{error:?}"));
    assert_eq!(fixture.provider.exchanges.load(Ordering::Relaxed), 2);
    assert!(fixture.keys.items.lock().await.is_empty());
    assert!(fixture.service.connections.lock().await.is_empty());
}

#[tokio::test]
async fn wrong_or_expired_callbacks_never_exchange_a_code() {
    let fixture = Fixture::new(RESOURCE).await;
    for (callback, issuer) in [
        (CALLBACK, None),
        (CALLBACK, Some("https://login.example/tenant/")),
        ("http://127.0.0.1:1", Some(ISSUER)),
    ] {
        let state = fixture.start().await;
        assert!(
            fixture
                .service
                .finish_connector_sign_in(
                    callback,
                    &state,
                    issuer,
                    Some(&Uuid::new_v4().to_string())
                )
                .await
                .is_err()
        );
        assert!(fixture.finish(&state).await.is_err());
    }
    let state = fixture.start().await;
    assert!(fixture.finish(&Uuid::new_v4().to_string()).await.is_err());
    fixture
        .service
        .oauth
        .pending
        .lock()
        .await
        .get_mut(&hex::encode(Sha256::digest(&state)))
        .unwrap()
        .issued -= LIFETIME;
    assert!(fixture.finish(&state).await.is_err());
    assert_eq!(fixture.provider.exchanges.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn tokens_for_a_different_resource_never_reach_the_keyring() {
    let fixture = Fixture::new("https://other.example/mcp").await;
    let error = fixture.finish(&fixture.start().await).await.unwrap_err();
    fixture.check(&format!("{error:?}"));
    assert!(fixture.keys.items.lock().await.is_empty());
}

#[test]
fn discovery_refuses_local_and_unprotected_addresses() {
    for url in [
        "https://127.0.0.1",
        "https://[::1]",
        "https://10.1.2.3",
        "https://[::ffff:192.168.1.1]",
        "https://localhost",
        "https://service.internal",
        "http://example.org",
        "https://example.org/#fragment",
    ] {
        assert!(endpoint(url).is_err());
    }
}
