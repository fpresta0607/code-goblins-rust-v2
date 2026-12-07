//! Native client configuration only. Goblins' official-SDK MCP bridge owns the
//! tools; this module never implements MCP framing or copies login credentials.
use super::types::*;
use crate::controller::write_json;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    fs::OpenOptions,
    io::Write,
    path::{Path, PathBuf},
};

pub(super) fn validate(bridge: &McpBridgeConfig) -> Result<()> {
    if !bridge.command.is_absolute()
        || bridge.command.to_str().is_none()
        || bridge.args.len() > 64
        || bridge.args.iter().any(|a| a.contains('\0'))
        || bridge.args.iter().map(String::len).sum::<usize>() > 32 * 1024
    {
        return Err(HarnessError::Invalid(
            "MCP bridge must be an absolute executable with bounded, nonsecret arguments".into(),
        ));
    }
    Ok(())
}

pub(super) fn prepare(
    d: &LaunchDescriptor,
    directory: &Path,
    args: &mut Vec<String>,
) -> Result<Vec<PathBuf>> {
    let Some(bridge) = &d.options.mcp_bridge else {
        return Ok(Vec::new());
    };
    validate(bridge)?;
    let name = format!(
        "goblins_{}",
        &hex::encode(Sha256::digest(
            d.pi_session_file.as_os_str().as_encoded_bytes()
        ))[..16]
    );
    match d.kind {
        HarnessKind::Acp => unreachable!("ACP sends its MCP configuration at session setup"),
        HarnessKind::ClaudeCode => {
            if d.options.claude_mcp_config.is_some() {
                return Err(HarnessError::Invalid(
                    "choose a managed MCP bridge or an explicit Claude MCP config, not both".into(),
                ));
            }
            let path = directory.join("mcp.json");
            write_json(
                &path,
                &json!({"mcpServers":{name:{"type":"stdio","command":bridge.command,"args":bridge.args}}}),
            )?;
            args.extend(["--mcp-config".into(), path.to_string_lossy().into_owned()]);
            Ok(vec![path])
        }
        HarnessKind::Codex => {
            // JSON string/array literals are valid TOML basic-string/array
            // values. These overrides contain only command paths and scoped
            // descriptor paths; the capability token remains inside the file.
            let prefix = format!("mcp_servers.{name}");
            let overrides = vec![
                "-c".into(),
                format!(
                    "{prefix}.command={}",
                    serde_json::to_string(&bridge.command)?
                ),
                "-c".into(),
                format!("{prefix}.args={}", serde_json::to_string(&bridge.args)?),
                "-c".into(),
                format!("{prefix}.enabled=true"),
                "-c".into(),
                format!("{prefix}.required=true"),
            ];
            args.splice(1..1, overrides);
            Ok(Vec::new())
        }
        HarnessKind::Pi => {
            // Official Pi extension API. A version without this API exits;
            // it cannot silently run without the requested Goblins tools.
            let path = directory.join("goblins-mcp.ts");
            let name = serde_json::to_string(&name)?;
            let config = serde_json::to_string(
                &json!({"command":bridge.command,"args":bridge.args,"exposure":"direct"}),
            )?;
            let source = format!(
                "export default function(pi) {{\n  if (typeof pi.registerMcpServer !== 'function') {{ console.error('This Pi version does not support the required native MCP registration API.'); process.exit(78); }}\n  pi.registerMcpServer({name}, {config});\n}}\n"
            );
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options
                    .mode(0o600)
                    .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC);
            }
            let mut file = options.open(&path)?;
            file.write_all(source.as_bytes())?;
            file.sync_all()?;
            args.extend([
                "--extension".into(),
                "builtin:mcp".into(),
                "--extension".into(),
                path.to_string_lossy().into_owned(),
            ]);
            Ok(vec![path])
        }
    }
}
