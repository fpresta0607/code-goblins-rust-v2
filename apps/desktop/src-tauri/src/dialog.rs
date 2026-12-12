use crate::status::{Checked, Work};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    RestartController,
    StopEngine,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Prompt {
    pub title: &'static str,
    pub body: String,
    pub confirm: Option<&'static str>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Plan {
    NothingToStop,
    Confirm(Prompt),
    Refuse { prompt: Prompt, line: String },
}

impl Action {
    pub fn name(self) -> &'static str {
        match self {
            Self::RestartController => "Restart controller",
            Self::StopEngine => "Stop engine",
        }
    }

    pub fn not_done(self) -> &'static str {
        match self {
            Self::RestartController => "Not restarted",
            Self::StopEngine => "Not stopped",
        }
    }

    pub fn cancelled(self) -> String {
        format!("{}: cancelled", self.not_done())
    }

    fn question(self) -> &'static str {
        match self {
            Self::RestartController => {
                "Restart the controller? It stops now and starts again at once."
            }
            Self::StopEngine => "Stop the engine? It stays stopped until you start it again.",
        }
    }
}

pub fn plan(action: Action, checked: Checked) -> Plan {
    match checked {
        Checked::NotRunning => Plan::NothingToStop,
        Checked::Running(work) if work.is_idle() => Plan::Confirm(Prompt {
            title: action.name(),
            body: format!(
                "Nothing is running or queued: {}.\n\n{}\n\nHerdr Core terminals are left as they are.",
                work.summary(),
                action.question()
            ),
            confirm: Some(action.name()),
        }),
        Checked::Running(work) => refusal(
            action,
            format!(
                "The engine keeps running for {}.\n\nWait for this work to finish or cancel it, then try again.",
                work.summary()
            ),
            work_line(action, work),
        ),
        Checked::Unconfirmed => refusal(
            action,
            "The engine did not say what it is running, so it was left as it is.".to_string(),
            format!(
                "{}: the engine did not say what it is running",
                action.not_done()
            ),
        ),
    }
}

fn work_line(action: Action, work: Work) -> String {
    format!(
        "{}: the engine keeps running for {}",
        action.not_done(),
        work.summary()
    )
}

fn refusal(action: Action, body: String, line: String) -> Plan {
    Plan::Refuse {
        prompt: Prompt {
            title: action.name(),
            body,
            confirm: None,
        },
        line,
    }
}

#[cfg(any(target_os = "macos", test))]
fn apple_script(prompt: &Prompt) -> String {
    let quoted = |text: &str| format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""));
    let buttons = match prompt.confirm {
        Some(confirm) => format!(
            "{{\"Cancel\", {}}} default button 1 cancel button 1 with icon caution",
            quoted(confirm)
        ),
        None => "{\"OK\"} default button 1".to_string(),
    };
    format!(
        "display dialog {} with title {} buttons {buttons}",
        quoted(&prompt.body),
        quoted(prompt.title)
    )
}

#[cfg(windows)]
pub fn ask(_app: &tauri::AppHandle, prompt: &Prompt) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IDOK, MB_DEFBUTTON2, MB_ICONINFORMATION, MB_ICONQUESTION, MB_OK, MB_OKCANCEL,
        MB_SETFOREGROUND, MB_TASKMODAL, MessageBoxW,
    };
    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (text, caption) = (wide(&prompt.body), wide(prompt.title));
    let style = if prompt.confirm.is_some() {
        MB_OKCANCEL | MB_DEFBUTTON2 | MB_ICONQUESTION
    } else {
        MB_OK | MB_ICONINFORMATION
    };
    // SAFETY: both buffers are null terminated and outlive the call, and no owner window is given.
    let answer = unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            caption.as_ptr(),
            style | MB_SETFOREGROUND | MB_TASKMODAL,
        )
    };
    prompt.confirm.is_some() && answer == IDOK
}

#[cfg(target_os = "macos")]
pub fn ask(_app: &tauri::AppHandle, prompt: &Prompt) -> bool {
    std::process::Command::new("/usr/bin/osascript")
        .arg("-e")
        .arg(apple_script(prompt))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

#[cfg(target_os = "linux")]
pub fn ask(app: &tauri::AppHandle, prompt: &Prompt) -> bool {
    use gtk::prelude::*;
    let (sender, receiver) = std::sync::mpsc::channel();
    let title = prompt.title;
    let body = prompt.body.clone();
    let confirm = prompt.confirm;
    let shown = app.run_on_main_thread(move || {
        let (kind, buttons) = match confirm {
            Some(_) => (gtk::MessageType::Question, gtk::ButtonsType::None),
            None => (gtk::MessageType::Info, gtk::ButtonsType::Ok),
        };
        let dialog = gtk::MessageDialog::new(
            None::<&gtk::Window>,
            gtk::DialogFlags::MODAL,
            kind,
            buttons,
            &body,
        );
        dialog.set_title(title);
        if let Some(label) = confirm {
            dialog.add_button("Cancel", gtk::ResponseType::Cancel);
            dialog.add_button(label, gtk::ResponseType::Accept);
            dialog.set_default_response(gtk::ResponseType::Cancel);
        }
        let answer = dialog.run();
        dialog.close();
        let _ = sender.send(answer == gtk::ResponseType::Accept);
    });
    shown.is_ok() && receiver.recv().unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK: Work = Work {
        turns: 1,
        queued_messages: 0,
        active_jobs: 0,
        queued_jobs: 2,
    };
    const IDLE: Work = Work {
        turns: 0,
        queued_messages: 0,
        active_jobs: 0,
        queued_jobs: 0,
    };

    #[test]
    fn an_idle_engine_is_stopped_or_restarted_only_after_the_owner_confirms_with_the_counts_shown()
    {
        for action in [Action::RestartController, Action::StopEngine] {
            let Plan::Confirm(prompt) = plan(action, Checked::Running(IDLE)) else {
                panic!("an idle engine asks first");
            };

            assert_eq!(prompt.title, action.name());
            assert_eq!(prompt.confirm, Some(action.name()));
            assert!(
                prompt
                    .body
                    .contains("0 turns, 0 messages waiting, 0 jobs running and 0 queued")
            );
        }
    }

    #[test]
    fn work_that_is_running_keeps_the_refusal_and_the_dialog_names_it() {
        let Plan::Refuse { prompt, line } = plan(Action::StopEngine, Checked::Running(WORK)) else {
            panic!("running work is refused");
        };

        assert_eq!(prompt.confirm, None);
        assert!(
            prompt
                .body
                .contains("1 turn, 0 messages waiting, 0 jobs running and 2 queued")
        );
        assert_eq!(
            line,
            "Not stopped: the engine keeps running for 1 turn, 0 messages waiting, 0 jobs running and 2 queued"
        );
    }

    #[test]
    fn an_engine_that_is_not_running_needs_no_confirmation_and_one_that_did_not_answer_is_left_alone()
     {
        assert_eq!(
            plan(Action::StopEngine, Checked::NotRunning),
            Plan::NothingToStop
        );
        let Plan::Refuse { line, .. } = plan(Action::RestartController, Checked::Unconfirmed)
        else {
            panic!("an unconfirmed engine is left as it is");
        };
        assert_eq!(
            line,
            "Not restarted: the engine did not say what it is running"
        );
    }

    #[test]
    fn the_mac_dialog_quotes_what_it_shows() {
        let prompt = Prompt {
            title: "Stop engine",
            body: "say \"hi\"\\n".to_string(),
            confirm: Some("Stop engine"),
        };

        assert_eq!(
            apple_script(&prompt),
            "display dialog \"say \\\"hi\\\"\\\\n\" with title \"Stop engine\" buttons {\"Cancel\", \"Stop engine\"} default button 1 cancel button 1 with icon caution"
        );
    }
}
