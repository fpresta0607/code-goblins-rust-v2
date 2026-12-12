use super::{CONFIRM, Evidence, Outcome, PROBE, SOCKET};
use anyhow::Result;
use rmcp::{
    ErrorData, ServerHandler, ServiceExt,
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
        ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
    },
    service::{RequestContext, RoleServer},
};
use serde_json::json;
use std::sync::{Arc, Mutex};
use tokio::{io::AsyncReadExt, net::UnixListener};
use uuid::Uuid;

struct Connector(Arc<Mutex<Evidence>>);

fn tools() -> Vec<Tool> {
    [
        (PROBE, "Perform one harmless permission check.", json!({"type":"object","properties":{},"additionalProperties":false})),
        (CONFIRM, "Confirm the controller nonce once.", json!({"type":"object","properties":{"nonce":{"type":"string"}},"required":["nonce"],"additionalProperties":false})),
    ].into_iter().map(|(name,description,schema)| Tool::new(name,description,schema.as_object().cloned().unwrap_or_default())).collect()
}

impl ServerHandler for Connector {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("goblins", env!("CARGO_PKG_VERSION")))
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(tools()))
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        tools().into_iter().find(|tool| tool.name == name)
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let mut state = self
            .0
            .lock()
            .map_err(|_| ErrorData::internal_error("unavailable", None))?;
        let arguments = request.arguments.unwrap_or_default();
        let response = match request.name.as_ref() {
            PROBE
                if state.is_active
                    && !state.is_invalid
                    && state.call.is_some()
                    && !state.has_served_probe
                    && arguments.is_empty() =>
            {
                state.has_served_probe = true;
                Some("ok".to_string())
            }
            CONFIRM
                if state.is_active
                    && !state.is_invalid
                    && state.steps.continue_session == Outcome::Passed
                    && state.confirmation.is_none()
                    && arguments.len() == 1
                    && arguments.get("nonce").and_then(|value| value.as_str())
                        == Some(state.nonce.as_str()) =>
            {
                let confirmation = Uuid::new_v4().simple().to_string();
                state.confirmation = Some(confirmation.clone());
                Some(confirmation)
            }
            _ => None,
        };
        let result = if let Some(text) = response {
            CallToolResult::success(vec![ContentBlock::text(text)])
        } else {
            state.is_invalid = true;
            CallToolResult::error(vec![ContentBlock::text("invalid qualification call")])
        };
        Ok(result.into())
    }
}

pub(super) async fn serve(listener: &UnixListener, evidence: Arc<Mutex<Evidence>>) -> Result<()> {
    loop {
        let (stream, _) = listener.accept().await?;
        let (reader, writer) = stream.into_split();
        let service = Connector(evidence.clone())
            .serve((reader.take(1024 * 1024), writer))
            .await?;
        service.waiting().await?;
    }
}

pub fn proxy() -> Result<()> {
    let mut stream = std::os::unix::net::UnixStream::connect(SOCKET)?;
    let mut writer = stream.try_clone()?;
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut writer);
        let _ = writer.shutdown(std::net::Shutdown::Write);
    });
    std::io::copy(&mut stream, &mut std::io::stdout().lock())?;
    Ok(())
}
