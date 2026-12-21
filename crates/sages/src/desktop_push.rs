use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::Duration;

use zbus::blocking::Connection;
use zbus::zvariant::Value;

const CONNECTOR_PATH: &str = "/org/unifiedpush/Connector";
const DISTRIBUTOR_PATH: &str = "/org/unifiedpush/Distributor";
const DISTRIBUTOR_BUSES: &[&str] = &[
    "org.unifiedpush.Distributor.ntfy",
    "org.unifiedpush.Distributor.sunup",
    "org.unifiedpush.Distributor.gcompat",
    "org.unifiedpush.Distributor.kde",
    "eu.uniformpush.distributor",
];
const REGISTRATION_SUCCEEDED: &str = "REGISTRATION_SUCCEEDED";

type Callback = Box<dyn Fn() + Send + Sync>;
type StringCallback = Box<dyn Fn(String) + Send + Sync>;

struct Shared {
    endpoint: Mutex<Option<String>>,
    distributor: Mutex<Option<String>>,
    on_message: Mutex<Option<Callback>>,
    on_payload: Mutex<Option<StringCallback>>,
    on_endpoint: Mutex<Option<StringCallback>>,
    registering: AtomicBool,
}

fn shared() -> &'static Arc<Shared> {
    static SHARED: OnceLock<Arc<Shared>> = OnceLock::new();
    SHARED.get_or_init(|| {
        Arc::new(Shared {
            endpoint: Mutex::new(None),
            distributor: Mutex::new(None),
            on_message: Mutex::new(None),
            on_payload: Mutex::new(None),
            on_endpoint: Mutex::new(None),
            registering: AtomicBool::new(false),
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
    DISTRIBUTOR_BUSES
        .iter()
        .filter(|bus| name_has_owner(&connection, bus))
        .map(|bus| {
            (
                (*bus).to_string(),
                bus.rsplit('.').next().unwrap_or(bus).to_string(),
            )
        })
        .collect()
}

fn name_has_owner(connection: &Connection, name: &str) -> bool {
    connection
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "NameHasOwner",
            &(name,),
        )
        .ok()
        .and_then(|reply| reply.body().deserialize::<bool>().ok())
        .unwrap_or(false)
}

pub fn select(package: &str) -> bool {
    if !DISTRIBUTOR_BUSES.contains(&package) {
        return false;
    }
    *shared()
        .distributor
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some(package.to_string());
    true
}

pub fn endpoint() -> Option<String> {
    shared()
        .endpoint
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

pub fn register() {
    let shared = shared().clone();
    if shared.registering.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        if let Err(error) = run(shared.clone()) {
            log::warn!("unified push registration failed: {error}");
            shared.registering.store(false, Ordering::SeqCst);
        }
    });
}

struct Connector {
    token: String,
    shared: Arc<Shared>,
}

#[zbus::interface(name = "org.unifiedpush.Connector1")]
impl Connector {
    fn new_endpoint(&self, token: String, endpoint: String) {
        if token != self.token {
            return;
        }
        log::info!("unified push endpoint received");
        *self
            .shared
            .endpoint
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(endpoint.clone());
        let callback = self
            .shared
            .on_endpoint
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(callback) = callback {
            callback(endpoint);
        }
    }

    fn message(&self, token: String, message: Vec<u8>, _message_identifier: String) {
        if token != self.token {
            return;
        }
        let raw = String::from_utf8_lossy(&message).into_owned();
        {
            let callbacks = self
                .shared
                .on_payload
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(callback) = callbacks.as_ref() {
                callback(raw);
            }
        }
        {
            let callbacks = self
                .shared
                .on_message
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(callback) = callbacks.as_ref() {
                callback();
            }
        }
    }

    fn unregistered(&self, token: String) {
        if token == self.token {
            log::info!("unified push unregistered");
        }
    }
}

fn run(shared: Arc<Shared>) -> Result<(), Box<dyn std::error::Error>> {
    let connection = Connection::session()?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos() as u64)
        .unwrap_or(0);
    let bus_name = format!(
        "org.mlm.sages.Instance{:08x}",
        (std::process::id() as u64 ^ stamp) as u32
    );
    connection.request_name(bus_name.as_str())?;
    let token = format!("{}-{stamp}", std::process::id());
    let connector = Connector {
        token: token.clone(),
        shared: shared.clone(),
    };
    connection.object_server().at(CONNECTOR_PATH, connector)?;

    let chosen = shared
        .distributor
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let mut buses: Vec<&str> = chosen.iter().map(String::as_str).collect();
    buses.extend(DISTRIBUTOR_BUSES.iter().copied());
    buses.dedup();

    let mut registered = false;
    for bus in &buses {
        if register_v1(&connection, bus, &bus_name, &token)
            || register_v2(&connection, bus, &bus_name, &token)
        {
            log::info!("unified push registered with {bus}");
            registered = true;
            break;
        }
    }
    if !registered {
        return Err("no distributor accepted the registration".into());
    }

    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while shared
        .endpoint
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_none()
    {
        if std::time::Instant::now() >= deadline {
            return Err("no endpoint from the distributor".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }

    loop {
        std::thread::park();
    }
}

fn register_v1(connection: &Connection, bus: &str, bus_name: &str, token: &str) -> bool {
    let reply = connection.call_method(
        Some(bus),
        DISTRIBUTOR_PATH,
        Some("org.unifiedpush.Distributor1"),
        "Register",
        &(bus_name, token, "Sages Matrix Client"),
    );
    let Ok(reply) = reply else {
        return false;
    };
    let result = reply.body().deserialize::<(String, String)>();
    matches!(result, Ok((ref state, _)) if state == REGISTRATION_SUCCEEDED)
}

fn register_v2(connection: &Connection, bus: &str, bus_name: &str, token: &str) -> bool {
    let mut args: HashMap<&str, Value<'_>> = HashMap::new();
    args.insert("service", Value::from(bus_name));
    args.insert("token", Value::from(token));
    args.insert("description", Value::from("Sages Matrix Client"));
    let reply = connection.call_method(
        Some(bus),
        DISTRIBUTOR_PATH,
        Some("org.unifiedpush.Distributor2"),
        "Register",
        &(args,),
    );
    let Ok(reply) = reply else {
        return false;
    };
    let body = reply.body();
    let result = body.deserialize::<HashMap<String, zbus::zvariant::OwnedValue>>();
    result.is_ok_and(|result| {
        result
            .get("success")
            .and_then(|value| String::try_from(value.clone()).ok())
            .is_some_and(|state| state == REGISTRATION_SUCCEEDED)
    })
}
