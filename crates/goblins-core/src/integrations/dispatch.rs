use super::{route::environment_has_changes, types::*};
use crate::harness::{ChatCreateRequest, ChildEnvironment, HarnessKind, HarnessOptions};
use crate::session::SessionStartRequest;

const ANTHROPIC_KEYS: &[&str] = &["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN"];
const OPENAI_KEYS: &[&str] = &["CODEX_API_KEY", "OPENAI_API_KEY"];

pub(crate) const PROVIDER_API_KEYS: &[(&str, &[&str])] =
    &[("anthropic", ANTHROPIC_KEYS), ("openai", OPENAI_KEYS)];

pub(super) fn competing_api_keys(vendor: HarnessVendor) -> &'static [&'static str] {
    match vendor {
        HarnessVendor::ClaudeCode => ANTHROPIC_KEYS,
        HarnessVendor::Codex => OPENAI_KEYS,
        // Pi can use multiple providers. Its explicit environment profile and
        // prepared local provider configuration determine credential choice.
        HarnessVendor::Pi | HarnessVendor::Custom => &[],
    }
}

fn bind_secret(
    child: &mut ChildEnvironment,
    target: &str,
    reference: &SecretReference,
) -> Result<()> {
    if child.set.contains_key(target)
        || child.secret_files.contains_key(target)
        || child.secret_environment.contains_key(target)
        || child.unset.iter().any(|key| key == target)
        || child.inherit.iter().any(|key| key == target)
    {
        return Err(IntegrationError::Invalid(
            "authentication and environment profiles conflict over the same child variable".into(),
        ));
    }
    match reference {
        SecretReference::File { path } => {
            child.secret_files.insert(target.into(), path.clone());
        }
        SecretReference::Environment { name } => {
            child.secret_environment.insert(target.into(), name.clone());
        }
    }
    Ok(())
}

impl ResolvedIntegration {
    /// A plain terminal invocation is only valid when no native-driver-only
    /// environment, tool bridge, or browser automation would be discarded.
    pub fn to_terminal_request(&self) -> Result<SessionStartRequest> {
        if self.harness.protocol != HarnessProtocol::Terminal {
            return Err(IntegrationError::Invalid(
                "structured harnesses must use their native driver, not terminal output as chat"
                    .into(),
            ));
        }
        if self.environment.as_ref().is_some_and(|environment| {
            environment.backend != EnvironmentBackend::LocalHerdr
                || environment_has_changes(environment)
        }) || self
            .auth
            .as_ref()
            .is_some_and(|auth| auth.kind != AuthKind::ExternalLogin)
            || !self.mcp_servers.is_empty()
            || self
                .browser
                .as_ref()
                .is_some_and(|browser| browser.kind == BrowserKind::Controlled)
        {
            return Err(IntegrationError::Invalid("this terminal dispatcher cannot apply the selected environment, credential injection, or controlled tool configuration".into()));
        }
        Ok(self.session.clone())
    }

    /// Convert a server-resolved route into the existing typed native driver.
    /// This resolves configuration only: secret values stay private references
    /// until the Herdr-owned wrapper applies them in its child environment.
    pub fn to_chat_request(
        &self,
        id: String,
        title: Option<String>,
        model: Option<String>,
        options: HarnessOptions,
    ) -> Result<ChatCreateRequest> {
        super::validate::id(&id)?;
        if self.session.argv.is_empty() {
            return Err(IntegrationError::Invalid("adapter command is empty".into()));
        }
        let mut options = options;
        let kind = match self.harness.protocol {
            HarnessProtocol::Acp => {
                options.acp_arguments = self.session.argv[1..].to_vec();
                HarnessKind::Acp
            }
            HarnessProtocol::JsonRpc if self.harness.vendor == HarnessVendor::Pi
                && self.harness.arguments.is_empty() && self.session.argv.len() == 1 => {
                options.pi_rpc = true;
                HarnessKind::Pi
            }
            HarnessProtocol::JsonLines if self.harness.arguments.is_empty() && self.session.argv.len() == 1 => {
                match self.harness.vendor {
                    HarnessVendor::ClaudeCode => HarnessKind::ClaudeCode,
                    HarnessVendor::Codex => HarnessKind::Codex,
                    HarnessVendor::Pi => HarnessKind::Pi,
                    HarnessVendor::Custom => return Err(IntegrationError::Invalid("a custom executable has no native structured parser".into())),
                }
            }
            _ => return Err(IntegrationError::Invalid("structured chat requires an ACP adapter profile or a registered native transport using typed options".into())),
        };
        if !self.mcp_servers.is_empty() && options.mcp_bridge.is_none() {
            return Err(IntegrationError::Invalid(
                "managed MCP requires explicitly selected servers and a prepared broker bridge"
                    .into(),
            ));
        }
        if !self.mcp_servers.is_empty() && options.claude_mcp_config.is_some() {
            return Err(IntegrationError::Invalid("managed MCP cannot be combined with a direct provider MCP configuration that bypasses the broker policy".into()));
        }
        let mut child = ChildEnvironment::default();
        if let Some(environment) = &self.environment {
            if environment.backend != EnvironmentBackend::LocalHerdr {
                return Err(IntegrationError::Invalid(
                    "native chat currently requires a local Herdr environment".into(),
                ));
            }
            child.mode = match environment.mode {
                EnvironmentMode::InheritCore => crate::harness::EnvironmentMode::InheritCore,
                EnvironmentMode::Allowlist => crate::harness::EnvironmentMode::Allowlist,
            };
            child.inherit = environment.inherit.clone();
            child.unset = environment.unset.clone();
            for (target, source) in &environment.set {
                match source {
                    EnvironmentValue::Literal { value } => {
                        child.set.insert(target.clone(), value.clone());
                    }
                    EnvironmentValue::Secret { reference } => {
                        bind_secret(&mut child, target, reference)?
                    }
                }
            }
        }
        if let Some(auth) = &self.auth {
            if !auth.enabled || auth.readiness != AuthReadiness::DeclaredReady {
                return Err(IntegrationError::Invalid(
                    "authentication must be explicitly prepared before creating the chat".into(),
                ));
            }
            match auth.kind {
                AuthKind::ExternalLogin => {
                    for key in competing_api_keys(self.harness.vendor) {
                        if child.set.contains_key(*key)
                            || child.secret_files.contains_key(*key)
                            || child.secret_environment.contains_key(*key)
                            || child.inherit.iter().any(|name| name == key)
                        {
                            return Err(IntegrationError::Invalid("external-login authentication conflicts with an explicitly configured API key".into()));
                        }
                        if !child.unset.iter().any(|name| name == key) {
                            child.unset.push((*key).into());
                        }
                    }
                }
                AuthKind::Environment => {
                    let target = auth.environment_variable.as_deref().ok_or_else(|| {
                        IntegrationError::Invalid(
                            "environment authentication has no destination variable".into(),
                        )
                    })?;
                    let reference = auth.credential.as_ref().ok_or_else(|| {
                        IntegrationError::Invalid(
                            "environment authentication has no credential reference".into(),
                        )
                    })?;
                    bind_secret(&mut child, target, reference)?;
                }
                AuthKind::BearerToken => return Err(IntegrationError::Invalid(
                    "bearer-token profiles belong to HTTP endpoints, not native harness processes"
                        .into(),
                )),
            }
        }
        child.unset.sort();
        child.unset.dedup();
        Ok(ChatCreateRequest {
            id,
            title,
            kind,
            executable: self.session.argv[0].clone().into(),
            cwd: self.session.cwd.clone(),
            model,
            resources: self.session.resources.clone(),
            priority: self.session.priority,
            environment: child,
            options,
        })
    }
}
