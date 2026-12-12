use crate::control::Control;
use goblins_core::{
    phone::{DEFAULT_PORT, PhoneSettings, PhoneSettingsStore},
    state::{StateError, StateStore},
};
use serde::Serialize;
use std::{
    fmt,
    sync::{
        PoisonError, RwLock,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::{net::TcpListener, sync::Mutex, task::JoinHandle};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Serialize)]
pub struct ListenerReport {
    pub port: u16,
    pub origin: Option<String>,
    pub running: bool,
    pub problem: Option<String>,
}

#[derive(Debug)]
pub enum SetUpError {
    Invalid(String),
    SetByFlags,
    PortUnavailable(String),
    State(StateError),
}

impl fmt::Display for SetUpError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(message) | Self::PortUnavailable(message) => formatter.write_str(message),
            Self::SetByFlags => formatter
                .write_str("the phone listener is set by the serve command's flags for this run"),
            Self::State(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for SetUpError {}

impl From<StateError> for SetUpError {
    fn from(error: StateError) -> Self {
        match error {
            StateError::InvalidInput(message) => Self::Invalid(message),
            other => Self::State(other),
        }
    }
}

pub struct PhoneListener {
    store: PhoneSettingsStore,
    current: RwLock<Option<PhoneSettings>>,
    problem: RwLock<Option<String>>,
    is_set_by_flags: AtomicBool,
    server: Mutex<Option<Serving>>,
}

struct Serving {
    task: JoinHandle<()>,
    stop: CancellationToken,
}

impl Serving {
    fn is_running(&self) -> bool {
        !self.task.is_finished()
    }

    async fn end(self) {
        self.stop.cancel();
        if let Err(error) = self.task.await {
            eprintln!("phone listener: {error}");
        }
    }
}

impl PhoneListener {
    pub fn new(store: StateStore) -> Self {
        Self {
            store: PhoneSettingsStore::new(store),
            current: RwLock::new(None),
            problem: RwLock::new(None),
            is_set_by_flags: AtomicBool::new(false),
            server: Mutex::new(None),
        }
    }

    pub fn settings(&self) -> Option<PhoneSettings> {
        self.current
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn adopt(&self, settings: PhoneSettings) {
        *self.current.write().unwrap_or_else(PoisonError::into_inner) = Some(settings);
    }

    fn note(&self, problem: Option<String>) {
        if let Some(problem) = &problem {
            eprintln!("phone listener: {problem}");
        }
        *self.problem.write().unwrap_or_else(PoisonError::into_inner) = problem;
    }

    fn problem(&self) -> Option<String> {
        self.problem
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub async fn start(
        &self,
        control: &Control,
        flags: Option<PhoneSettings>,
    ) -> anyhow::Result<()> {
        let mut server = self.server.lock().await;
        let is_set_by_flags = flags.is_some();
        let settings = match flags {
            Some(settings) => settings,
            None => match self.store.saved().await {
                Ok(Some(settings)) => settings,
                Ok(None) => return Ok(()),
                Err(error) => {
                    self.note(Some(format!(
                        "the saved phone settings cannot be used ({error}); set the phone address again"
                    )));
                    return Ok(());
                }
            },
        };
        self.is_set_by_flags
            .store(is_set_by_flags, Ordering::SeqCst);
        self.adopt(settings.clone());
        match TcpListener::bind(settings.address()).await {
            Ok(listener) => {
                *server = Some(serve(control, listener));
                self.note(None);
                Ok(())
            }
            Err(error) if is_set_by_flags => Err(anyhow::Error::new(error)
                .context(format!("open the phone listener on {}", settings.address()))),
            Err(error) => {
                self.note(Some(format!(
                    "port {} could not be opened: {error}; another program may hold it, and it would receive what Tailscale Serve forwards",
                    settings.address().port()
                )));
                Ok(())
            }
        }
    }

    pub async fn set_up(
        &self,
        control: &Control,
        origin: &str,
        port: u16,
    ) -> Result<PhoneSettings, SetUpError> {
        let mut server = self.server.lock().await;
        if self.is_set_by_flags.load(Ordering::SeqCst) {
            return Err(SetUpError::SetByFlags);
        }
        let settings = PhoneSettings::on_port(origin, port)?;
        let is_serving_the_port = server.as_ref().is_some_and(Serving::is_running)
            && self
                .settings()
                .is_some_and(|running| running.address() == settings.address());
        let listener = if is_serving_the_port {
            None
        } else {
            match TcpListener::bind(settings.address()).await {
                Ok(listener) => Some(listener),
                Err(error) => {
                    let refusal = format!("port {port} could not be opened: {error}");
                    if !server.as_ref().is_some_and(Serving::is_running) {
                        self.note(Some(refusal.clone()));
                    }
                    return Err(SetUpError::PortUnavailable(refusal));
                }
            }
        };
        self.store.save(&settings).await?;
        self.adopt(settings.clone());
        self.note(None);
        if let Some(listener) = listener
            && let Some(previous) = server.replace(serve(control, listener))
        {
            previous.end().await;
        }
        Ok(settings)
    }

    pub async fn report(&self) -> ListenerReport {
        let running = self
            .server
            .lock()
            .await
            .as_ref()
            .is_some_and(Serving::is_running);
        match self.settings() {
            Some(settings) => ListenerReport {
                port: settings.address().port(),
                origin: Some(settings.origin().to_owned()),
                running,
                problem: self.problem(),
            },
            None => ListenerReport {
                port: DEFAULT_PORT,
                origin: None,
                running: false,
                problem: self.problem(),
            },
        }
    }

    pub async fn is_running(&self) -> bool {
        self.report().await.running
    }

    pub async fn stop(&self) {
        if let Some(serving) = self.server.lock().await.take() {
            serving.end().await;
        }
    }
}

fn serve(control: &Control, listener: TcpListener) -> Serving {
    let stop = control.app.engine_stop.token.child_token();
    let router = crate::phone::router(control.clone(), stop.clone());
    Serving {
        task: control
            .app
            .engine_stop
            .tasks
            .spawn(crate::phone_server::serve(
                listener,
                router,
                crate::phone_server::MAX_OPEN_CONNECTIONS,
                stop.clone(),
                control.app.engine_stop.tasks.clone(),
            )),
        stop,
    }
}
