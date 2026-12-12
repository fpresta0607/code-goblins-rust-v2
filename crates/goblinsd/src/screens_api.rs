use crate::{
    control::{ApiResult, Control},
    frame_socket::{
        self, Button, FrameLimits, FrameSource, KeyAction, KeyInput, Pending, PointerAction,
        PointerInput,
    },
};
use axum::{
    Json, Router,
    extract::{Path, State, WebSocketUpgrade},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use goblins_core::{
    driving::DriverState,
    pictures::MAX_PICTURE_BYTES,
    screens::{OwnerInput, SCREEN_MEDIA_TYPE, Screen, browser_key_symbol},
};
use serde_json::json;
use std::{collections::BTreeSet, sync::Arc, time::Duration};
use tokio::sync::{Mutex, watch};

pub const SCREEN_PROTOCOL: &str = "goblins-screen";
pub const SCREEN_LIMITS: FrameLimits = FrameLimits {
    frames_per_second: 15,
    max_frame_bytes: MAX_PICTURE_BYTES,
    max_inbound_bytes: 4 * 1024,
    max_inbound_per_second: 250,
    ping_every: Duration::from_secs(15),
};
const LISTED_ACTIONS: usize = 100;
const NOT_LIFTED: &str =
    "a key or button the owner held could not be lifted, so Goblins ended this screen";
const WHEEL_STEP: i16 = 100;
const MAX_WHEEL_STEPS: i16 = 10;

pub fn routes() -> Router<Control> {
    Router::new()
        .route("/v2/screens/{project_id}", delete(end_screen))
        .route("/v2/screens/{project_id}/ticket", post(ticket))
        .route("/v2/screens/{project_id}/ws", get(socket))
        .route("/v2/computer/{project_id}/actions", get(actions))
        .route("/v2/computer/{project_id}/pictures/{sha256}", get(picture))
}

fn answer(status: StatusCode, error: &str) -> Response {
    (status, Json(json!({"error": error}))).into_response()
}

async fn ticket(State(c): State<Control>, Path(project_id): Path<String>) -> ApiResult<Response> {
    let screens = c.app.computer.screens();
    if screens.running(&project_id).await.is_none() {
        let said = match screens.ended(&project_id).await {
            Some(reason) => format!("this quest's screen ended: {reason}"),
            None => "this quest has no screen running".into(),
        };
        return Ok(answer(StatusCode::NOT_FOUND, &said));
    }
    let ticket = c.app.screen_tickets.mint(project_id.clone()).await?;
    Ok(Json(json!({
        "ticket": ticket,
        "protocol": SCREEN_PROTOCOL,
        "path": format!("/v2/screens/{project_id}/ws"),
    }))
    .into_response())
}

async fn end_screen(
    State(c): State<Control>,
    Path(project_id): Path<String>,
) -> ApiResult<Response> {
    if !c.app.computer.screens().stop(&project_id).await? {
        return Ok(answer(
            StatusCode::NOT_FOUND,
            "this quest has no screen running",
        ));
    }
    Ok(Json(json!({"ended": true})).into_response())
}

async fn socket(
    State(c): State<Control>,
    Path(project_id): Path<String>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> ApiResult<Response> {
    let offered = headers
        .get(header::SEC_WEBSOCKET_PROTOCOL)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    let Some(ticket) = frame_socket::ticket_in_protocols(offered, SCREEN_PROTOCOL) else {
        return Ok(answer(StatusCode::FORBIDDEN, "a screen ticket is required"));
    };
    if !c.app.screen_tickets.redeem(&ticket, &project_id).await {
        return Ok(answer(
            StatusCode::FORBIDDEN,
            "the screen ticket is unknown, used, expired or for another screen",
        ));
    }
    let Some(screen) = c.app.computer.screens().running(&project_id).await else {
        return Ok(answer(
            StatusCode::NOT_FOUND,
            "this quest has no screen running",
        ));
    };
    let source: Arc<dyn FrameSource> = Arc::new(ScreenFrames {
        screen,
        held: Mutex::new(Held::default()),
    });
    let viewing = c.app.screen_viewers.admit(&project_id);
    let tracked = c.app.engine_stop.tasks.token();
    let shutdown = c.app.engine_stop.token.clone();
    Ok(upgrade
        .protocols([SCREEN_PROTOCOL])
        .max_message_size(SCREEN_LIMITS.max_inbound_bytes)
        .max_frame_size(SCREEN_LIMITS.max_inbound_bytes)
        .on_upgrade(move |socket| async move {
            let _tracked = tracked;
            if shutdown.is_cancelled() {
                return;
            }
            match viewing {
                Some(_viewing) => {
                    frame_socket::serve(socket, source, SCREEN_LIMITS, shutdown).await
                }
                None => frame_socket::refuse(socket, "too_many_viewers").await,
            }
        }))
}

async fn actions(State(c): State<Control>, Path(project_id): Path<String>) -> ApiResult<Response> {
    let gone = c
        .app
        .computer
        .no_longer_kept(&project_id, LISTED_ACTIONS)
        .await?;
    Ok(Json(json!({
        "actions": c.app.computer.actions(&project_id, LISTED_ACTIONS).await?,
        "no_longer_kept": gone.actions,
        "dropped": gone.dropped,
    }))
    .into_response())
}

async fn picture(
    State(c): State<Control>,
    Path((project_id, sha256)): Path<(String, String)>,
) -> ApiResult<Response> {
    let Some((picture, bytes)) = c.app.computer.picture(&project_id, &sha256).await? else {
        return Ok(if c.app.computer.made_room(&project_id, &sha256).await? {
            answer(StatusCode::GONE, goblins_core::shows::MADE_ROOM)
        } else {
            answer(StatusCode::NOT_FOUND, "this picture is not kept")
        });
    };
    Ok(([(header::CONTENT_TYPE, picture.media_type)], bytes).into_response())
}

struct ScreenFrames {
    screen: Arc<Screen>,
    held: Mutex<Held>,
}

#[derive(Default)]
struct Held {
    buttons: BTreeSet<u8>,
    keys: BTreeSet<u32>,
}

impl ScreenFrames {
    async fn pass(&self, input: OwnerInput) -> anyhow::Result<()> {
        let mut held = self.held.lock().await;
        match input {
            OwnerInput::Button {
                button,
                is_pressed: true,
            } => {
                held.buttons.insert(button);
            }
            OwnerInput::Key {
                symbol,
                is_pressed: true,
            } => {
                held.keys.insert(symbol);
            }
            _ => {}
        }
        self.screen.input(input).await?;
        match input {
            OwnerInput::Button {
                button,
                is_pressed: false,
            } => {
                held.buttons.remove(&button);
            }
            OwnerInput::Key {
                symbol,
                is_pressed: false,
            } => {
                held.keys.remove(&symbol);
            }
            _ => {}
        }
        Ok(())
    }

    async fn let_go(&self) -> anyhow::Result<()> {
        let mut held = self.held.lock().await;
        let lifts = held
            .buttons
            .iter()
            .map(|button| OwnerInput::Button {
                button: *button,
                is_pressed: false,
            })
            .chain(held.keys.iter().map(|symbol| OwnerInput::Key {
                symbol: *symbol,
                is_pressed: false,
            }))
            .collect::<Vec<_>>();
        for lift in lifts {
            if let Err(error) = self.screen.input(lift).await {
                self.screen.fail(NOT_LIFTED).await;
                return Err(error.context(NOT_LIFTED));
            }
            match lift {
                OwnerInput::Button { button, .. } => held.buttons.remove(&button),
                OwnerInput::Key { symbol, .. } => held.keys.remove(&symbol),
                OwnerInput::Pointer { .. } => false,
            };
        }
        Ok(())
    }
}

fn pointer_inputs(input: &PointerInput, width: u16, height: u16) -> Vec<OwnerInput> {
    let at = OwnerInput::Pointer {
        x: input.x.min(width.saturating_sub(1)),
        y: input.y.min(height.saturating_sub(1)),
    };
    let button = match input.button {
        Button::Left => 1,
        Button::Middle => 2,
        Button::Right => 3,
    };
    let mut inputs = vec![at];
    match input.action {
        PointerAction::Move => {}
        PointerAction::Down | PointerAction::Up => inputs.push(OwnerInput::Button {
            button,
            is_pressed: input.action == PointerAction::Down,
        }),
        PointerAction::Wheel => {
            for (delta, backward, forward) in [(input.delta_y, 4, 5), (input.delta_x, 6, 7)] {
                let steps = (delta.unsigned_abs() / WHEEL_STEP.unsigned_abs())
                    .clamp(u16::from(delta != 0), MAX_WHEEL_STEPS.unsigned_abs());
                let button = if delta < 0 { backward } else { forward };
                for _ in 0..steps {
                    inputs.push(OwnerInput::Button {
                        button,
                        is_pressed: true,
                    });
                    inputs.push(OwnerInput::Button {
                        button,
                        is_pressed: false,
                    });
                }
            }
        }
    }
    inputs
}

impl FrameSource for ScreenFrames {
    fn size(&self) -> (u16, u16) {
        (self.screen.width, self.screen.height)
    }

    fn media_type(&self) -> &'static str {
        SCREEN_MEDIA_TYPE
    }

    fn frame(&self) -> Pending<'_, Vec<u8>> {
        Box::pin(self.screen.frame())
    }

    fn take(&self) -> Pending<'_, bool> {
        Box::pin(async move { Ok(self.screen.driving.take().await.is_ok()) })
    }

    fn release(&self) -> Pending<'_, ()> {
        Box::pin(async move {
            self.let_go().await?;
            self.screen.driving.release().await;
            Ok(())
        })
    }

    fn pointer(&self, input: PointerInput) -> Pending<'_, ()> {
        Box::pin(async move {
            for owner in pointer_inputs(&input, self.screen.width, self.screen.height) {
                self.pass(owner).await?;
            }
            Ok(())
        })
    }

    fn key(&self, input: KeyInput) -> Pending<'_, ()> {
        Box::pin(async move {
            if let Some(symbol) = browser_key_symbol(&input.key) {
                self.pass(OwnerInput::Key {
                    symbol,
                    is_pressed: input.action == KeyAction::Down,
                })
                .await?;
            }
            Ok(())
        })
    }

    fn driver(&self) -> watch::Receiver<DriverState> {
        self.screen.driving.watch()
    }
}
