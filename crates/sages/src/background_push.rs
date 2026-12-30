use std::{
    sync::{Arc, LazyLock, Mutex, atomic::AtomicBool, atomic::AtomicU64, atomic::Ordering},
    time::Duration,
};

use jni::{
    EnvUnowned,
    objects::{JByteArray, JClass, JObject, JString},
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
static ANDROID_CONTEXT_READY: AtomicBool = AtomicBool::new(false);
static ANDROID_CONTEXT: Mutex<Option<jni::refs::Global<jni::objects::JObject<'static>>>> =
    Mutex::new(None);

pub(crate) fn mark_android_context_ready() {
    ANDROID_CONTEXT_READY.store(true, Ordering::Release);
}

fn ensure_android_context(
    env: &mut jni::Env<'_>,
    context: &JObject<'_>,
) -> jni::errors::Result<()> {
    if ANDROID_CONTEXT_READY.load(Ordering::Acquire) || context.is_null() {
        return Ok(());
    }
    let vm = env.get_java_vm()?;
    let context = env.new_global_ref(context)?;
    let raw = context.as_raw();
    *ANDROID_CONTEXT.lock().unwrap_or_else(|e| e.into_inner()) = Some(context);
    rlobkit_dialogs::init_with_android_context(vm.get_raw().cast(), raw.cast());
    ANDROID_CONTEXT_READY.store(true, Ordering::Release);
    Ok(())
}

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
    #[cfg(target_os = "android")]
    register_background_actions(Some(session.1.clone()), settings.send_read_receipts);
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

#[cfg(target_os = "android")]
fn spawn_action<F>(task: F)
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn(task);
        return;
    }
    let _ = std::thread::Builder::new()
        .name("sages-bg-action".into())
        .spawn(move || {
            if let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                runtime.block_on(task);
            }
        });
}

#[cfg(target_os = "android")]
static FALLBACK_CORE: tokio::sync::OnceCell<Arc<sages_core::CoreClient>> =
    tokio::sync::OnceCell::const_new();

#[cfg(target_os = "android")]
async fn ensure_action_core(
    core: Option<Arc<sages_core::CoreClient>>,
) -> Option<Arc<sages_core::CoreClient>> {
    if let Some(core) = core {
        return Some(core);
    }
    FALLBACK_CORE
        .get_or_try_init(|| async {
            let base = crate::store::base_store_dir();
            let accounts = crate::accounts::load_accounts(&base);
            let active = accounts
                .active_id
                .clone()
                .ok_or_else(|| log::warn!("notification action: no active account"))?;
            let stored = accounts
                .accounts
                .iter()
                .find(|account| account.id == active)
                .ok_or_else(|| log::warn!("notification action: account not found"))?;
            let open = sages_core::open_account(
                &stored.homeserver,
                base.to_string_lossy().as_ref(),
                Some(&active),
                None,
                Some(stored.share_history_on_invite),
            )
            .await
            .map_err(|error| log::warn!("notification action account open failed: {error}"))?;
            if !matches!(
                sages_core::restore_session(&open.core, &open.store_dir).await,
                sages_core::RestoreOutcome::Restored { .. }
            ) {
                log::warn!("notification action: session not restorable");
                return Err(());
            }
            Ok(open.core)
        })
        .await
        .ok()
        .cloned()
}

#[cfg(target_os = "android")]
fn register_background_actions(core: Option<Arc<sages_core::CoreClient>>, send_receipts: bool) {
    use rlobkit_app_events::notifications::{
        NotificationAction, set_on_notification_action, set_on_notification_reply,
    };

    let action_core = core.clone();
    set_on_notification_action(move |tag, action| {
        let (room_id, thread_root) = crate::store::split_notification_tag(tag);
        let core = action_core.clone();
        match action {
            NotificationAction::MarkRead => {
                let cancel_room = room_id.clone();
                spawn_action(async move {
                    let Some(core) = ensure_action_core(core).await else {
                        return;
                    };
                    let result = if let Some(root) = thread_root {
                        core.mark_thread_read(room_id, root, send_receipts).await
                    } else {
                        core.mark_room_seen_latest(room_id, send_receipts)
                            .await
                            .map(|_| ())
                    };
                    if let Err(error) = result {
                        log::warn!("background mark read failed: {error}");
                    }
                });
                crate::platform::cancel_room_notifications(&cancel_room);
            }
            NotificationAction::Dismiss => crate::platform::cancel_room_notifications(&room_id),
            NotificationAction::DeclineCall => {
                rlobkit_app_events::notifications::cancel_call(&room_id);
            }
        }
    });

    set_on_notification_reply(move |tag, text| {
        let (room_id, thread_root) = crate::store::split_notification_tag(&tag);
        let core = core.clone();
        let cancel_room = room_id.clone();
        spawn_action(async move {
            let Some(core) = ensure_action_core(core).await else {
                return;
            };
            let result = if let Some(root) = thread_root.clone() {
                core.send_thread_text(room_id.clone(), root, text, None, None, None)
                    .await
            } else {
                core.send_message(room_id.clone(), text, None).await
            };
            if let Err(error) = result {
                log::warn!("background notification reply failed: {error}");
                return;
            }
            let read = if let Some(root) = thread_root {
                core.mark_thread_read(room_id, root, send_receipts).await
            } else {
                core.mark_room_seen_latest(room_id, send_receipts)
                    .await
                    .map(|_| ())
            };
            if let Err(error) = read {
                log::warn!("background reply mark read failed: {error}");
            }
        });
        crate::platform::cancel_room_notifications(&cancel_room);
    });
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn JNI_OnLoad(
    vm: *mut jni::sys::JavaVM,
    _reserved: *mut std::ffi::c_void,
) -> jni::sys::jint {
    sages_core::init_tracing();
    unsafe {
        let java_vm = jni::JavaVM::from_raw(vm);
        let _ = java_vm.attach_current_thread(|env| unsafe {
            jni_min_helper::try_init_ndk_context(env, jni::objects::JObject::null())
        });
    }
    let send_receipts = if crate::platform::ensure_data_dir() {
        crate::settings_file::load_settings().send_read_receipts
    } else {
        false
    };
    register_background_actions(None, send_receipts);
    jni::sys::JNI_VERSION_1_6
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_org_mlm_sages_BackgroundPush_nativeOnMessage(
    mut env: EnvUnowned<'_>,
    _class: JClass<'_>,
    message: jbyteArray,
    context: JObject<'_>,
) -> jboolean {
    env.with_env(|env| -> jni::errors::Result<jboolean> {
        if let Err(error) = ensure_android_context(env, &context) {
            log::warn!("Android push context unavailable: {error}");
        }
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
    context: JObject<'_>,
) -> jboolean {
    env.with_env(|env| -> jni::errors::Result<jboolean> {
        if let Err(error) = ensure_android_context(env, &context) {
            log::warn!("Android push context unavailable: {error}");
        }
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
