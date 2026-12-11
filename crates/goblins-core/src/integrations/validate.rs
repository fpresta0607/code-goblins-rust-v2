use super::types::*;
use serde::Deserialize;
use std::{
    collections::BTreeSet,
    path::{Component, Path, PathBuf},
    sync::OnceLock,
};

pub(super) const MAX_DOCUMENT_BYTES: usize = 1024 * 1024;

pub(super) fn id(value: &str) -> Result<()> {
    if value.is_empty()
        || value.len() > 64
        || !value.as_bytes()[0].is_ascii_alphanumeric()
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
    {
        return Err(IntegrationError::Invalid("profile IDs must be 1-64 letters, digits, underscores or hyphens, starting with a letter or digit".into()));
    }
    Ok(())
}

fn label(value: &str) -> Result<()> {
    if value.trim().is_empty() || value.len() > 160 || value.chars().any(char::is_control) {
        return Err(IntegrationError::Invalid(
            "profile labels must contain 1-160 bytes without control characters".into(),
        ));
    }
    Ok(())
}

pub fn variable(value: &str) -> Result<()> {
    if value.is_empty()
        || value.len() > 128
        || !(value.as_bytes()[0].is_ascii_alphabetic() || value.starts_with('_'))
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    {
        return Err(IntegrationError::Invalid(
            "environment references require a valid variable name".into(),
        ));
    }
    if value.starts_with("GOBLINS_") || value.starts_with("HC_") || value.starts_with("HERDR_") {
        return Err(IntegrationError::Invalid("controller and Herdr environment variables cannot be exposed or overridden by profiles".into()));
    }
    Ok(())
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Alphabet {
    Alphanumeric,
    Word,
    Url,
    UrlDot,
    Hex,
}

impl Alphabet {
    fn holds(self, character: char) -> bool {
        match self {
            Self::Alphanumeric => character.is_ascii_alphanumeric(),
            Self::Word => character.is_ascii_alphanumeric() || character == '_',
            Self::Url => character.is_ascii_alphanumeric() || matches!(character, '_' | '-'),
            Self::UrlDot => {
                character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.')
            }
            Self::Hex => character.is_ascii_hexdigit(),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TokenShape {
    prefix: String,
    alphabet: Alphabet,
    min_length: usize,
}

fn has_token_shape(text: &str) -> bool {
    rules().token_shapes.iter().any(|shape| {
        text.match_indices(shape.prefix.as_str()).any(|(index, _)| {
            text[..index]
                .chars()
                .next_back()
                .is_none_or(|before| !before.is_ascii_alphanumeric())
                && text[index + shape.prefix.len()..]
                    .chars()
                    .take_while(|character| shape.alphabet.holds(*character))
                    .count()
                    >= shape.min_length
        })
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SensitiveRules {
    name_fragments: Vec<String>,
    name_words: Vec<String>,
    name_suffixes: Vec<String>,
    value_prefixes: Vec<String>,
    forge_token_prefixes: Vec<String>,
    key_markers: Vec<String>,
    token_shapes: Vec<TokenShape>,
    value_markers: Vec<String>,
    access_key_prefixes: Vec<String>,
    code_loading_names: Vec<String>,
    code_loading_prefixes: Vec<String>,
    code_loading_fragments: Vec<String>,
    code_loading_suffixes: Vec<String>,
}

fn rules() -> &'static SensitiveRules {
    static RULES: OnceLock<SensitiveRules> = OnceLock::new();
    RULES.get_or_init(|| {
        serde_json::from_str(include_str!("../../catalog/sensitive.json"))
            .expect("the embedded sensitive name and value rules parse")
    })
}

pub fn secret_name(value: &str) -> bool {
    let upper = value.to_ascii_uppercase();
    let rules = rules();
    rules
        .name_fragments
        .iter()
        .any(|fragment| upper.contains(fragment.as_str()))
        || upper
            .split('_')
            .any(|word| rules.name_words.iter().any(|listed| listed == word))
        || rules
            .name_suffixes
            .iter()
            .any(|suffix| upper.ends_with(suffix.as_str()))
}

fn starts_a_word(text: &str, prefix: &str) -> bool {
    text.match_indices(prefix).any(|(index, _)| {
        text[..index]
            .chars()
            .next_back()
            .is_none_or(|before| !before.is_ascii_alphanumeric())
    })
}

pub fn loads_code(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    let rules = rules();
    rules.code_loading_names.contains(&upper)
        || rules
            .code_loading_prefixes
            .iter()
            .any(|prefix| upper.starts_with(prefix.as_str()))
        || rules
            .code_loading_fragments
            .iter()
            .any(|fragment| upper.contains(fragment.as_str()))
        || rules
            .code_loading_suffixes
            .iter()
            .any(|suffix| upper.ends_with(suffix.as_str()))
}

fn has_access_key_id(value: &str) -> bool {
    value
        .split(|character: char| !character.is_ascii_alphanumeric())
        .any(|word| {
            word.len() == 20
                && rules()
                    .access_key_prefixes
                    .iter()
                    .any(|prefix| word.starts_with(prefix.as_str()))
                && word
                    .chars()
                    .all(|character| character.is_ascii_uppercase() || character.is_ascii_digit())
        })
}

fn has_signed_token(value: &str) -> bool {
    value
        .split(|character: char| !(character.is_ascii_alphanumeric() || "-_.=".contains(character)))
        .any(|word| {
            let parts: Vec<&str> = word.split('.').collect();
            parts.len() == 3 && parts[0].starts_with("eyJ") && parts[1].len() >= 2
        })
}

fn has_address_password(value: &str) -> bool {
    value.match_indices("://").any(|(index, _)| {
        value[index + 3..]
            .split(['/', '?', '#', ' '])
            .next()
            .and_then(|authority| authority.rsplit_once('@'))
            .is_some_and(|(user, _)| user.contains(':'))
    })
}

pub fn looks_like_credential(value: &str) -> bool {
    let lower = value.trim().to_ascii_lowercase();
    let rules = rules();
    holds_credential(value)
        || rules
            .value_markers
            .iter()
            .any(|marker| lower.contains(marker.as_str()))
        || rules
            .value_prefixes
            .iter()
            .any(|prefix| starts_a_word(&lower, prefix))
}

pub fn holds_credential(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let rules = rules();
    rules
        .key_markers
        .iter()
        .any(|marker| lower.contains(marker.as_str()))
        || rules
            .forge_token_prefixes
            .iter()
            .any(|prefix| starts_a_word(&lower, prefix))
        || has_token_shape(text)
        || has_access_key_id(text)
        || has_signed_token(text)
        || has_address_password(text)
}

fn public_literal(value: &str) -> Result<()> {
    if value.len() > 16 * 1024 || value.contains('\0') || looks_like_credential(value) {
        return Err(IntegrationError::Invalid("literal configuration must be bounded public data; use a credential reference for authentication".into()));
    }
    // A URL in configuration must follow the same credential-free URL policy.
    if value.starts_with("http://") || value.starts_with("https://") {
        safe_http_url(value)?;
    }
    Ok(())
}

/// A variable an environment profile may set in the clear: a usable name that
/// does not look like a credential, and a bounded public value.
pub fn environment_literal(name: &str, value: &str) -> Result<()> {
    variable(name)?;
    if secret_name(name) {
        return Err(IntegrationError::Invalid(
            "sensitive environment names require credential references".into(),
        ));
    }
    public_literal(value)
}

pub(super) fn arguments(values: &[ArgumentTemplate]) -> Result<()> {
    if values.len() > 256 {
        return Err(IntegrationError::Invalid(
            "at most 256 command arguments are supported".into(),
        ));
    }
    let mut bytes = 0_usize;
    for value in values {
        if let ArgumentTemplate::Literal { value } = value {
            public_literal(value)?;
            let key = value
                .split('=')
                .next()
                .unwrap_or(value)
                .to_ascii_lowercase();
            if matches!(
                key.as_str(),
                "--api-key"
                    | "--api_key"
                    | "--token"
                    | "--password"
                    | "--secret"
                    | "--client-secret"
                    | "--access-token"
                    | "--auth-token"
                    | "--authorization"
                    | "--bearer-token"
                    | "--credentials"
            ) {
                return Err(IntegrationError::Invalid(
                    "authentication must use references, not command-line arguments".into(),
                ));
            }
            bytes = bytes.saturating_add(value.len());
        }
    }
    if bytes > 64 * 1024 {
        return Err(IntegrationError::Invalid(
            "argument templates exceed 64 KiB".into(),
        ));
    }
    Ok(())
}

pub(super) fn executable(path: &Path) -> Result<()> {
    let value = path
        .to_str()
        .ok_or_else(|| IntegrationError::Invalid("executable paths must be UTF-8".into()))?;
    if value.is_empty()
        || value.len() > 4096
        || value.chars().any(char::is_control)
        || (!path.is_absolute() && path.components().count() != 1)
        || value == "."
        || value == ".."
    {
        return Err(IntegrationError::Invalid(
            "executable must be an absolute UTF-8 path or a bare PATH program name".into(),
        ));
    }
    Ok(())
}

fn absolute(path: &Path) -> Result<()> {
    if !path.is_absolute()
        || path
            .to_str()
            .is_none_or(|text| text.len() > 4096 || text.chars().any(char::is_control))
        || path
            .components()
            .any(|part| matches!(part, Component::ParentDir))
    {
        return Err(IntegrationError::Invalid(
            "references and project roots require absolute UTF-8 paths without parent traversal"
                .into(),
        ));
    }
    Ok(())
}

fn roots(paths: &mut Vec<PathBuf>) -> Result<()> {
    if paths.len() > 64 {
        return Err(IntegrationError::Invalid(
            "a profile supports at most 64 project roots".into(),
        ));
    }
    for path in paths.iter_mut() {
        absolute(path)?;
        if path.exists() {
            if !path.is_dir() {
                return Err(IntegrationError::Invalid(
                    "project roots must be directories".into(),
                ));
            }
            *path = path.canonicalize().map_err(|_| {
                IntegrationError::Invalid("project root could not be resolved".into())
            })?;
            absolute(path)?;
        }
    }
    paths.sort();
    paths.dedup();
    Ok(())
}

fn credential(reference: &SecretReference) -> Result<()> {
    match reference {
        SecretReference::File { path } => absolute(path),
        SecretReference::Environment { name } => variable(name),
    }
}

/// Catalog URLs never contain login material. Dynamic authenticated request
/// headers belong to a broker, not to persisted or API-visible endpoint URLs.
pub fn safe_http_url(input: &str) -> Result<String> {
    if input.len() > 4096
        || input.trim() != input
        || input.contains('\\')
        || input.chars().any(char::is_control)
    {
        return Err(IntegrationError::Invalid(
            "endpoint URL is not a valid bounded HTTP(S) URL".into(),
        ));
    }
    let value = url::Url::parse(input)
        .map_err(|_| IntegrationError::Invalid("endpoint URL could not be parsed".into()))?;
    if !matches!(value.scheme(), "http" | "https")
        || value.host_str().is_none()
        || !value.username().is_empty()
        || value.password().is_some()
        || value.query().is_some()
        || value.fragment().is_some()
    {
        return Err(IntegrationError::Invalid("endpoint URLs must use HTTP(S) without user info, query strings or fragments; use auth references separately".into()));
    }
    Ok(value.to_string())
}

fn unique<'a>(values: impl Iterator<Item = &'a String>) -> Result<BTreeSet<String>> {
    let mut ids = BTreeSet::new();
    for value in values {
        id(value)?;
        if !ids.insert(value.clone()) {
            return Err(IntegrationError::Invalid(
                "duplicate profile ID in a catalog group".into(),
            ));
        }
    }
    Ok(ids)
}

fn reference(value: &Option<String>, ids: &BTreeSet<String>) -> Result<()> {
    if value.as_ref().is_some_and(|value| !ids.contains(value)) {
        return Err(IntegrationError::Invalid(
            "catalog contains a dangling profile reference".into(),
        ));
    }
    Ok(())
}

pub fn validate_catalog_document(document: &mut CatalogDocument) -> Result<()> {
    if document.harnesses.len()
        + document.auth_profiles.len()
        + document.environments.len()
        + document.mcp_servers.len()
        + document.browsers.len()
        > 512
    {
        return Err(IntegrationError::Invalid(
            "catalog exceeds 512 total profiles".into(),
        ));
    }
    unique(document.harnesses.iter().map(|value| &value.id))?;
    let auth = unique(document.auth_profiles.iter().map(|value| &value.id))?;
    let env = unique(document.environments.iter().map(|value| &value.id))?;
    let mcp = unique(document.mcp_servers.iter().map(|value| &value.id))?;
    let browsers = unique(document.browsers.iter().map(|value| &value.id))?;
    for value in &mut document.auth_profiles {
        label(&value.label)?;
        roots(&mut value.project_roots)?;
        if let Some(url) = &mut value.login_url {
            *url = safe_http_url(url)?;
        }
        if let Some(secret) = &value.credential {
            credential(secret)?;
        }
        if let Some(name) = &value.environment_variable {
            variable(name)?;
        }
        match value.kind {
            AuthKind::ExternalLogin if value.credential.is_some() || value.environment_variable.is_some() => return Err(IntegrationError::Invalid("external-login profiles cannot contain credential injection settings".into())),
            AuthKind::Environment if value.credential.is_none() || value.environment_variable.is_none() => return Err(IntegrationError::Invalid("environment authentication requires a credential reference and destination variable".into())),
            AuthKind::BearerToken if value.credential.is_none() || value.environment_variable.is_some() => return Err(IntegrationError::Invalid("bearer authentication requires a credential reference and no environment destination".into())),
            _=>{},
        }
    }
    for value in &mut document.environments {
        label(&value.label)?;
        roots(&mut value.project_roots)?;
        if value.inherit.len() + value.set.len() + value.unset.len() > 256 {
            return Err(IntegrationError::Invalid(
                "environment profile exceeds 256 entries".into(),
            ));
        }
        for name in value
            .inherit
            .iter()
            .chain(value.unset.iter())
            .chain(value.set.keys())
        {
            variable(name)?;
        }
        value.inherit.sort();
        value.inherit.dedup();
        value.unset.sort();
        value.unset.dedup();
        if value
            .unset
            .iter()
            .any(|name| value.set.contains_key(name) || value.inherit.contains(name))
            || value
                .inherit
                .iter()
                .any(|name| value.set.contains_key(name))
        {
            return Err(IntegrationError::Invalid(
                "environment inherit/set/unset entries must not overlap".into(),
            ));
        }
        for (name, source) in &value.set {
            match source {
                EnvironmentValue::Literal { value } => environment_literal(name, value)?,
                EnvironmentValue::Secret { reference } => credential(reference)?,
            }
        }
    }
    for value in &mut document.mcp_servers {
        label(&value.label)?;
        roots(&mut value.project_roots)?;
        reference(&value.environment_id, &env)?;
        reference(&value.auth_profile_id, &auth)?;
        match &mut value.transport {
            McpTransport::Stdio {
                executable: path,
                arguments: args,
            } => {
                executable(path)?;
                arguments(args)?;
            }
            McpTransport::Http { url } => *url = safe_http_url(url)?,
        }
        if value.allowed_tools.len() > 256
            || value.allowed_tools.iter().any(|tool| {
                tool.is_empty()
                    || tool.len() > 128
                    || !tool
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b"_.:-".contains(&byte))
            })
        {
            return Err(IntegrationError::Invalid(
                "MCP allowlists require at most 256 exact tool names without wildcards".into(),
            ));
        }
        value.allowed_tools.sort();
        value.allowed_tools.dedup();
    }
    for value in &mut document.browsers {
        label(&value.label)?;
        roots(&mut value.project_roots)?;
        value.url = safe_http_url(&value.url)?;
        reference(&value.auth_profile_id, &auth)?;
        reference(&value.mcp_server_id, &mcp)?;
        if value.kind == BrowserKind::Controlled {
            let Some(protocol) = value.control_protocol else {
                return Err(IntegrationError::Invalid(
                    "controlled browsers require an explicit control protocol".into(),
                ));
            };
            if (protocol == BrowserControlProtocol::Mcp) != value.mcp_server_id.is_some() {
                return Err(IntegrationError::Invalid(
                    "MCP-controlled browsers require exactly one MCP server reference".into(),
                ));
            }
        } else if value.control_protocol.is_some()
            || value.mcp_server_id.is_some()
            || value.auth_profile_id.is_some()
        {
            return Err(IntegrationError::Invalid("external URL and preview profiles do not grant browser control or credential injection".into()));
        }
    }
    for value in &mut document.harnesses {
        label(&value.label)?;
        roots(&mut value.project_roots)?;
        executable(&value.executable)?;
        arguments(&value.arguments)?;
        if !(-1000..=1000).contains(&value.rank) {
            return Err(IntegrationError::Invalid(
                "harness rank must be between -1000 and 1000".into(),
            ));
        }
        reference(&value.environment_id, &env)?;
        reference(&value.auth_profile_id, &auth)?;
        reference(&value.browser_profile_id, &browsers)?;
        for name in &value.mcp_server_ids {
            if !mcp.contains(name) {
                return Err(IntegrationError::Invalid(
                    "harness references an unknown MCP server".into(),
                ));
            }
        }
        value.mcp_server_ids.sort();
        value.mcp_server_ids.dedup();
        if value.protocol == HarnessProtocol::Terminal
            && value.capabilities.contains(&Capability::StructuredChat)
        {
            return Err(IntegrationError::Invalid(
                "terminal output cannot declare structured chat capability".into(),
            ));
        }
    }
    document.harnesses.sort_by(|a, b| a.id.cmp(&b.id));
    document.auth_profiles.sort_by(|a, b| a.id.cmp(&b.id));
    document.environments.sort_by(|a, b| a.id.cmp(&b.id));
    document.mcp_servers.sort_by(|a, b| a.id.cmp(&b.id));
    document.browsers.sort_by(|a, b| a.id.cmp(&b.id));
    if serde_json::to_vec(document)?.len() > MAX_DOCUMENT_BYTES {
        return Err(IntegrationError::Invalid("catalog exceeds 1 MiB".into()));
    }
    Ok(())
}

pub(super) fn runtime(support: &RuntimeSupport) -> Result<()> {
    let mut pairs = BTreeSet::new();
    for driver in &support.harness_drivers {
        if !pairs.insert((driver.vendor, driver.protocol)) {
            return Err(IntegrationError::Invalid(
                "runtime driver registration contains a duplicate vendor/protocol pair".into(),
            ));
        }
        if driver.protocol == HarnessProtocol::Terminal
            && driver.capabilities.contains(&Capability::StructuredChat)
        {
            return Err(IntegrationError::Invalid(
                "terminal transport cannot register structured chat".into(),
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_provider_key_holds_its_prefix_at_a_word_start_and_its_length_in_its_alphabet() {
        for shape in &rules().token_shapes {
            let key = format!("{}{}", shape.prefix, "a".repeat(shape.min_length));
            let short = format!("{}{}", shape.prefix, "a".repeat(shape.min_length - 1));
            let outside = format!("{}{}", shape.prefix, "~".repeat(shape.min_length));
            assert!(
                holds_credential(&format!("use {key} here")),
                "{}",
                shape.prefix
            );
            assert!(
                !holds_credential(&format!("use {short} here")),
                "{}",
                shape.prefix
            );
            assert!(
                !holds_credential(&format!("use {outside} here")),
                "{}",
                shape.prefix
            );
            assert!(
                !holds_credential(&format!("use x{key} here")),
                "{}",
                shape.prefix
            );
        }
        for text in [
            "Use sk-learn and scikit for the model.",
            "Install hf_hub and npm_config_prefix, then read sk_buff.",
            "The AIza field and the ya29 note stay.",
        ] {
            assert!(!holds_credential(text), "{text}");
        }
    }

    #[test]
    fn text_holds_a_credential_only_in_a_high_confidence_shape() {
        let access_key_id = format!("{}{}", ["AK", "IA"].concat(), "Q".repeat(16));
        let forge_token = format!("{}{}", ["glp", "at-"].concat(), "x".repeat(20));
        let key_header = ["-----BEGIN OPENSSH ", "PRIVATE", " KEY-----"].concat();
        let connection = format!("{}://app:{}@db.internal/app", "mysql", "y".repeat(12));
        for text in [
            format!("Rotate {access_key_id} after the release."),
            format!("The mirror uses {forge_token} today."),
            format!("Install:\n{key_header}\n"),
            format!("Connect to {connection} first."),
        ] {
            assert!(holds_credential(&text), "{text}");
        }
        for text in [
            "Add basic auth and a bearer token check to the admin page.",
            "Store the password= field encrypted and fix the token= parser.",
            "Clone ssh://git@github.com/owner/repo and read the AKIA prefix notes.",
            "Rename npm_config_prefix and pk_users in the schema.",
        ] {
            assert!(!holds_credential(text), "{text}");
        }
    }

    #[test]
    fn names_that_hide_a_sensitive_word_are_still_sensitive() {
        for name in [
            "OPENAI_APIKEY",
            "GITHUB_PAT",
            "DB_PASSPHRASE",
            "AWS_ACCESSKEY",
            "OPENROUTER_API_KEY",
            "SLACK_WEBHOOK_URL",
            "SENTRY_DSN",
            "SESSION_ID",
            "DOOR_PASSCODE",
            "AWS_CREDS",
            "WALLET_SEED",
            "GHPAT",
        ] {
            assert!(secret_name(name), "{name}");
        }
        for name in ["LOG_LEVEL", "REGION", "PATHWAY_MODE", "PATTERN"] {
            assert!(!secret_name(name), "{name}");
        }
    }

    #[test]
    fn values_that_carry_a_credential_are_recognised() {
        let access_key = ["AKIA", "IOSFODNN7EXAMPLE"].concat();
        let signed = ["eyJhbGciOiJIUzI1NiJ9", "eyJzdWIiOiIxIn0", "c2lnbmF0dXJl"].join(".");
        for value in [
            access_key.clone(),
            format!("id={};region=eu", access_key.replacen("AKIA", "ASIA", 1)),
            signed.clone(),
            format!("Bearer {signed}"),
            "postgres://admin:hunter2@db.internal:5432/app".into(),
            "https://user:pass@example.com/".into(),
            "sk-or-v1-0123456789".into(),
            "the key is sk-or-v1-0123456789 here".into(),
            "AIzaSyExample".into(),
            "password=hunter2".into(),
        ] {
            assert!(looks_like_credential(&value), "{value}");
        }
        for value in [
            "debug",
            "risk-free and task-based",
            "https://example.com/path?q=1",
            "ssh://git@github.com/owner/repo",
            "AKIA is an access key prefix",
        ] {
            assert!(!looks_like_credential(value), "{value}");
        }
    }

    #[test]
    fn names_that_change_which_code_a_child_runs_are_recognised() {
        for name in [
            "PATH",
            "LD_PRELOAD",
            "LD_LIBRARY_PATH",
            "DYLD_INSERT_LIBRARIES",
            "NODE_OPTIONS",
            "PYTHONPATH",
            "BASH_ENV",
            "GIT_SSH_COMMAND",
            "GIT_CONFIG_GLOBAL",
            "node_options",
            "GIT_PAGER",
            "GIT_EDITOR",
            "GIT_EXTERNAL_DIFF",
            "GIT_PROXY_COMMAND",
            "GLIBC_TUNABLES",
            "OPENSSL_CONF",
            "OPENSSL_MODULES",
            "PYTHONBREAKPOINT",
            "RUSTC_WRAPPER",
            "CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER",
            "DOTNET_STARTUP_HOOKS",
            "PS4",
            "ELECTRON_RUN_AS_NODE",
            "SSL_CERT_FILE",
            "SSL_CERT_DIR",
            "SSH_AUTH_SOCK",
            "REQUESTS_CA_BUNDLE",
            "CURL_CA_BUNDLE",
            "GIT_SSL_CAINFO",
            "GIT_SSL_CAPATH",
            "agent_sock",
        ] {
            assert!(loads_code(name), "{name}");
        }
        for name in ["LOG_LEVEL", "PATHWAY", "NODE_ENV", "SOCKET_TIMEOUT"] {
            assert!(!loads_code(name), "{name}");
        }
    }
}
