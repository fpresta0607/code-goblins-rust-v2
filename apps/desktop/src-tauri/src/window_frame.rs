use serde::Deserialize;
use tauri::{LogicalPosition, Manager, State, WebviewWindow, Wry, menu::Submenu};

use crate::{Shell, connection};

pub fn script() -> String {
    let frame = include_str!("window-frame.js");
    let mark = include_str!("../../../web/src/assets/goblin-mark.svg");
    format!("({frame})('{}', `{mark}`);", std::env::consts::OS)
}

pub fn notice(window: &WebviewWindow, title: &str) {
    let _ = window.set_title(title);
    let detail = serde_json::json!(title.trim_start_matches("Code Goblins | "));
    let _ = window.eval(format!(
        "window.dispatchEvent(new CustomEvent('goblins-notice', {{detail: {detail}}}))"
    ));
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WindowAction {
    Menu,
    Drag,
    Toggle,
    Minimize,
    Close,
    State,
}

#[tauri::command]
pub async fn window_action(
    window: WebviewWindow,
    shell: State<'_, Shell>,
    action: WindowAction,
) -> Result<bool, &'static str> {
    let page = window.url().map_err(|_| "Window unavailable")?;
    let connected = shell
        .origin
        .lock()
        .map_err(|_| "Engine unavailable")?
        .clone();
    if window.label() != "workshop" || !connection::allowed_navigation(&page, connected.as_ref()) {
        return Err("Workshop unavailable");
    }
    match action {
        WindowAction::Menu => {
            let menu = window.state::<Submenu<Wry>>();
            window.popup_menu_at(menu.inner(), LogicalPosition::new(16.0, 40.0))
        }
        WindowAction::Drag => window.start_dragging(),
        WindowAction::Toggle => {
            let maximized = window.is_maximized().map_err(|_| "Window unavailable")?;
            if maximized {
                window.unmaximize()
            } else {
                window.maximize()
            }
        }
        WindowAction::Minimize => window.minimize(),
        WindowAction::Close => window.close(),
        WindowAction::State => return window.is_maximized().map_err(|_| "Window unavailable"),
    }
    .map_err(|_| "Window unavailable")?;
    Ok(false)
}
