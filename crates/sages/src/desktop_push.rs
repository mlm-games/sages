use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, mpsc};

use serde::{Deserialize, Serialize};
use zbus::blocking::Connection;
use zbus::zvariant::{OwnedValue, Value};

const CONNECTOR_PATH: &str = "/org/unifiedpush/Connector";
const DISTRIBUTOR_PATH: &str = "/org/unifiedpush/Distributor";
const DISTRIBUTOR_PREFIX: &str = "org.unifiedpush.Distributor.";
const SERVICE_NAME: &str = "org.mlm.sages";
const DESCRIPTION: &str = "Sages Matrix Client";
const REGISTRATION_SUCCEEDED: &str = "REGISTRATION_SUCCEEDED";
const STATE_FILE: &str = "unified_push.json";

type Callback = Box<dyn Fn() + Send + Sync>;
type StringCallback = Box<dyn Fn(String) + Send + Sync>;

#[derive(Clone, Default, Serialize, Deserialize)]
struct Registration {
    token: String,
    distributor: Option<String>,
    endpoint: Option<String>,
}

fn state_path() -> PathBuf {
    crate::platform::data_dir().join(STATE_FILE)
}

impl Registration {
    fn load() -> Self {
        let mut registration: Registration = std::fs::read(state_path())
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        if registration.token.is_empty() {
            registration.token = uuid::Uuid::new_v4().to_string();
            registration.save();
        }
        registration
    }

    fn save(&self) {
        let path = state_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let Ok(text) = serde_json::to_vec_pretty(self) else {
            return;
        };
        let temporary = path.with_extension("json.tmp");
        let write = || -> std::io::Result<()> {
            use std::io::Write;
            use std::os::unix::fs::OpenOptionsExt;
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .open(&temporary)?;
            file.write_all(&text)?;
            file.sync_all()?;
            std::fs::rename(&temporary, &path)
        };
        if let Err(error) = write() {
            log::warn!("unified push state could not be saved: {error}");
        }
    }
}

struct Shared {
    registration: Mutex<Registration>,
    on_message: Mutex<Option<Callback>>,
    on_payload: Mutex<Option<StringCallback>>,
    on_endpoint: Mutex<Option<StringCallback>>,
    worker: Mutex<Option<mpsc::Sender<WorkerCommand>>>,
}

impl Shared {
    fn token(&self) -> String {
        self.registration
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .token
            .clone()
    }

    fn endpoint(&self) -> Option<String> {
        self.registration
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .endpoint
            .clone()
    }

    fn distributor(&self) -> Option<String> {
        self.registration
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .distributor
            .clone()
    }

    fn update_endpoint(&self, endpoint: String) {
        let changed = {
            let mut registration = self
                .registration
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if registration.endpoint.as_deref() == Some(endpoint.as_str()) {
                false
            } else {
                registration.endpoint = Some(endpoint.clone());
                registration.save();
                true
            }
        };
        if !changed {
            return;
        }
        log::info!("unified push endpoint updated");
        let callback = self
            .on_endpoint
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(callback) = callback.as_ref() {
            callback(endpoint);
        }
    }

    fn clear_endpoint(&self) {
        let mut registration = self
            .registration
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if registration.endpoint.take().is_some() {
            registration.save();
            log::info!("unified push unregistered");
        }
    }

    fn deliver_message(&self, message: Vec<u8>) {
        let payload = String::from_utf8_lossy(&message).into_owned();
        if !payload.is_empty() {
            let callback = self
                .on_payload
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if let Some(callback) = callback.as_ref() {
                callback(payload);
            }
        }
        let callback = self
            .on_message
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(callback) = callback.as_ref() {
            callback();
        }
    }
}

fn shared() -> &'static Arc<Shared> {
    static SHARED: OnceLock<Arc<Shared>> = OnceLock::new();
    SHARED.get_or_init(|| {
        Arc::new(Shared {
            registration: Mutex::new(Registration::load()),
            on_message: Mutex::new(None),
            on_payload: Mutex::new(None),
            on_endpoint: Mutex::new(None),
            worker: Mutex::new(None),
        })
    })
}

pub fn set_listeners(
    on_message: impl Fn() + Send + Sync + 'static,
    on_payload: impl Fn(String) + Send + Sync + 'static,
    on_endpoint: impl Fn(String) + Send + Sync + 'static,
) {
    let shared = shared();
    *shared.on_message.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(on_message));
    *shared.on_payload.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(on_payload));
    *shared.on_endpoint.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(on_endpoint));
}

pub fn distributors() -> Vec<(String, String)> {
    let Ok(connection) = Connection::session() else {
        return Vec::new();
    };
    bus_names(&connection)
        .into_iter()
        .map(|bus| {
            let name = bus.rsplit('.').next().unwrap_or(&bus).to_string();
            (bus, name)
        })
        .collect()
}

fn bus_names(connection: &Connection) -> Vec<String> {
    let mut names = Vec::new();
    for method in ["ListNames", "ListActivatableNames"] {
        let reply = connection.call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            method,
            &(),
        );
        if let Ok(reply) = reply
            && let Ok(list) = reply.body().deserialize::<Vec<String>>()
        {
            names.extend(list);
        }
    }
    names.retain(|name| name.starts_with(DISTRIBUTOR_PREFIX));
    names.sort();
    names.dedup();
    names
}

fn choose_distributor(available: &[String], saved: Option<String>) -> Option<String> {
    if let Some(saved) = saved
        && available.contains(&saved)
    {
        return Some(saved);
    }
    if let Ok(preferred) = std::env::var("UNIFIEDPUSH_DISTRIBUTOR")
        && available.contains(&preferred)
    {
        return Some(preferred);
    }
    match available {
        [only] => Some(only.clone()),
        _ => None,
    }
}

pub fn select(package: &str) -> bool {
    if !package.starts_with(DISTRIBUTOR_PREFIX) {
        return false;
    }
    let shared = shared();
    {
        let mut registration = shared
            .registration
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if registration.distributor.as_deref() == Some(package) {
            return true;
        }
        registration.distributor = Some(package.to_string());
        registration.save();
    }
    ensure_worker(shared);
    send(WorkerCommand::Register);
    true
}

pub fn endpoint() -> Option<String> {
    shared().endpoint()
}

pub fn register() {
    let shared = shared();
    ensure_worker(shared);
    send(WorkerCommand::Register);
}

fn send(command: WorkerCommand) {
    let shared = shared();
    let worker = shared
        .worker
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if let Some(sender) = worker.as_ref() {
        let _ = sender.send(command);
    }
}

#[derive(Clone, Copy)]
enum WorkerCommand {
    Register,
    Unregister,
}

fn ensure_worker(shared: &Arc<Shared>) {
    let mut worker = shared
        .worker
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if worker.is_some() {
        return;
    }
    let (sender, receiver) = mpsc::channel();
    *worker = Some(sender);
    let shared = shared.clone();
    let cleanup = shared.clone();
    if let Err(error) = std::thread::Builder::new()
        .name("unified-push".to_string())
        .spawn(move || {
            run_worker(shared, receiver);
            cleanup
                .worker
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take();
        })
    {
        log::warn!("unified push worker could not start: {error}");
        worker.take();
    }
}

fn run_worker(shared: Arc<Shared>, commands: mpsc::Receiver<WorkerCommand>) {
    let connection = match Connection::session() {
        Ok(connection) => connection,
        Err(error) => {
            log::warn!("unified push session bus unavailable: {error}");
            return;
        }
    };
    if let Err(error) = connection.request_name(SERVICE_NAME) {
        log::warn!("unified push service name unavailable: {error}");
        return;
    }
    let modern = Connector2 {
        shared: shared.clone(),
    };
    if let Err(error) = connection.object_server().at(CONNECTOR_PATH, modern) {
        log::warn!("unified push connector could not be exported: {error}");
        return;
    }
    let legacy = Connector1 {
        shared: shared.clone(),
    };
    if let Err(error) = connection.object_server().at(CONNECTOR_PATH, legacy) {
        log::warn!("unified push legacy connector could not be exported: {error}");
    }

    let mut active: Option<String> = None;
    for command in commands {
        match command {
            WorkerCommand::Register => {
                let token = shared.token();
                let available = bus_names(&connection);
                let Some(distributor) = choose_distributor(&available, shared.distributor()) else {
                    log::info!("unified push has no distributor to register with");
                    continue;
                };
                if active.as_deref() != Some(distributor.as_str())
                    && let Some(previous) = active.take()
                {
                    unregister(&connection, &previous, &token);
                }
                match register_with(&connection, &distributor, &token) {
                    Ok(()) => {
                        log::info!("unified push registered with {distributor}");
                        active = Some(distributor);
                    }
                    Err(error) => {
                        log::warn!("unified push registration with {distributor} failed: {error}");
                    }
                }
            }
            WorkerCommand::Unregister => {
                let token = shared.token();
                if let Some(previous) = active.take() {
                    unregister(&connection, &previous, &token);
                }
            }
        }
    }
}

fn registration_args<'a>(service: &'a str, token: &'a str) -> HashMap<&'a str, Value<'a>> {
    let mut args = HashMap::new();
    args.insert("service", Value::from(service));
    args.insert("token", Value::from(token));
    args.insert("description", Value::from(DESCRIPTION));
    args
}

fn register_with(connection: &Connection, distributor: &str, token: &str) -> Result<(), String> {
    let modern = connection.call_method(
        Some(distributor),
        DISTRIBUTOR_PATH,
        Some("org.unifiedpush.Distributor2"),
        "Register",
        &(registration_args(SERVICE_NAME, token),),
    );
    if let Ok(reply) = modern {
        let result = reply
            .body()
            .deserialize::<HashMap<String, OwnedValue>>()
            .map_err(|error| error.to_string())?;
        let success = result
            .get("success")
            .and_then(|value| String::try_from(value.clone()).ok())
            .unwrap_or_default();
        if success == REGISTRATION_SUCCEEDED {
            return Ok(());
        }
        let reason = result
            .get("reason")
            .and_then(|value| String::try_from(value.clone()).ok())
            .unwrap_or_else(|| "registration failed".to_string());
        return Err(reason);
    }
    let reply = connection
        .call_method(
            Some(distributor),
            DISTRIBUTOR_PATH,
            Some("org.unifiedpush.Distributor1"),
            "Register",
            &(SERVICE_NAME, token, DESCRIPTION),
        )
        .map_err(|error| error.to_string())?;
    let (state, reason): (String, String) = reply
        .body()
        .deserialize()
        .map_err(|error| error.to_string())?;
    if state == REGISTRATION_SUCCEEDED {
        Ok(())
    } else {
        Err(reason)
    }
}

fn unregister(connection: &Connection, distributor: &str, token: &str) {
    let mut args: HashMap<&str, Value<'_>> = HashMap::new();
    args.insert("token", Value::from(token));
    if connection
        .call_method(
            Some(distributor),
            DISTRIBUTOR_PATH,
            Some("org.unifiedpush.Distributor2"),
            "Unregister",
            &(args,),
        )
        .is_ok()
    {
        return;
    }
    let _ = connection.call_method(
        Some(distributor),
        DISTRIBUTOR_PATH,
        Some("org.unifiedpush.Distributor1"),
        "Unregister",
        &(SERVICE_NAME, token),
    );
}

fn argument<T: TryFrom<OwnedValue>>(args: &HashMap<String, OwnedValue>, key: &str) -> Option<T> {
    args.get(key)
        .and_then(|value| T::try_from(value.clone()).ok())
}

fn token_matches(shared: &Shared, args: &HashMap<String, OwnedValue>) -> bool {
    argument::<String>(args, "token").is_some_and(|token| token == shared.token())
}

struct Connector2 {
    shared: Arc<Shared>,
}

#[zbus::interface(name = "org.unifiedpush.Connector2")]
impl Connector2 {
    fn message(&self, args: HashMap<String, OwnedValue>) -> HashMap<String, OwnedValue> {
        let mut reply = HashMap::new();
        if !token_matches(&self.shared, &args) {
            return reply;
        }
        if let Some(message) = argument::<Vec<u8>>(&args, "message") {
            self.shared.deliver_message(message);
        }
        if let Some(id) = argument::<String>(&args, "id")
            && !id.is_empty()
        {
            reply.insert(
                "id".to_string(),
                OwnedValue::from(zbus::zvariant::Str::from(id.as_str())),
            );
        }
        reply
    }

    fn new_endpoint(&self, args: HashMap<String, OwnedValue>) -> HashMap<String, OwnedValue> {
        if token_matches(&self.shared, &args)
            && let Some(endpoint) = argument::<String>(&args, "endpoint")
        {
            self.shared.update_endpoint(endpoint);
        }
        HashMap::new()
    }

    fn unregistered(&self, args: HashMap<String, OwnedValue>) -> HashMap<String, OwnedValue> {
        if token_matches(&self.shared, &args) {
            self.shared.clear_endpoint();
        }
        HashMap::new()
    }
}

struct Connector1 {
    shared: Arc<Shared>,
}

#[zbus::interface(name = "org.unifiedpush.Connector1")]
impl Connector1 {
    fn new_endpoint(&self, token: String, endpoint: String) {
        if token == self.shared.token() {
            self.shared.update_endpoint(endpoint);
        }
    }

    fn message(&self, token: String, message: Vec<u8>, _message_identifier: String) {
        if token == self.shared.token() {
            self.shared.deliver_message(message);
        }
    }

    fn unregistered(&self, token: String) {
        if token == self.shared.token() {
            self.shared.clear_endpoint();
        }
    }
}
