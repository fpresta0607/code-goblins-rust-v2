use super::{types::*, validate};
use crate::public_network::public_host;
use regex::Regex;
use serde::{Deserialize, Serialize, de::IgnoredAny};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, path::PathBuf, sync::LazyLock};

pub const MAX_MANIFEST_BYTES: usize = 64 * 1024;
pub const SCHEMA: &str =
    "https://static.modelcontextprotocol.io/schemas/2025-12-11/server.schema.json";

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Manifest {
    #[serde(rename = "$schema")]
    schema: String,
    name: String,
    description: String,
    version: String,
    #[serde(default)]
    packages: Vec<Package>,
    #[serde(default)]
    remotes: Vec<Remote>,
    #[serde(rename = "title")]
    _title: Option<String>,
    #[serde(rename = "repository")]
    _repository: Option<IgnoredAny>,
    #[serde(rename = "websiteUrl")]
    _website: Option<String>,
    #[serde(rename = "icons")]
    _icons: Option<Vec<IgnoredAny>>,
    #[serde(rename = "_meta")]
    _metadata: Option<IgnoredAny>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Package {
    registry_type: String,
    identifier: String,
    version: Option<String>,
    runtime_hint: Option<String>,
    registry_base_url: Option<String>,
    transport: Local,
    #[serde(default)]
    runtime_arguments: Vec<IgnoredAny>,
    #[serde(default)]
    package_arguments: Vec<IgnoredAny>,
    #[serde(default)]
    environment_variables: Vec<Variable>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Local {
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
struct Variable {
    name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Remote {
    #[serde(rename = "type")]
    kind: String,
    url: String,
    #[serde(default)]
    headers: Vec<IgnoredAny>,
}

#[derive(Serialize)]
pub struct McpImport {
    pub server: McpServerDefinition,
    pub environment: Option<EnvironmentProfile>,
    pub version: String,
}

fn invalid(reason: &str) -> IntegrationError {
    IntegrationError::Invalid(reason.into())
}

fn exact(version: &str) -> bool {
    static VERSION: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$").unwrap()
    });
    version.len() <= 64 && VERSION.is_match(version)
}

pub fn pinned_package_version(server: &McpServerDefinition) -> Option<&str> {
    if !server.is_registry_import {
        return None;
    }
    let McpTransport::Stdio {
        executable,
        arguments,
    } = &server.transport
    else {
        return None;
    };
    let ArgumentTemplate::Literal { value } = arguments.last()? else {
        return None;
    };
    let separator = match executable.to_str()? {
        "npx" => "@",
        "uvx" => "==",
        "docker" => ":",
        _ => return None,
    };
    let (name, version) = value.rsplit_once(separator)?;
    (!name.is_empty() && exact(version)).then_some(version)
}

impl Package {
    fn command(&self) -> Result<(&'static str, Vec<String>)> {
        static NPM: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"^(@[a-z0-9][a-z0-9._-]*/)?[a-z0-9][a-z0-9._-]*$").unwrap()
        });
        static PYPI: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"^[a-zA-Z0-9]([a-zA-Z0-9._-]*[a-zA-Z0-9])?$").unwrap());
        static IMAGE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"^[a-z0-9]+([.-][a-z0-9]+)*(:[0-9]+)?(/[a-z0-9]+([._-][a-z0-9]+)*)+$")
                .unwrap()
        });
        let name = &self.identifier;
        if self.transport.kind != "stdio"
            || !self.runtime_arguments.is_empty()
            || !self.package_arguments.is_empty()
        {
            return Err(invalid("Use a stdio package without custom arguments"));
        }
        let binary = name
            .rsplit('/')
            .next()
            .unwrap_or(name)
            .split(':')
            .next()
            .unwrap_or_default();
        if name.len() > 214
            || validate::looks_like_credential(name)
            || matches!(
                binary.to_ascii_lowercase().as_str(),
                "sh" | "bash" | "dash" | "zsh" | "fish" | "cmd" | "powershell" | "pwsh"
            )
        {
            return Err(invalid("Invalid package name"));
        }
        let version = self.version.as_deref().unwrap_or_default();
        let (launcher, registry, arguments) = match self.registry_type.as_str() {
            "npm" if NPM.is_match(name) && exact(version) => (
                "npx",
                "https://registry.npmjs.org",
                vec![
                    "--offline".into(),
                    "--no".into(),
                    "--ignore-scripts".into(),
                    format!("{name}@{version}"),
                ],
            ),
            "pypi" if PYPI.is_match(name) && exact(version) => (
                "uvx",
                "https://pypi.org",
                vec![
                    "--offline".into(),
                    "--no-python-downloads".into(),
                    format!("{name}=={version}"),
                ],
            ),
            "oci" => {
                let (image, tag) = name
                    .rsplit_once(':')
                    .filter(|(_, tag)| !tag.contains('/'))
                    .unwrap_or((name, version));
                let host = image.split('/').next().unwrap_or_default();
                let is_qualified = match host.split_once(':') {
                    Some((_, port)) => port.parse::<u16>().is_ok_and(|port| port != 0),
                    None => host.contains('.'),
                };
                if !is_qualified
                    || !IMAGE.is_match(image)
                    || !exact(tag)
                    || self.version.is_some() && tag != version
                {
                    return Err(invalid(
                        "Use a fully qualified image with an exact version tag",
                    ));
                }
                let mut args = vec![
                    "run".into(),
                    "--rm".into(),
                    "-i".into(),
                    "--pull=never".into(),
                ];
                for variable in &self.environment_variables {
                    args.extend(["--env".into(), variable.name.clone()]);
                }
                args.push(format!("{image}:{tag}"));
                ("docker", "https://docker.io", args)
            }
            _ => {
                return Err(invalid(
                    "Use npm, PyPI or OCI with an exact package version",
                ));
            }
        };
        if self
            .runtime_hint
            .as_ref()
            .is_some_and(|hint| hint != launcher)
            || self.registry_base_url.as_ref().is_some_and(|base| {
                base != registry || launcher == "docker" && !name.starts_with("docker.io/")
            })
        {
            return Err(invalid("The package launcher or registry is not supported"));
        }
        Ok((launcher, arguments))
    }
}

pub fn parse(
    manifest: &str,
    project_root: PathBuf,
    allowed_tools: Vec<String>,
) -> Result<McpImport> {
    static NAME: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^[A-Za-z0-9]+([.-][A-Za-z0-9]+)+/[A-Za-z0-9][A-Za-z0-9._-]*$").unwrap()
    });
    if manifest.len() > MAX_MANIFEST_BYTES {
        return Err(invalid("server.json exceeds 64 KiB"));
    }
    if !manifest.trim_start().starts_with('{') {
        return Err(invalid("Expected a server.json object"));
    }
    let entry: Manifest = serde_json::from_str(manifest)
        .map_err(|_| invalid("Malformed or unsupported server.json"))?;
    if entry.schema != SCHEMA {
        return Err(invalid("Use the 2025-12-11 server.json schema"));
    }
    if !NAME.is_match(&entry.name)
        || validate::looks_like_credential(&entry.name)
        || entry.description.trim().is_empty()
        || entry.description.chars().count() > 100
        || !exact(&entry.version)
    {
        return Err(invalid(
            "Expected a registry name, description and exact server version",
        ));
    }
    let id = entry.name.replace(['.', '/'], "-");
    validate::id(&id)?;
    let label = format!("{} {}", entry.name, entry.version);
    let roots = vec![project_root];
    let (transport, environment) = match (&entry.packages[..], &entry.remotes[..]) {
        ([package], []) => {
            let (launcher, args) = package.command()?;
            let mut set = BTreeMap::new();
            let identity =
                serde_json::to_vec(&(&entry.name, &package.registry_type, &package.identifier))?;
            let prefix = hex::encode(&Sha256::digest(identity)[..8]);
            for variable in &package.environment_variables {
                let name = &variable.name;
                validate::variable(name)?;
                let upper = name.to_ascii_uppercase();
                if validate::loads_code(name)
                    || upper == "COMSPEC"
                    || ["UV_", "DOCKER_", "NPM_CONFIG_"]
                        .iter()
                        .any(|prefix| upper.starts_with(prefix))
                    || validate::looks_like_credential(name)
                    || set.contains_key(name)
                {
                    return Err(invalid("Unsafe or duplicate package variable"));
                }
                let reference = SecretReference::Environment {
                    name: format!("MCP_{prefix}_{name}"),
                };
                set.insert(name.clone(), EnvironmentValue::Secret { reference });
            }
            let environment = EnvironmentProfile {
                id: id.clone(),
                label: label.clone(),
                enabled: true,
                backend: EnvironmentBackend::LocalHerdr,
                mode: EnvironmentMode::Allowlist,
                inherit: vec!["PATH".into(), "HOME".into()],
                set,
                unset: Vec::new(),
                project_roots: roots.clone(),
            };
            (
                McpTransport::Stdio {
                    executable: launcher.into(),
                    arguments: args
                        .into_iter()
                        .map(|value| ArgumentTemplate::Literal { value })
                        .collect(),
                },
                Some(environment),
            )
        }
        ([], [remote]) => {
            if remote.kind != "streamable-http"
                || !remote.headers.is_empty()
                || !remote.url.starts_with("https://")
                || !url::Url::parse(&remote.url).is_ok_and(|url| public_host(&url))
                || remote.url.contains(['{', '}', '@'])
                || remote.url.chars().any(char::is_whitespace)
                || validate::looks_like_credential(&remote.url)
            {
                return Err(invalid(
                    "Use a fixed public HTTPS streamable endpoint without headers",
                ));
            }
            (
                McpTransport::Http {
                    url: validate::safe_http_url(&remote.url)?,
                },
                None,
            )
        }
        _ => {
            return Err(invalid(
                "Choose exactly one package or remote in server.json",
            ));
        }
    };
    let mut document = CatalogDocument {
        mcp_servers: vec![McpServerDefinition {
            id,
            label,
            enabled: true,
            transport,
            is_registry_import: true,
            environment_id: environment.as_ref().map(|env| env.id.clone()),
            auth_profile_id: None,
            project_roots: roots,
            allowed_tools,
            approval_required: true,
        }],
        environments: environment.into_iter().collect(),
        ..Default::default()
    };
    validate::validate_catalog_document(&mut document)?;
    Ok(McpImport {
        server: document.mcp_servers.remove(0),
        environment: document.environments.pop(),
        version: entry.version,
    })
}
