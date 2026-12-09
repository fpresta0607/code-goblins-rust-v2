use crate::{
    computer::{ScreenAction, character_symbol, key_symbol},
    pictures::{MAX_PICTURE_BYTES, png},
    screens::{ENDED_FILE, OwnerInput, SCREEN_MEDIA_TYPE, SCREEN_SOCKETS},
};
use anyhow::{Context, Result, anyhow, ensure};
use base64::Engine;
use rmcp::{
    ErrorData as McpError, ServerHandler, ServiceExt,
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
        ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
    },
    service::{RequestContext, RoleServer},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::Path,
    process::Stdio,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{io::AsyncBufReadExt, sync::Semaphore};
use x11rb::{
    connection::{Connection, RequestConnection},
    protocol::{
        xproto::{
            BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, ConnectionExt as _, ImageFormat, ImageOrder,
            KEY_PRESS_EVENT, KEY_RELEASE_EVENT, MOTION_NOTIFY_EVENT, Window,
        },
        xtest::{self, ConnectionExt as _},
    },
    rust_connection::{DefaultStream, RustConnection},
    wrapper::ConnectionExt as _,
};

const READY_LIMIT: Duration = Duration::from_secs(15);
const WAITING_CALLS: usize = 4;
const SHIFT: u32 = 0xffe1;

struct Keyboard {
    first: u8,
    per_code: usize,
    symbols: Vec<u32>,
    spare: Vec<u8>,
    placed: BTreeMap<u32, u8>,
}

impl Keyboard {
    fn read(connection: &RustConnection) -> Result<Self> {
        let setup = connection.setup();
        let (first, last) = (setup.min_keycode, setup.max_keycode);
        let mapping = connection
            .get_keyboard_mapping(first, last - first + 1)?
            .reply()?;
        let per_code = usize::from(mapping.keysyms_per_keycode);
        ensure!(per_code > 0, "the display reported an empty keyboard");
        let spare = (first..=last)
            .zip(mapping.keysyms.chunks(per_code))
            .filter(|(_, symbols)| symbols.iter().all(|symbol| *symbol == 0))
            .map(|(code, _)| code)
            .collect();
        Ok(Self {
            first,
            per_code,
            symbols: mapping.keysyms,
            spare,
            placed: BTreeMap::new(),
        })
    }

    fn find(&self, symbol: u32) -> Option<(u8, bool)> {
        self.symbols
            .chunks(self.per_code)
            .enumerate()
            .find_map(|(index, symbols)| {
                let code = self.first.checked_add(u8::try_from(index).ok()?)?;
                match symbols.iter().position(|found| *found == symbol) {
                    Some(0) => Some((code, false)),
                    Some(1) => Some((code, true)),
                    _ => None,
                }
            })
    }

    fn code(&mut self, connection: &RustConnection, symbol: u32) -> Result<(u8, bool)> {
        if let Some(found) = self.find(symbol) {
            return Ok(found);
        }
        if let Some(code) = self.placed.get(&symbol) {
            return Ok((*code, false));
        }
        let code = match self.spare.pop() {
            Some(code) => code,
            None => {
                self.placed
                    .pop_first()
                    .context("the display has no free key for this character")?
                    .1
            }
        };
        connection.change_keyboard_mapping(
            1,
            code,
            u8::try_from(self.per_code)?,
            &vec![symbol; self.per_code],
        )?;
        connection.sync()?;
        self.placed.insert(symbol, code);
        Ok((code, false))
    }
}

struct Display {
    connection: Arc<RustConnection>,
    root: Window,
    width: u16,
    height: u16,
    keyboard: Keyboard,
}

impl Display {
    fn connect(socket: &Path, width: u16, height: u16) -> Result<Self> {
        let stream = std::os::unix::net::UnixStream::connect(socket)
            .context("the screen's display socket did not answer")?;
        let (stream, _) = DefaultStream::from_unix_stream(stream)?;
        let connection = RustConnection::connect_to_stream(stream, 0)?;
        connection
            .extension_information(xtest::X11_EXTENSION_NAME)?
            .context("the screen's display has no input extension")?;
        connection.xtest_get_version(2, 2)?.reply()?;
        let setup = connection.setup();
        ensure!(
            setup.image_byte_order == ImageOrder::LSB_FIRST
                && setup
                    .pixmap_formats
                    .iter()
                    .any(|format| format.depth == 24 && format.bits_per_pixel == 32),
            "the screen's display keeps pixels in a layout Goblins does not read"
        );
        let screen = setup.roots.first().context("the display has no screen")?;
        ensure!(
            screen.width_in_pixels == width
                && screen.height_in_pixels == height
                && screen.root_depth == 24,
            "the display is not the {width} by {height} screen Goblins started"
        );
        let root = screen.root;
        let keyboard = Keyboard::read(&connection)?;
        Ok(Self {
            connection: Arc::new(connection),
            root,
            width,
            height,
            keyboard,
        })
    }

    fn input(&self, kind: u8, detail: u8, x: i16, y: i16) -> Result<()> {
        self.connection
            .xtest_fake_input(kind, detail, x11rb::CURRENT_TIME, self.root, x, y, 0)?;
        Ok(())
    }

    fn point(&self, x: u16, y: u16) -> Result<()> {
        self.input(MOTION_NOTIFY_EVENT, 0, i16::try_from(x)?, i16::try_from(y)?)
    }

    fn button(&self, button: u8) -> Result<()> {
        self.input(BUTTON_PRESS_EVENT, button, 0, 0)?;
        self.input(BUTTON_RELEASE_EVENT, button, 0, 0)
    }

    fn key(&self, code: u8, is_pressed: bool) -> Result<()> {
        self.input(
            if is_pressed {
                KEY_PRESS_EVENT
            } else {
                KEY_RELEASE_EVENT
            },
            code,
            0,
            0,
        )
    }

    fn holding_keys(
        &mut self,
        codes: &[u8],
        body: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        let mut pressed = Ok(());
        let mut held = 0;
        for code in codes {
            held += 1;
            pressed = self.key(*code, true);
            if pressed.is_err() {
                break;
            }
        }
        let done = pressed.and_then(|()| body(self));
        let lifted = codes[..held]
            .iter()
            .rev()
            .map(|code| self.key(*code, false))
            .fold(Ok(()), Result::and);
        done.and(lifted)
    }

    fn press_symbol(&mut self, symbol: u32) -> Result<()> {
        let (code, needs_shift) = self.keyboard.code(&self.connection, symbol)?;
        let shift = if needs_shift {
            vec![self.keyboard.code(&self.connection, SHIFT)?.0]
        } else {
            Vec::new()
        };
        self.holding_keys(&shift, |display| {
            display.key(code, true)?;
            display.key(code, false)
        })
    }

    fn act(&mut self, action: &ScreenAction) -> Result<Vec<u8>> {
        action.check(self.width, self.height)?;
        match action {
            ScreenAction::Screenshot | ScreenAction::Zoom { .. } => {}
            ScreenAction::Move { x, y } => self.point(*x, *y)?,
            ScreenAction::Click {
                x,
                y,
                button,
                clicks,
            } => {
                self.point(*x, *y)?;
                for _ in 0..*clicks {
                    self.button(button.number())?;
                }
            }
            ScreenAction::Drag {
                from_x,
                from_y,
                to_x,
                to_y,
            } => {
                self.point(*from_x, *from_y)?;
                let moved = self
                    .input(BUTTON_PRESS_EVENT, 1, 0, 0)
                    .and_then(|()| self.point(*to_x, *to_y));
                let released = self.input(BUTTON_RELEASE_EVENT, 1, 0, 0);
                moved.and(released)?;
            }
            ScreenAction::Scroll {
                x,
                y,
                delta_x,
                delta_y,
            } => {
                self.point(*x, *y)?;
                for (delta, backward, forward) in [(*delta_y, 4, 5), (*delta_x, 6, 7)] {
                    for _ in 0..delta.unsigned_abs() {
                        self.button(if delta < 0 { backward } else { forward })?;
                    }
                }
            }
            ScreenAction::Type { text } => {
                for character in text.chars() {
                    self.press_symbol(character_symbol(character))?;
                }
            }
            ScreenAction::Key { keys } => {
                let names = keys.split('+').collect::<Vec<_>>();
                let (last, modifiers) = names.split_last().context("keys names a key")?;
                let mut codes = Vec::new();
                for name in modifiers {
                    let symbol = key_symbol(name).context("an unknown key")?;
                    codes.push(self.keyboard.code(&self.connection, symbol)?.0);
                }
                let last = key_symbol(last).context("an unknown key")?;
                self.holding_keys(&codes, |display| display.press_symbol(last))?;
            }
        }
        self.connection.sync()?;
        match action {
            ScreenAction::Zoom {
                x,
                y,
                width,
                height,
            } => self.picture(*x, *y, *width, *height),
            _ => self.picture(0, 0, self.width, self.height),
        }
    }

    fn owner(&mut self, input: OwnerInput) -> Result<()> {
        input.check(self.width, self.height)?;
        match input {
            OwnerInput::Pointer { x, y } => self.point(x, y)?,
            OwnerInput::Button { button, is_pressed } => self.input(
                if is_pressed {
                    BUTTON_PRESS_EVENT
                } else {
                    BUTTON_RELEASE_EVENT
                },
                button,
                0,
                0,
            )?,
            OwnerInput::Key { symbol, is_pressed } => {
                let (code, _) = self.keyboard.code(&self.connection, symbol)?;
                self.key(code, is_pressed)?;
            }
        }
        self.connection.sync()?;
        Ok(())
    }

    fn picture(&self, x: u16, y: u16, width: u16, height: u16) -> Result<Vec<u8>> {
        let image = self
            .connection
            .get_image(
                ImageFormat::Z_PIXMAP,
                self.root,
                i16::try_from(x)?,
                i16::try_from(y)?,
                width,
                height,
                !0,
            )?
            .reply()?;
        let pixels = usize::from(width) * usize::from(height);
        ensure!(
            image.data.len() == pixels * 4,
            "the display sent a picture of the wrong size"
        );
        let mut colors = Vec::with_capacity(pixels * 3);
        for pixel in image.data.as_chunks::<4>().0 {
            colors.extend_from_slice(&[pixel[2], pixel[1], pixel[0]]);
        }
        let picture = png(u32::from(width), u32::from(height), &colors)?;
        if picture.len() <= MAX_PICTURE_BYTES {
            return Ok(picture);
        }
        let (width, height) = (usize::from(width), usize::from(height));
        let (half_width, half_height) = (width.div_ceil(2), height.div_ceil(2));
        let mut half = Vec::with_capacity(half_width * half_height * 3);
        for y in 0..half_height {
            for x in 0..half_width {
                let block = [(0, 0), (0, 1), (1, 0), (1, 1)]
                    .into_iter()
                    .map(|(down, right)| (y * 2 + down, x * 2 + right))
                    .filter(|&(row, column)| row < height && column < width)
                    .map(|(row, column)| (row * width + column) * 3)
                    .collect::<Vec<_>>();
                for channel in 0..3 {
                    let sum = block
                        .iter()
                        .map(|at| u32::from(colors[at + channel]))
                        .sum::<u32>();
                    half.push(u8::try_from(sum / u32::try_from(block.len())?)?);
                }
            }
        }
        let picture = png(
            u32::try_from(half_width)?,
            u32::try_from(half_height)?,
            &half,
        )?;
        ensure!(
            picture.len() <= MAX_PICTURE_BYTES,
            "the screen's picture is over its limit even at half size"
        );
        Ok(picture)
    }
}

struct ScreenConnector {
    display: Arc<Mutex<Display>>,
    calls: Arc<Semaphore>,
}

enum Answer {
    Picture(Vec<u8>),
    Done,
}

impl ScreenConnector {
    async fn run(&self, request: CallToolRequestParams) -> Result<Answer> {
        let arguments = Value::Object(request.arguments.unwrap_or_default());
        let display = self.display.clone();
        let name = request.name.to_string();
        let Ok(waiting) = self.calls.clone().try_acquire_owned() else {
            return Err(anyhow!(
                "the screen is busy with {WAITING_CALLS} earlier requests; ask again once they are answered"
            ));
        };
        tokio::task::spawn_blocking(move || {
            let _waiting = waiting;
            let mut display = display
                .lock()
                .map_err(|_| anyhow!("the screen's display is unusable"))?;
            match name.as_str() {
                "act" => Ok(Answer::Picture(display.act(&serde_json::from_value::<
                    ScreenAction,
                >(
                    arguments
                )?)?)),
                "frame" => Ok(Answer::Picture(display.act(&ScreenAction::Screenshot)?)),
                "input" => {
                    display.owner(serde_json::from_value::<OwnerInput>(arguments)?)?;
                    Ok(Answer::Done)
                }
                _ => Err(anyhow!("the screen has no such tool")),
            }
        })
        .await?
    }
}

fn tools() -> Vec<Tool> {
    let schema = json!({"type": "object"});
    let object = schema.as_object().cloned().unwrap_or_default();
    vec![
        Tool::new(
            "act",
            "Act on the screen, then return its picture.",
            object.clone(),
        ),
        Tool::new("frame", "Return a picture of the screen.", object.clone()),
        Tool::new(
            "input",
            "Pass the owner's pointer or key to the screen.",
            object,
        ),
    ]
}

impl ServerHandler for ScreenConnector {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build()).with_server_info(
            Implementation::new("goblins-screen", env!("CARGO_PKG_VERSION")),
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
        let result = match self.run(request).await {
            Ok(Answer::Picture(picture)) => CallToolResult::success(vec![ContentBlock::image(
                base64::engine::general_purpose::STANDARD.encode(picture),
                SCREEN_MEDIA_TYPE,
            )]),
            Ok(Answer::Done) => CallToolResult::success(vec![ContentBlock::text("done")]),
            Err(error) => CallToolResult::error(vec![ContentBlock::text(format!("{error:#}"))]),
        };
        Ok(result.into())
    }
}

pub async fn serve(number: u16, width: u16, height: u16) -> Result<()> {
    let server = crate::controller::executable_path(Path::new("Xvfb"), Path::new("/"))
        .context("the screen needs Xvfb, the virtual display")?;
    let mut display_server = crate::agents::async_agent_process(&server)
        .args([
            &crate::screens::display_variable(number),
            "-nolisten",
            "tcp",
            "-nolisten",
            "local",
            "-noreset",
            "-screen",
            "0",
            &format!("{width}x{height}x24"),
            "-displayfd",
            "1",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let announced = display_server
        .stdout
        .take()
        .context("the virtual display gave no way to say it is ready")?;
    let mut ready = String::new();
    tokio::time::timeout(
        READY_LIMIT,
        tokio::io::BufReader::new(announced).read_line(&mut ready),
    )
    .await
    .context("the virtual display did not start in time")??;
    ensure!(
        ready.trim() == number.to_string(),
        "the virtual display did not start on its own socket"
    );
    let socket = Path::new(SCREEN_SOCKETS).join(format!("X{number}"));
    let display =
        tokio::task::spawn_blocking(move || Display::connect(&socket, width, height)).await??;
    let (broken, closed) = tokio::sync::oneshot::channel();
    let watched = display.connection.clone();
    std::thread::spawn(move || {
        let error = loop {
            if let Err(error) = watched.wait_for_event() {
                break error;
            }
        };
        let _ = broken.send(error.to_string());
    });
    let service = ScreenConnector {
        display: Arc::new(Mutex::new(display)),
        calls: Arc::new(Semaphore::new(WAITING_CALLS)),
    }
    .serve(rmcp::transport::stdio())
    .await?;
    let reason = tokio::select! {
        biased;
        stopped = display_server.wait() => match stopped {
            Ok(status) => format!("the virtual display stopped ({status})"),
            Err(error) => format!("the virtual display stopped: {error}"),
        },
        closed = closed => match display_server.try_wait() {
            Ok(Some(status)) => format!("the virtual display stopped ({status})"),
            _ => format!(
                "the screen's connection to its virtual display closed: {}",
                closed.unwrap_or_default()
            ),
        },
        waited = service.waiting() => {
            waited?;
            display_server.kill().await?;
            return Ok(());
        }
    };
    std::fs::write(Path::new(SCREEN_SOCKETS).join(ENDED_FILE), &reason)?;
    Err(anyhow!(reason))
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    const TEST_DISPLAY: u16 = 4406;

    async fn display(folder: &Path) -> (tokio::process::Child, Display) {
        let bubblewrap =
            crate::controller::executable_path(Path::new("bwrap"), Path::new("/")).unwrap();
        let mut server = crate::agents::async_agent_process(&bubblewrap)
            .args([
                "--dev-bind",
                "/",
                "/",
                "--tmpfs",
                "/tmp",
                "--unshare-net",
                "--bind",
            ])
            .arg(folder)
            .args([
                SCREEN_SOCKETS,
                "--die-with-parent",
                "--",
                "Xvfb",
                &crate::screens::display_variable(TEST_DISPLAY),
                "-nolisten",
                "tcp",
                "-noreset",
                "-screen",
                "0",
                "64x64x24",
                "-displayfd",
                "1",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let mut ready = String::new();
        tokio::io::BufReader::new(server.stdout.take().unwrap())
            .read_line(&mut ready)
            .await
            .unwrap();
        assert_eq!(ready.trim(), TEST_DISPLAY.to_string());
        let socket = folder.join(format!("X{TEST_DISPLAY}"));
        let display = tokio::task::spawn_blocking(move || Display::connect(&socket, 64, 64))
            .await
            .unwrap()
            .unwrap();
        (server, display)
    }

    #[tokio::test]
    async fn a_key_sequence_that_fails_part_way_lifts_what_it_held() {
        let folder = tempfile::tempdir().unwrap();
        let (_server, mut display) = display(folder.path()).await;
        display.keyboard.spare.clear();
        display.keyboard.placed.clear();
        let control = display
            .keyboard
            .code(&display.connection, 0xffe3)
            .unwrap()
            .0;

        let pressed = display.holding_keys(&[control], |display| {
            display.press_symbol(character_symbol('\u{2603}'))
        });

        let keys = display
            .connection
            .query_keymap()
            .unwrap()
            .reply()
            .unwrap()
            .keys;
        assert!(pressed.is_err());
        assert!(keys.iter().all(|byte| *byte == 0), "{keys:?}");
    }
}
