use crate::pictures::png;
use anyhow::{Result, ensure};
use base64::Engine;
use rmcp::{
    ErrorData as McpError, ServerHandler, ServiceExt,
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
        ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
    },
    service::{RequestContext, RoleServer},
};
use serde_json::json;

pub const PICTURE_SERVER: &str = "goblins-qualification";
pub const PICTURE_TOOL: &str = "show_picture";
pub const PICTURE_DIGITS: usize = 12;
const GLYPH_WIDTH: usize = 5;
const GLYPH_HEIGHT: usize = 7;
const SCALE: usize = 12;
const MARGIN: usize = 24;
const GAP: usize = 2;
const GLYPHS: [[u8; GLYPH_HEIGHT]; 10] = [
    [
        0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110,
    ],
    [
        0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
    ],
    [
        0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111,
    ],
    [
        0b11111, 0b00010, 0b00100, 0b00010, 0b00001, 0b10001, 0b01110,
    ],
    [
        0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
    ],
    [
        0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110,
    ],
    [
        0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110,
    ],
    [
        0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
    ],
    [
        0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
    ],
    [
        0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100,
    ],
];

pub fn digits_picture(digits: &str) -> Result<Vec<u8>> {
    ensure!(
        digits.len() == PICTURE_DIGITS && digits.bytes().all(|digit| digit.is_ascii_digit()),
        "a qualification picture shows {PICTURE_DIGITS} digits"
    );
    let cell = (GLYPH_WIDTH + GAP) * SCALE;
    let width = MARGIN * 2 + cell * PICTURE_DIGITS - GAP * SCALE;
    let height = MARGIN * 2 + GLYPH_HEIGHT * SCALE;
    let mut colors = vec![255_u8; width * height * 3];
    for (place, digit) in digits.bytes().enumerate() {
        let glyph = &GLYPHS[usize::from(digit - b'0')];
        for (row, bits) in glyph.iter().enumerate() {
            for column in 0..GLYPH_WIDTH {
                if (bits >> (GLYPH_WIDTH - 1 - column)) & 1 == 0 {
                    continue;
                }
                for y in 0..SCALE {
                    let line = MARGIN + row * SCALE + y;
                    let start = MARGIN + place * cell + column * SCALE;
                    let at = (line * width + start) * 3;
                    colors[at..at + SCALE * 3].fill(0);
                }
            }
        }
    }
    png(u32::try_from(width)?, u32::try_from(height)?, &colors)
}

struct PictureServer {
    picture: String,
    served: std::path::PathBuf,
}

fn tools() -> Vec<Tool> {
    let schema = json!({"type": "object", "properties": {}, "additionalProperties": false});
    vec![Tool::new(
        PICTURE_TOOL,
        "Show a picture of four digits.",
        schema.as_object().cloned().unwrap_or_default(),
    )]
}

impl ServerHandler for PictureServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build()).with_server_info(
            Implementation::new(PICTURE_SERVER, env!("CARGO_PKG_VERSION")),
        )
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> std::result::Result<ListToolsResult, McpError> {
        Ok(ListToolsResult::with_all_items(tools()))
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        tools().into_iter().find(|tool| tool.name == name)
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _: RequestContext<RoleServer>,
    ) -> std::result::Result<CallToolResponse, McpError> {
        let result = if request.name != PICTURE_TOOL {
            CallToolResult::error(vec![ContentBlock::text("there is no such tool")])
        } else if let Err(error) = mark_served(&self.served) {
            CallToolResult::error(vec![ContentBlock::text(format!(
                "the picture could not be marked as served: {error}"
            ))])
        } else {
            CallToolResult::success(vec![ContentBlock::image(self.picture.clone(), "image/png")])
        };
        Ok(result.into())
    }
}

fn mark_served(served: &std::path::Path) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(served)
    {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error),
    }
}

pub fn take_digits(file: &std::path::Path) -> Result<String> {
    use std::{io::Read, os::unix::fs::OpenOptionsExt};
    let mut digits = String::new();
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(file)?
        .take(PICTURE_DIGITS as u64 + 1)
        .read_to_string(&mut digits)?;
    std::fs::remove_file(file)?;
    Ok(digits)
}

pub async fn serve(digits_file: &std::path::Path, served: &std::path::Path) -> Result<()> {
    let digits = take_digits(digits_file)?;
    let picture = base64::engine::general_purpose::STANDARD.encode(digits_picture(&digits)?);
    let service = PictureServer {
        picture,
        served: served.to_owned(),
    }
    .serve(rmcp::transport::stdio())
    .await?;
    service.waiting().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_qualification_picture_is_a_bounded_picture_of_its_digits() {
        let picture = digits_picture("407198765432").unwrap();
        let other = digits_picture("407198765433").unwrap();

        let (media_type, width, height) = crate::projects::raster(&picture).unwrap();
        assert_eq!(media_type, "image/png");
        assert_eq!((width, height), (1032, 132));
        assert_ne!(picture, other);
        for refused in ["", "4071", "4071987654321", "40719876543a"] {
            assert!(digits_picture(refused).is_err(), "{refused}");
        }
    }
}
