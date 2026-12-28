use std::{
    sync::{Arc, LazyLock, Mutex, atomic::AtomicU64},
    time::Duration,
};

use jni::{
    EnvUnowned,
    objects::{JByteArray, JClass, JString},
    sys::{jboolean, jbyteArray, jstring},
};
use sages_core::{PushTarget, driver::SessionGuard};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::notifications::Notifications;

#[derive(Clone)]
enum Task {
    Payload(String),
    Endpoint(String),
}

type BackgroundSender = UnboundedSender<Task>;

static WORKER: LazyLock<Mutex<Option<BackgroundSender>>> = LazyLock::new(Default::default);

fn enqueue(task: Task) -> bool {
    let mut slot = WORKER.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(sender) = slot.as_ref()
        && sender.send(task.clone()).is_ok()
    {
        return true;
    }
    let (sender, receiver) = unbounded_channel();
    *slot = Some(sender.clone());
    match std::thread::Builder::new()
        .name("sages-push".into())
        .spawn(move || worker(receiver))
    {
        Ok(_) => sender.send(task).is_ok(),
        Err(error) => {
            log::warn!("Android push worker could not start: {error}");
            *slot = None;
            false
        }
    }
}

fn deliver_message(raw: &str) -> bool {
    if crate::platform::deliver_push_payload(raw) {
        return true;
    }
    if crate::notifications::parse(raw).is_empty() {
        return true;
    }
    let _ = enqueue(Task::Payload(raw.to_owned()));
    true
}

fn deliver_endpoint(endpoint: &str) -> bool {
    if crate::platform::deliver_push_endpoint(endpoint) {
        return true;
    }
    let _ = enqueue(Task::Endpoint(endpoint.to_owned()));
    true
}

fn worker(receiver: UnboundedReceiver<Task>) {
    if !crate::platform::initialize_background_context() {
        log::warn!("Android push received without a usable application data directory");
        return;
    }
    sages_core::init_tracing();
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            log::warn!("Android push runtime unavailable: {error}");
            return;
        }
    };
    runtime.block_on(run(receiver));
}

async fn run(mut receiver: UnboundedReceiver<Task>) {
    let settings = crate::settings_file::load_settings();
    crate::l10n::set_locale_tag(settings.language);
    let base = crate::store::base_store_dir();
    let accounts = crate::accounts::load_accounts(&base);
    let Some(active) = accounts.active_id.clone() else {
        log::warn!("Android push received with no active account");
        return;
    };
    let Some(stored) = accounts
        .accounts
        .iter()
        .find(|account| account.id == active)
    else {
        return;
    };
    let base_str = base.to_string_lossy();
    let open = match sages_core::open_account(
        &stored.homeserver,
        base_str.as_ref(),
        Some(&active),
        None,
        Some(stored.share_history_on_invite),
    )
    .await
    {
        Ok(open) => open,
        Err(error) => {
            log::warn!("Android push account unavailable: {error}");
            return;
        }
    };
    if !matches!(
        sages_core::restore_session(&open.core, &open.store_dir).await,
        sages_core::RestoreOutcome::Restored { .. }
    ) {
        log::warn!("Android push received without a restorable session");
        return;
    }
    let session = (active, open.core);
    let guard = SessionGuard::new(Arc::new(AtomicU64::new(1)), 1);
    let notifications = Arc::new(Notifications::default());
    let language = crate::l10n::tag_for(settings.language);
    let device = crate::platform::device_model();
    loop {
        match tokio::time::timeout(Duration::from_secs(30), receiver.recv()).await {
            Ok(Some(Task::Payload(raw))) => {
                for push in crate::notifications::parse(&raw) {
                    notifications.receive_background(&session, &guard, push);
                }
            }
            Ok(Some(Task::Endpoint(endpoint))) => {
                let core = session.1.clone();
                let account = session.0.clone();
                let (language, device) = (language.clone(), device.clone());
                crate::store::spawn_detached(async move {
                    if let Err(error) = core
                        .register_pusher(
                            PushTarget::UnifiedPush(endpoint),
                            account,
                            device,
                            language,
                        )
                        .await
                    {
                        log::warn!("Background push endpoint registration failed: {error}");
                    }
                });
            }
            _ => break,
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_org_mlm_sages_BackgroundPush_nativeOnMessage(
    mut env: EnvUnowned<'_>,
    _class: JClass<'_>,
    message: jbyteArray,
) -> jboolean {
    env.with_env(|env| -> jni::errors::Result<jboolean> {
        let accepted = if message.is_null() {
            false
        } else {
            let array = unsafe { JByteArray::from_raw(env, message) };
            let bytes = env.convert_byte_array(&array)?;
            deliver_message(&String::from_utf8_lossy(&bytes))
        };
        Ok(accepted.into())
    })
    .resolve::<jni::errors::LogErrorAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_org_mlm_sages_BackgroundPush_nativeOnEndpoint(
    mut env: EnvUnowned<'_>,
    _class: JClass<'_>,
    endpoint: jstring,
) -> jboolean {
    env.with_env(|env| -> jni::errors::Result<jboolean> {
        let accepted = if endpoint.is_null() {
            false
        } else {
            let value = unsafe { JString::from_raw(env, endpoint) };
            let endpoint = value.try_to_string(env)?;
            deliver_endpoint(&endpoint)
        };
        Ok(accepted.into())
    })
    .resolve::<jni::errors::LogErrorAndDefault>()
}
