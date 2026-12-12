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

#[derive(Default)]
struct Keys {
    locked: AtomicBool,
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
    fn find<'a>(&'a self, _: &'a SecretAddress) -> KeyringFuture<'a, Option<StoredSecret>> {
        unreachable!()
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
        Box::pin(async move { Ok(self.items.lock().await.remove(key).is_some()) })
    }
}

struct Provider {
    access: String,
    refresh: String,
    challenge: Mutex<String>,
    exchanges: AtomicUsize,
    revoked: AtomicBool,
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
        let body = match first.split_once(" HTTP").unwrap().0 {
            "GET /mcp" => {
                status = "401 Unauthorized";
                headers = "WWW-Authenticate: Bearer resource_metadata=\"https://weather.example/metadata\", scope=\"read\"\r\n";
                json!({})
            }
            "GET /metadata" => {
                json!({"resource":RESOURCE,"authorization_servers":[ISSUER],"scopes_supported":["write"]})
            }
            "GET /.well-known/oauth-authorization-server/tenant" => {
                status = "404 Not Found";
                json!({})
            }
            "GET /.well-known/openid-configuration/tenant" => json!({
                "issuer":ISSUER, "authorization_endpoint":"https://login.example/authorize",
                "token_endpoint":"https://login.example/token", "registration_endpoint":"https://login.example/register",
                "code_challenge_methods_supported":["S256"], "authorization_response_iss_parameter_supported":true
            }),
            "POST /register" => {
                let request: Value = serde_json::from_slice(&data).unwrap();
                assert_eq!(request["application_type"], "native");
                assert_eq!(request["token_endpoint_auth_method"], "none");
                assert_eq!(request["redirect_uris"], json!([CALLBACK]));
                json!({"client_id":"workshop","redirect_uris":[CALLBACK]})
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
                    json!({"access_token":Uuid::new_v4().simple().to_string(), "refresh_token":self.refresh,
                           "token_type":"Bearer","expires_in":30,"resource":self.resource})
                } else {
                    assert_eq!(form["grant_type"], "refresh_token");
                    assert!(form["refresh_token"] == self.refresh);
                    json!({"access_token":self.access,"refresh_token":Uuid::new_v4().simple().to_string(),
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
        let keys = Arc::new(Keys::default());
        let secrets = Arc::new(SecretStore::new(StoreChoice::Supplied(keys.clone())));
        let mut service = McpService::open_with_secrets(store, catalog, projects, Some(secrets))
            .await
            .unwrap();
        let provider = Arc::new(Provider {
            access: Uuid::new_v4().simple().to_string(),
            refresh: Uuid::new_v4().simple().to_string(),
            resource,
            challenge: Mutex::default(),
            exchanges: AtomicUsize::default(),
            revoked: AtomicBool::default(),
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
        let link = self
            .service
            .start_connector_sign_in("atlas", "weather", CALLBACK.into(), false)
            .await
            .unwrap();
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

    async fn finish(&self, state: &str) -> Result<()> {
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
        assert!(!text.contains(&self.provider.access) && !text.contains(&self.provider.refresh));
    }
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
            .start_connector_sign_in("other", "weather", CALLBACK.into(), false)
            .await
            .is_err()
    );
    assert!(
        fixture
            .keys
            .read(&SecretAddress::connector("other", "weather"))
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
    assert!(!service.connector_accounts("weather").await.unwrap()[0].signed_in);
    assert!(service.tools("atlas", "weather").await.is_err());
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
            .start_connector_sign_in("atlas", "weather", CALLBACK.into(), false)
            .await
            .is_err()
    );
    assert!(!root.join("sealed").exists());
    let link = fixture
        .service
        .start_connector_sign_in("atlas", "weather", CALLBACK.into(), true)
        .await
        .unwrap();
    let pairs: BTreeMap<_, _> = Url::parse(&link)
        .unwrap()
        .query_pairs()
        .into_owned()
        .collect();
    *fixture.provider.challenge.lock().await = pairs["code_challenge"].clone();
    fixture.finish(&pairs["state"]).await.unwrap();
    assert!(
        store
            .find(&SecretAddress::connector("atlas", "weather"))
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
        .get_mut(&state)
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
