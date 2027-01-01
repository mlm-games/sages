use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, LazyLock, Mutex, OnceLock, mpsc},
};

use jni::{jni_sig, jni_str, objects::JObject};
use repose_core::modifier::PaddingValues;
use repose_core::prelude::*;
use repose_core::render_context::RenderContext;
use repose_core::runtime::Scheduler;
use repose_ui::{Box as UiBox, ViewExt};
use rlobkit_dialogs::{OpenFileOptions, RlobKit, RlobKitMode, RlobKitType, SaveFileOptions};
use winit::platform::android::activity::AndroidApp;

mod browser;
#[cfg(feature = "calls")]
pub(crate) mod call_media;
pub use browser::sign_in;

static PENDING_SHARES: std::sync::Mutex<Vec<crate::platform::SharedIntent>> =
    std::sync::Mutex::new(Vec::new());

/// Signatures of intents handled in the last few seconds. Android can deliver
/// the launching intent again after the activity is recreated.
static RECENT_INTENTS: std::sync::Mutex<Vec<(u64, web_time::Instant)>> =
    std::sync::Mutex::new(Vec::new());

fn intent_signature(intent: &rlobkit_app_events::intents::AppIntent) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    let action = match intent.action {
        rlobkit_app_events::intents::IntentAction::View => 0u8,
        rlobkit_app_events::intents::IntentAction::Send => 1,
        rlobkit_app_events::intents::IntentAction::SendMultiple => 2,
    };
    action.hash(&mut hasher);
    intent.text.hash(&mut hasher);
    for file in &intent.files {
        file.name().hash(&mut hasher);
        file.uri().hash(&mut hasher);
        file.size().hash(&mut hasher);
    }
    hasher.finish()
}

fn is_duplicate_intent(signature: u64) -> bool {
    let mut recent = RECENT_INTENTS
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let now = web_time::Instant::now();
    recent.retain(|(_, at)| now.duration_since(*at) < web_time::Duration::from_secs(5));
    if recent.iter().any(|(seen, _)| *seen == signature) {
        return true;
    }
    recent.push((signature, now));
    false
}

pub fn take_matrix_link() -> Option<crate::matrix_links::MatrixLink> {
    use crate::platform::{SharedFile, SharedIntent};
    use rlobkit_app_events::intents::{IntentAction, drain_intents_from};

    let mut link = None;
    let mut shares: Vec<SharedIntent> = Vec::new();
    for intent in drain_intents_from(&data_dir()) {
        if is_duplicate_intent(intent_signature(&intent)) {
            log::debug!("skipping a re-delivered intent");
            continue;
        }
        match intent.action {
            IntentAction::View => {
                if let Some(parsed) = intent
                    .file()
                    .and_then(|file| file.uri())
                    .and_then(crate::matrix_links::parse)
                {
                    link = Some(parsed);
                }
            }
            IntentAction::Send | IntentAction::SendMultiple => {
                const MAX_SHARED_BYTES: u64 = 50 * 1024 * 1024;
                let files: Vec<SharedFile> = intent
                    .files
                    .iter()
                    .filter_map(|file| {
                        if file.size().is_some_and(|size| size > MAX_SHARED_BYTES) {
                            log::warn!("shared file {} is too large", file.name());
                            return None;
                        }
                        let bytes = match file.read_bytes() {
                            Ok(bytes) => bytes,
                            Err(error) => {
                                log::warn!("could not read shared file {}: {error}", file.name());
                                return None;
                            }
                        };
                        if bytes.len() as u64 > MAX_SHARED_BYTES {
                            log::warn!("shared file {} is too large", file.name());
                            return None;
                        }
                        Some(SharedFile {
                            name: file.name().to_owned(),
                            mime: file.mime_type().unwrap_or_default(),
                            bytes: bytes.to_vec(),
                        })
                    })
                    .collect();
                if intent.text.is_some() || !files.is_empty() {
                    shares.push(SharedIntent {
                        text: intent.text,
                        files,
                    });
                }
            }
        }
    }
    if !shares.is_empty() {
        PENDING_SHARES
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .extend(shares);
    }
    link
}

/// Content shared into the app since the last call.
pub fn take_shared_intents() -> Vec<crate::platform::SharedIntent> {
    std::mem::take(
        &mut *PENDING_SHARES
            .lock()
            .unwrap_or_else(|error| error.into_inner()),
    )
}

static DATA_DIR: OnceLock<PathBuf> = OnceLock::new();

type PickerResult<T> = Result<Option<T>, Box<dyn std::error::Error + Send + Sync>>;
type PendingPicker = Box<dyn FnMut() -> bool>;

thread_local! {
    static PICKER: RefCell<Option<PendingPicker>> = const { RefCell::new(None) };
}

pub fn initialize_android(app: &AndroidApp) -> Result<(), Box<dyn std::error::Error>> {
    let dir = app
        .internal_data_path()
        .ok_or_else(|| std::io::Error::other("Android app data directory is unavailable"))?;
    let _ = DATA_DIR.set(dir);
    rlobkit_dialogs::init();
    crate::background_push::mark_android_context_ready();
    #[cfg(feature = "map")]
    let _ = with_context(|env, context| {
        let _ = unsafe {
            mln_rs::mln_engine::storage::android::init(
                env.get_raw().cast(),
                context.as_raw().cast(),
            )
        };
        Ok(())
    });
    rlobkit_app_events::intents::set_on_new_intent(repose_platform::wake_event_loop);
    rlobkit_app_events::bubble::set_on_bubble_event(|event| {
        use rlobkit_app_events::bubble::BubbleEvent;
        let ev = match event {
            BubbleEvent::Created { native_window } => {
                repose_platform::ExternalSurfaceEvent::Created { native_window }
            }
            BubbleEvent::Changed { width, height } => {
                repose_platform::ExternalSurfaceEvent::Changed { width, height }
            }
            BubbleEvent::Destroyed => repose_platform::ExternalSurfaceEvent::Destroyed,
            BubbleEvent::Touch {
                action,
                id,
                x,
                y,
                time_ms,
            } => repose_platform::ExternalSurfaceEvent::Touch {
                action,
                id,
                x,
                y,
                time_ms,
            },
        };
        repose_platform::push_external_surface_event(ev);
    });
    with_context(rustls_platform_verifier::android::init_with_env)?;
    Ok(())
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
                && let Ok(byte) = u8::from_str_radix(hex, 16)
            {
                out.push(byte);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

static SEND_READ_RECEIPTS: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub fn set_send_read_receipts(value: bool) {
    SEND_READ_RECEIPTS.store(value, std::sync::atomic::Ordering::Relaxed);
}

fn send_read_receipts(key: &crate::notification_key::NotificationKey) -> bool {
    let file = crate::accounts::load_accounts(&data_dir());
    file.accounts
        .iter()
        .find(|a| a.id == key.account)
        .and_then(|a| a.room_privacy.get(&key.room))
        .and_then(|p| p.read_receipts)
        .unwrap_or_else(|| SEND_READ_RECEIPTS.load(std::sync::atomic::Ordering::Relaxed))
}

pub fn register_notification_actions(store: Rc<crate::store::Store>) {
    use rlobkit_app_events::notifications::NotificationAction;
    set_send_read_receipts(store.settings.get().send_read_receipts);
    let commands = store.commands.clone();
    rlobkit_app_events::notifications::set_on_notification_action(move |tag, action| {
        let Some(key) = crate::store::split_notification_tag(tag) else {
            log::warn!("notification action with unparseable tag");
            return;
        };
        match action {
            NotificationAction::MarkRead => {
                let _ = commands.send(crate::store::Command::MarkRead {
                    send_public_receipt: send_read_receipts(&key),
                    room_id: key.room.clone(),
                    thread_root: key.thread.clone(),
                    account: Some(key.account.clone()),
                });
                cancel_room_notifications(&key.room_key().tag());
            }
            NotificationAction::Dismiss => cancel_room_notifications(&key.room_key().tag()),
            NotificationAction::DeclineCall => {
                let _ = commands.send(crate::store::Command::DeclineRinging {
                    room_id: key.room.clone(),
                    account: Some(key.account.clone()),
                });
                rlobkit_app_events::notifications::cancel_call(&key.room_key().tag());
            }
        }
    });
    let commands = store.commands.clone();
    rlobkit_app_events::notifications::set_on_notification_reply(move |tag, text| {
        let Some(key) = crate::store::split_notification_tag(&tag) else {
            log::warn!("notification reply with unparseable tag");
            return;
        };
        let _ = commands.send(crate::store::Command::SendMessage {
            room_id: key.room.clone(),
            body: text,
            thread_root: key.thread.clone(),
            account: Some(key.account.clone()),
        });
        let _ = commands.send(crate::store::Command::MarkRead {
            send_public_receipt: send_read_receipts(&key),
            room_id: key.room.clone(),
            thread_root: key.thread.clone(),
            account: Some(key.account.clone()),
        });
        cancel_room_notifications(&key.room_key().tag());
    });
}

pub fn bubble_link(intent: &str) -> Option<crate::notification_key::NotificationLink> {
    if let Some(link) = crate::notification_key::NotificationKey::parse_link(intent) {
        return Some(link);
    }
    let url = url::Url::parse(intent).ok()?;
    let fragment = url.fragment()?;
    let raw = fragment.trim_start_matches('/').split('/').next()?;
    let decoded = percent_decode(raw);
    (!decoded.is_empty()).then_some(crate::notification_key::NotificationLink {
        account: None,
        protocol: None,
        room: decoded,
        event: None,
        thread: None,
    })
}

pub fn external_surface_root(
    store: Rc<crate::store::Store>,
) -> impl FnMut(&mut Scheduler, &RenderContext) -> View {
    move |_sched, context| {
        store.set_render_cx(context.clone());
        let paused = remember_with_key("app:paused", || {
            std::cell::RefCell::new(std::rc::Weak::<sages_core::driver::SessionGuard>::new())
        });
        crate::app::process_events(store.clone(), context, &paused);
        let intent = rlobkit_app_events::bubble::bubble_intent_data();
        if let Some(link) = bubble_link(&intent) {
            if let Some(account) = link.account.as_deref()
                && store.active_account.get().as_deref() != Some(account)
            {
                store.focus_account(
                    account,
                    link.protocol
                        .clone()
                        .unwrap_or_else(|| crate::notification_key::protocol_for(account)),
                    None,
                    None,
                    false,
                );
                let _ = store.commands.send(crate::store::Command::SwitchAccount {
                    account_id: account.to_owned(),
                    persist_default: false,
                    route: Some(crate::store::Route::Room {
                        room_id: link.room.clone(),
                        name: link.room.clone(),
                        event_id: link.event.clone(),
                    }),
                });
            }
            if store.active_room.get().as_deref() != Some(link.room.as_str()) {
                store.open_room(&link.room, link.event.clone());
            }
        }
        let content = crate::screens::timeline::timeline_screen(store.clone());
        crate::app::themed(|| crate::platform::layout(content, false), &store)
    }
}

pub fn layout(content: View, login: bool) -> View {
    // No inset padding here: Scaffold (which owns window insets, fed by the
    // platform runner) pads its content, and the background brush extends
    // edge-to-edge behind the system bars like Compose's window background.
    let background = if login {
        crate::theme::login_background()
    } else {
        Brush::Solid(theme().background)
    };
    UiBox(Modifier::new().fill_max_size().background_brush(background)).child(content)
}

pub fn data_dir() -> PathBuf {
    DATA_DIR.get().expect("Android data directory").clone()
}

pub fn viewer_cache_path(attachment: &sages_core::AttachmentInfo) -> PathBuf {
    data_dir().join("cache").join("viewer").join(format!(
        "{}.bin",
        attachment.mxc_uri.replace(['/', ':'], "_")
    ))
}

pub fn system_uses_24_hour_time() -> Option<bool> {
    with_context(|env, context| {
        env.call_static_method(
            jni_str!("android/text/format/DateFormat"),
            jni_str!("is24HourFormat"),
            jni_sig!("(Landroid/content/Context;)Z"),
            &[(&context).into()],
        )?
        .z()
    })
    .ok()
}

pub fn system_is_dark() -> bool {
    with_context(|env, context| {
        let resources = env
            .call_method(
                &context,
                jni_str!("getResources"),
                jni_sig!("()Landroid/content/res/Resources;"),
                &[],
            )?
            .l()?;
        let configuration = env
            .call_method(
                &resources,
                jni_str!("getConfiguration"),
                jni_sig!("()Landroid/content/res/Configuration;"),
                &[],
            )?
            .l()?;
        let ui_mode = env
            .get_field(&configuration, jni_str!("uiMode"), jni_sig!("I"))?
            .i()?;
        Ok(ui_mode & 0x30 == 0x20)
    })
    .unwrap_or(true)
}

fn with_context<T>(
    task: impl for<'local> FnOnce(&mut jni::Env<'local>, JObject<'local>) -> jni::errors::Result<T>,
) -> jni::errors::Result<T> {
    jni_min_helper::jni_with_env(|env| {
        let context = jni_min_helper::android_context();
        let application = unsafe { JObject::from_raw(env, context.as_raw()) };
        task(env, application)
    })
}

pub fn app_lock_available() -> bool {
    rlobkit_dialogs::is_device_secure()
}

pub fn request_app_unlock(title: &str, subtitle: &str) -> bool {
    rlobkit_dialogs::request_device_credential_blocking(title, subtitle).unwrap_or(false)
}

pub fn open_bubble_settings() {
    let _ = with_context(|env, application| {
        let action = env.new_string("android.settings.APP_NOTIFICATION_BUBBLE_SETTINGS")?;
        let intent_class = env.find_class(jni_str!("android/content/Intent"))?;
        let intent = env.new_object(
            intent_class,
            jni_sig!("(Ljava/lang/String;)V"),
            &[(&action).into()],
        )?;
        let key = env.new_string("android.provider.extra.APP_PACKAGE")?;
        let package = env
            .call_method(
                &application,
                jni_str!("getPackageName"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )?
            .l()?;
        let _ = env.call_method(
            &intent,
            jni_str!("putExtra"),
            jni_sig!("(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;"),
            &[(&key).into(), (&package).into()],
        )?;
        env.call_method(
            &intent,
            jni_str!("addFlags"),
            jni_sig!("(I)Landroid/content/Intent;"),
            &[jni::objects::JValue::Int(0x1000_0000)],
        )?;
        env.call_method(
            &application,
            jni_str!("startActivity"),
            jni_sig!("(Landroid/content/Intent;)V"),
            &[(&intent).into()],
        )?;
        Ok(())
    });
}

pub fn network_kind() -> &'static str {
    with_context(|env, application| {
        let service = env.new_string("connectivity")?;
        let manager = env
            .call_method(
                &application,
                jni_str!("getSystemService"),
                jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
                &[(&service).into()],
            )?
            .l()?;
        if manager.is_null() {
            return Ok("Wi-Fi");
        }
        let active = env
            .call_method(
                &manager,
                jni_str!("getActiveNetwork"),
                jni_sig!("()Landroid/net/Network;"),
                &[],
            )?
            .l()?;
        if active.is_null() {
            return Ok("Wi-Fi");
        }
        let capabilities = env
            .call_method(
                &manager,
                jni_str!("getNetworkCapabilities"),
                jni_sig!("(Landroid/net/Network;)Landroid/net/NetworkCapabilities;"),
                &[(&active).into()],
            )?
            .l()?;
        if capabilities.is_null() {
            return Ok("Wi-Fi");
        }
        let caps_class = env.find_class(jni_str!("android/net/NetworkCapabilities"))?;
        let not_metered = env
            .get_static_field(
                &caps_class,
                jni_str!("NET_CAPABILITY_NOT_METERED"),
                jni_sig!("I"),
            )?
            .i()?;
        let not_roaming = env
            .get_static_field(
                &caps_class,
                jni_str!("NET_CAPABILITY_NOT_ROAMING"),
                jni_sig!("I"),
            )?
            .i()?;
        let mut has = |capability: i32| -> jni::errors::Result<bool> {
            Ok(env
                .call_method(
                    &capabilities,
                    jni_str!("hasCapability"),
                    jni_sig!("(I)Z"),
                    &[jni::objects::JValue::Int(capability)],
                )?
                .z()?)
        };
        let metered = !has(not_metered)?;
        let roaming = metered && !has(not_roaming)?;
        Ok(if roaming {
            "Roaming"
        } else if metered {
            "Mobile data"
        } else {
            "Wi-Fi"
        })
    })
    .unwrap_or("Wi-Fi")
}

pub fn set_screen_security_enabled(enabled: bool) {
    rlobkit_app_events::system_bars::set_screen_security(enabled);
}

pub fn unified_push_distributors() -> Vec<(String, String)> {
    rlobkit_app_events::push::distributors()
        .into_iter()
        .map(|d| (d.package, d.name))
        .collect()
}

pub fn select_unified_push_distributor(package: &str) -> bool {
    rlobkit_app_events::push::select_distributor(package)
}

pub fn register_unified_push() {
    let saved = rlobkit_app_events::push::selected_distributor();
    let distributors = unified_push_distributors();
    log::warn!(
        "unified push register: saved={:?} available={:?}",
        saved,
        distributors.iter().map(|(pkg, _)| pkg).collect::<Vec<_>>()
    );
    if !saved
        .as_ref()
        .is_some_and(|saved| distributors.iter().any(|(pkg, _)| pkg == saved))
    {
        let external: Vec<_> = distributors
            .iter()
            .filter(|(pkg, _)| pkg != "org.mlm.sages")
            .collect();
        let selected = if external.len() == 1 {
            select_unified_push_distributor(&external[0].0)
        } else if let Some((pkg, _)) = distributors.iter().find(|(pkg, _)| pkg == "org.mlm.sages") {
            select_unified_push_distributor(pkg)
        } else if distributors.len() == 1 {
            select_unified_push_distributor(&distributors[0].0)
        } else {
            false
        };
        if selected || distributors.is_empty() {
            return;
        }
    }
    rlobkit_app_events::push::register();
    log::warn!(
        "unified push register finished: endpoint_present={}",
        unified_push_endpoint().is_some()
    );
}

pub fn unified_push_endpoint() -> Option<String> {
    rlobkit_app_events::push::endpoint()
}

type PushCallback = Arc<dyn Fn() + Send + Sync>;
type PayloadCallback = Arc<dyn Fn(String) + Send + Sync>;

static PUSH_MESSAGE: LazyLock<Mutex<Option<PushCallback>>> = LazyLock::new(Default::default);
static PUSH_PAYLOAD: LazyLock<Mutex<Option<PayloadCallback>>> = LazyLock::new(Default::default);
static PUSH_ENDPOINT: LazyLock<Mutex<Option<PayloadCallback>>> = LazyLock::new(Default::default);

pub fn set_push_listeners(
    on_message: impl Fn() + Send + Sync + 'static,
    on_payload: impl Fn(String) + Send + Sync + 'static,
    on_endpoint: impl Fn(String) + Send + Sync + 'static,
) {
    *PUSH_MESSAGE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(on_message));
    *PUSH_PAYLOAD.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(on_payload));
    *PUSH_ENDPOINT.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(on_endpoint));
}

pub fn deliver_push_payload(raw: &str) -> bool {
    let Some(callback) = PUSH_PAYLOAD
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
    else {
        return false;
    };
    callback(raw.to_owned());
    if let Some(message) = PUSH_MESSAGE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
    {
        message();
    }
    true
}

pub fn deliver_push_endpoint(endpoint: &str) -> bool {
    let Some(callback) = PUSH_ENDPOINT
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
    else {
        return false;
    };
    callback(endpoint.to_owned());
    true
}

pub fn ensure_data_dir() -> bool {
    if DATA_DIR.get().is_none() {
        let dir = with_context(|env, application| {
            let file = env
                .call_method(
                    &application,
                    jni_str!("getFilesDir"),
                    jni_sig!("()Ljava/io/File;"),
                    &[],
                )?
                .l()?;
            let path = env
                .call_method(
                    &file,
                    jni_str!("getAbsolutePath"),
                    jni_sig!("()Ljava/lang/String;"),
                    &[],
                )?
                .l()?;
            let path = unsafe { jni::objects::JString::from_raw(env, path.as_raw()) };
            Ok(PathBuf::from(String::from(env.get_string(&path)?)))
        });
        if let Ok(dir) = dir {
            let _ = DATA_DIR.set(dir);
        }
    }
    DATA_DIR.get().is_some()
}

pub fn initialize_background_context() -> bool {
    if !ensure_data_dir() {
        return false;
    }
    let _ = with_context(rustls_platform_verifier::android::init_with_env);
    true
}

pub fn device_model() -> String {
    with_context(|env, _application| {
        let build_class = env.find_class(jni_str!("android/os/Build"))?;
        let model = env.get_static_field(
            &build_class,
            jni_str!("MODEL"),
            jni_sig!("Ljava/lang/String;"),
        )?;
        let model = unsafe { jni::objects::JString::from_raw(env, model.l()?.as_raw()) };
        Ok(String::from(env.get_string(&model)?))
    })
    .unwrap_or_else(|_| "Android".to_string())
}

const BUBBLE_ACTIVITY_CLASS: &str = "rust.rlobkit.BubbleActivity";

fn use_app_class_loader() {
    let result = jni_min_helper::jni_with_env(|env| {
        let context = env.new_local_ref(jni_min_helper::android_context())?;
        let loader = env
            .call_method(
                context,
                jni_str!("getClassLoader"),
                jni_sig!("()Ljava/lang/ClassLoader;"),
                &[],
            )?
            .l()?;
        let thread = env
            .call_static_method(
                jni_str!("java/lang/Thread"),
                jni_str!("currentThread"),
                jni_sig!("()Ljava/lang/Thread;"),
                &[],
            )?
            .l()?;
        env.call_method(
            &thread,
            jni_str!("setContextClassLoader"),
            jni_sig!("(Ljava/lang/ClassLoader;)V"),
            &[(&loader).into()],
        )?;
        Ok(())
    });
    if let Err(error) = result {
        log::warn!("Android app class loader unavailable: {error}");
    }
}

fn save_notification_media(bytes: &[u8], mime: &str) -> Option<String> {
    use jni::{jni_sig, jni_str, objects::JValue};
    let result = jni_min_helper::jni_with_env(|env| {
        let context = env.new_local_ref(jni_min_helper::android_context())?;
        let array = env.byte_array_from_slice(bytes)?;
        let mime = env.new_string(mime)?;
        let value = env.call_static_method(
            jni_str!("org/mlm/sages/NotificationMedia"),
            jni_str!("save"),
            jni_sig!("(Landroid/content/Context;[BLjava/lang/String;)Ljava/lang/String;"),
            &[
                JValue::Object(&context),
                JValue::Object(&array.into()),
                JValue::Object(&mime.into()),
            ],
        )?;
        let obj = value.l()?;
        if obj.is_null() {
            return Ok(None);
        }
        let text = unsafe { jni::objects::JString::from_raw(env, obj.as_raw()) };
        Ok(Some(String::from(env.get_string(&text)?)))
    });
    result.ok().flatten()
}

pub fn notify_room(alert: crate::notifications::Alert<'_>) {
    use rlobkit_app_events::notifications as platform;
    use_app_class_loader();
    let tag = alert.tag();
    let link = alert.link();
    if alert.call {
        platform::post_call_with_options(
            alert.title,
            alert.body,
            &tag,
            &link,
            alert.vibrate,
            crate::settings_file::load_settings().show_incoming_call_screen,
            alert.sound,
        );
    } else {
        let media_uri = alert
            .media
            .zip(alert.media_mime)
            .and_then(|(bytes, mime)| save_notification_media(bytes, mime));
        platform::post_room_conversation_with_identity(
            alert.title,
            alert.sender,
            alert.body,
            &tag,
            &link,
            BUBBLE_ACTIVITY_CLASS,
            alert.vibrate,
            alert.number as i32,
            alert.media,
            alert.avatar,
            None,
            alert.self_name,
            alert.group_conversation,
            alert.sound,
            media_uri.as_deref(),
            alert.media_mime,
        );
    }
}

pub fn cancel_room_notifications(tag: &str) {
    rlobkit_app_events::notifications::cancel_room_keep_bubbled(tag);
    rlobkit_app_events::notifications::cancel_call(tag);
}

pub fn set_navigation_bar_hidden(hide: bool) {
    rlobkit_app_events::system_bars::set_system_bars_visible(
        rlobkit_app_events::system_bars::SystemBars {
            status: true,
            navigation: !hide,
        },
    );
}

const MAIN_ACTIVITY_CLASS: &str = "rust.rlobkit.RlobKitMainActivity";

pub fn home_screen_shortcut_supported() -> bool {
    rlobkit_app_events::notifications::can_pin_shortcut()
}

pub fn add_home_screen_shortcut(
    label: &str,
    key: &crate::notification_key::NotificationKey,
    avatar: Option<&[u8]>,
) -> Result<(), String> {
    let tag = key.room_key().tag();
    if rlobkit_app_events::notifications::pin_shortcut_with_icon(
        &tag,
        label,
        &key.link(None),
        MAIN_ACTIVITY_CLASS,
        avatar,
    ) {
        Ok(())
    } else {
        Err(String::new())
    }
}

pub fn can_bubble() -> bool {
    rlobkit_app_events::notifications::can_bubble()
}

pub fn open_room_in_bubble(
    title: &str,
    key: &crate::notification_key::NotificationKey,
    avatar: Option<&[u8]>,
) -> bool {
    if !can_bubble() {
        return false;
    }
    let tag = key.room_key().tag();
    let link = key.link(None);
    rlobkit_app_events::notifications::post_room_conversation_with_icons(
        title,
        title,
        "",
        &tag,
        &link,
        BUBBLE_ACTIVITY_CLASS,
        false,
        0,
        avatar,
        None,
    );
    true
}

pub fn notifications_granted() -> bool {
    with_context(|env, application| {
        let permission = env.new_string("android.permission.POST_NOTIFICATIONS")?;
        let granted = env.call_method(
            &application,
            jni_str!("checkSelfPermission"),
            jni_sig!("(Ljava/lang/String;)I"),
            &[(&permission).into()],
        )?;
        Ok(granted.i()? == 0)
    })
    .unwrap_or(false)
}

pub fn request_notification_permission() -> bool {
    rlobkit_dialogs::request_notification_permission_blocking().unwrap_or(false)
}

pub fn has_local_network_permission() -> bool {
    rlobkit_dialogs::has_local_network_permission()
}

pub fn request_local_network_permission_blocking() -> bool {
    rlobkit_dialogs::request_local_network_permission_blocking().unwrap_or(false)
}

pub fn open_app_permission_settings() {
    use jni::objects::JValue;
    let _ = with_context(|env, context| {
        let action = env.new_string("android.settings.APPLICATION_DETAILS_SETTINGS")?;
        let intent = env.new_object(
            jni_str!("android/content/Intent"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(&action.into())],
        )?;
        let package = env
            .call_method(
                &context,
                jni_str!("getPackageName"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )?
            .l()?;
        let scheme = env.new_string("package")?;
        let empty = env.new_string("")?;
        let uri = env.call_static_method(
            jni_str!("android/net/Uri"),
            jni_str!("fromParts"),
            jni_sig!("(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Landroid/net/Uri;"),
            &[
                JValue::Object(&scheme.into()),
                JValue::Object(&package),
                JValue::Object(&empty.into()),
            ],
        )?;
        env.call_method(
            &intent,
            jni_str!("setData"),
            jni_sig!("(Landroid/net/Uri;)Landroid/content/Intent;"),
            &[JValue::Object(&uri.l()?)],
        )?;
        env.call_method(
            &intent,
            jni_str!("addFlags"),
            jni_sig!("(I)Landroid/content/Intent;"),
            &[JValue::Int(0x1000_0000)],
        )?;
        env.call_method(
            &context,
            jni_str!("startActivity"),
            jni_sig!("(Landroid/content/Intent;)V"),
            &[JValue::Object(&intent)],
        )?;
        Ok(())
    });
}

fn is_local_ip(ip: std::net::IpAddr) -> bool {
    use std::net::IpAddr;
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            v4.is_loopback()
                || v4.is_link_local()
                || o[0] == 10
                || (o[0] == 172 && (16..=31).contains(&o[1]))
                || (o[0] == 192 && o[1] == 168)
                || (o[0] == 100 && (64..=127).contains(&o[1]))
        }
        IpAddr::V6(v6) => {
            if v6.is_loopback() {
                return true;
            }
            let seg0 = v6.segments()[0];
            (seg0 & 0xfe00) == 0xfc00
        }
    }
}

pub fn should_request_local_network_permission(homeserver: &str) -> bool {
    use std::net::ToSocketAddrs;
    if has_local_network_permission() {
        return false;
    }
    let trimmed = homeserver.trim();
    let candidate = if trimmed.contains("://") {
        trimmed.to_owned()
    } else {
        format!("https://{trimmed}")
    };
    let host = url::Url::parse(&candidate)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .or_else(|| {
            trimmed
                .split('/')
                .next()
                .and_then(|first| first.split(':').next())
                .map(str::to_owned)
                .filter(|host| !host.is_empty())
        });
    let Some(host) = host else {
        return false;
    };
    let host_lower = host.to_lowercase();
    if host_lower.ends_with(".local") {
        return true;
    }
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return is_local_ip(ip);
    }
    match (host.as_str(), 443u16).to_socket_addrs() {
        Ok(mut addrs) => addrs.any(|addr| is_local_ip(addr.ip())),
        Err(_) => false,
    }
}

pub fn record_audio_granted() -> bool {
    rlobkit_dialogs::has_record_audio_permission()
}

pub fn request_record_audio_permission() -> bool {
    rlobkit_dialogs::request_record_audio_permission_blocking().unwrap_or(false)
}

pub fn open_url(url: &str) -> std::io::Result<()> {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err(std::io::Error::other("Expected an HTTP or HTTPS link"));
    }
    with_context(|env, application| {
        let action = env.new_string("android.intent.action.VIEW")?;
        let url = env.new_string(url)?;
        let uri = env
            .call_static_method(
                jni_str!("android/net/Uri"),
                jni_str!("parse"),
                jni_sig!("(Ljava/lang/String;)Landroid/net/Uri;"),
                &[(&url).into()],
            )?
            .l()?;
        let intent = env.new_object(
            jni_str!("android/content/Intent"),
            jni_sig!("(Ljava/lang/String;Landroid/net/Uri;)V"),
            &[(&action).into(), (&uri).into()],
        )?;
        env.call_method(
            &intent,
            jni_str!("addFlags"),
            jni_sig!("(I)Landroid/content/Intent;"),
            &[jni::objects::JValue::Int(0x1000_0000)],
        )?;
        env.call_method(
            &application,
            jni_str!("startActivity"),
            jni_sig!("(Landroid/content/Intent;)V"),
            &[(&intent).into()],
        )?;
        Ok(())
    })
    .map_err(std::io::Error::other)
}

pub fn share_file(path: &Path, mime: &str, subject: &str, _filename: Option<&str>) {
    let _ = with_context(|env, _ctx| {
        let path_str = env.new_string(path.to_string_lossy().as_ref())?;
        let mime_str = env.new_string(mime)?;
        let subject_str = env.new_string(subject)?;
        env.call_static_method(
            jni_str!("rust/rlobkit/RlobKitMainActivity"),
            jni_str!("shareFile"),
            jni_sig!("(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V"),
            &[
                (&path_str).into(),
                (&mime_str).into(),
                (&subject_str).into(),
            ],
        )?;
        env.exception_catch()?;
        Ok(())
    });
}

pub fn open_file(path: &Path, mime: &str) {
    let mime = if mime.is_empty() || mime == "*/*" || mime == "application/octet-stream" {
        match path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "apk" => "application/vnd.android.package-archive",
            "pdf" => "application/pdf",
            "jpg" | "jpeg" => "image/jpeg",
            "png" => "image/png",
            "gif" => "image/gif",
            "webp" => "image/webp",
            "mp4" | "m4v" => "video/mp4",
            "webm" => "video/webm",
            "mp3" => "audio/mpeg",
            "zip" => "application/zip",
            _ => mime,
        }
    } else {
        mime
    };
    let _ = with_context(|env, _ctx| {
        let path_str = env.new_string(path.to_string_lossy().as_ref())?;
        let mime_str = env.new_string(mime)?;
        env.call_static_method(
            jni_str!("rust/rlobkit/RlobKitMainActivity"),
            jni_str!("openFile"),
            jni_sig!("(Ljava/lang/String;Ljava/lang/String;)V"),
            &[(&path_str).into(), (&mime_str).into()],
        )?;
        env.exception_catch()?;
        Ok(())
    });
}

pub fn pick_files(
    title: String,
    extensions: &'static [&'static str],
    multiple: bool,
    selected: impl FnOnce(Vec<PathBuf>) + 'static,
) {
    run_picker(
        move || {
            let files = pollster::block_on(RlobKit::open_file_picker(OpenFileOptions {
                file_type: if extensions.is_empty() {
                    RlobKitType::Any
                } else {
                    RlobKitType::Custom {
                        extensions: extensions.iter().map(|ext| (*ext).into()).collect(),
                        mime_types: extensions
                            .iter()
                            .map(|ext| {
                                mime_guess::from_ext(ext)
                                    .first_or_octet_stream()
                                    .to_string()
                            })
                            .collect(),
                    }
                },
                mode: if multiple {
                    RlobKitMode::Multiple { limit: None }
                } else {
                    RlobKitMode::Single
                },
                title: Some(title),
                ..Default::default()
            }))?;
            files
                .map(|files| {
                    files
                        .into_iter()
                        .map(|file| {
                            let name = Path::new(file.name())
                                .file_name()
                                .unwrap_or_else(|| std::ffi::OsStr::new("attachment"));
                            let dir = data_dir()
                                .join("cache")
                                .join("imports")
                                .join(uuid::Uuid::new_v4().to_string());
                            std::fs::create_dir_all(&dir)?;
                            let path = dir.join(name);
                            RlobKit::read_file_to_path(&file, &path)?;
                            Ok(path)
                        })
                        .collect()
                })
                .transpose()
        },
        selected,
    );
}

pub fn capture_photo(selected: impl FnOnce(Vec<PathBuf>) + 'static) {
    run_picker(
        move || {
            let file = pollster::block_on(RlobKit::capture_photo())?;
            file.map(|file| {
                let name = Path::new(file.name())
                    .file_name()
                    .unwrap_or_else(|| std::ffi::OsStr::new("capture.jpg"));
                let dir = data_dir()
                    .join("cache")
                    .join("imports")
                    .join(uuid::Uuid::new_v4().to_string());
                std::fs::create_dir_all(&dir)?;
                let path = dir.join(name);
                RlobKit::read_file_to_path(&file, &path)?;
                Ok(vec![path])
            })
            .transpose()
        },
        selected,
    );
}

pub fn export_file(path: PathBuf, filename: String) {
    run_picker(
        move || {
            let file = pollster::block_on(RlobKit::open_file_saver(SaveFileOptions {
                suggested_name: Some(filename),
                ..Default::default()
            }))?;
            let Some(file) = file else {
                return Ok(None);
            };
            RlobKit::write_file_from_path(&file, &path)?;
            Ok(Some(()))
        },
        |_| crate::app::show_snackbar(crate::l10n::text("download")),
    );
}

fn run_picker<T: Send + 'static>(
    task: impl FnOnce() -> PickerResult<T> + Send + 'static,
    callback: impl FnOnce(T) + 'static,
) {
    if PICKER.with_borrow(Option::is_some) {
        crate::app::show_snackbar(crate::l10n::text("please_wait"));
        return;
    }
    let (tx, rx) = mpsc::channel::<PickerResult<T>>();
    let mut callback = Some(callback);
    PICKER.with_borrow_mut(|pending| {
        *pending = Some(Box::new(move || {
            match rx.try_recv() {
                Ok(Ok(Some(value))) => {
                    if let Some(callback) = callback.take() {
                        callback(value);
                    }
                }
                Ok(Ok(None)) => {}
                Ok(Err(error)) => crate::app::show_snackbar(error.to_string()),
                Err(mpsc::TryRecvError::Empty) => return false,
                Err(error) => crate::app::show_snackbar(error.to_string()),
            }
            true
        }));
    });
    std::thread::spawn(move || {
        let _ = tx.send(task());
        repose_platform::wake_event_loop();
    });
}

pub fn complete_picker() {
    if let Some(mut poll) = PICKER.with_borrow_mut(Option::take)
        && !poll()
    {
        PICKER.with_borrow_mut(|pending| *pending = Some(poll));
    }
}

fn app_icon_alias(icon: crate::settings::AppIcon) -> &'static str {
    match icon {
        crate::settings::AppIcon::Default => "IconDefault",
        crate::settings::AppIcon::Blue => "IconBlue",
        crate::settings::AppIcon::Green => "IconGreen",
        crate::settings::AppIcon::Amber => "IconAmber",
    }
}

const APP_ICON_ALIASES: [(&str, crate::settings::AppIcon); 4] = [
    ("IconDefault", crate::settings::AppIcon::Default),
    ("IconBlue", crate::settings::AppIcon::Blue),
    ("IconGreen", crate::settings::AppIcon::Green),
    ("IconAmber", crate::settings::AppIcon::Amber),
];

fn app_icon_component<'local>(
    env: &mut jni::Env<'local>,
    package: &jni::objects::JString<'local>,
    package_text: &str,
    alias: &str,
) -> jni::errors::Result<jni::objects::JObject<'local>> {
    let class_name = env.new_string(format!("{package_text}.{alias}"))?;
    env.new_object(
        jni_str!("android/content/ComponentName"),
        jni_sig!("(Ljava/lang/String;Ljava/lang/String;)V"),
        &[package.into(), (&class_name).into()],
    )
}

pub fn apply_app_icon(icon: crate::settings::AppIcon) {
    let target_alias = app_icon_alias(icon);
    let marker = crate::store::base_store_dir().join("app_icon_alias");
    if std::fs::read_to_string(&marker).is_ok_and(|saved| saved == target_alias) {
        return;
    }
    let result = with_context(|env, context| {
        const STATE_DEFAULT: i32 = 0;
        const STATE_ENABLED: i32 = 1;
        const STATE_DISABLED: i32 = 2;
        const DONT_KILL_APP: i32 = 1;

        let package = env
            .call_method(
                &context,
                jni_str!("getPackageName"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )?
            .l()?;
        let package = unsafe { jni::objects::JString::from_raw(env, package.as_raw()) };
        let package_text = String::from(env.get_string(&package)?);
        let manager = env
            .call_method(
                &context,
                jni_str!("getPackageManager"),
                jni_sig!("()Landroid/content/pm/PackageManager;"),
                &[],
            )?
            .l()?;
        let target = app_icon_component(env, &package, &package_text, target_alias)?;
        let target_state = env
            .call_method(
                &manager,
                jni_str!("getComponentEnabledSetting"),
                jni_sig!("(Landroid/content/ComponentName;)I"),
                &[(&target).into()],
            )?
            .i()?;
        if target_state != STATE_ENABLED {
            env.call_method(
                &manager,
                jni_str!("setComponentEnabledSetting"),
                jni_sig!("(Landroid/content/ComponentName;II)V"),
                &[
                    (&target).into(),
                    jni::objects::JValue::Int(STATE_ENABLED),
                    jni::objects::JValue::Int(DONT_KILL_APP),
                ],
            )?;
        }
        for (alias, _) in APP_ICON_ALIASES {
            if alias == target_alias {
                continue;
            }
            let component = app_icon_component(env, &package, &package_text, alias)?;
            let state = env
                .call_method(
                    &manager,
                    jni_str!("getComponentEnabledSetting"),
                    jni_sig!("(Landroid/content/ComponentName;)I"),
                    &[(&component).into()],
                )?
                .i()?;
            let enabled =
                state == STATE_ENABLED || (state == STATE_DEFAULT && alias == "IconDefault");
            if enabled {
                env.call_method(
                    &manager,
                    jni_str!("setComponentEnabledSetting"),
                    jni_sig!("(Landroid/content/ComponentName;II)V"),
                    &[
                        (&component).into(),
                        jni::objects::JValue::Int(STATE_DISABLED),
                        jni::objects::JValue::Int(DONT_KILL_APP),
                    ],
                )?;
            }
        }
        Ok(())
    });
    match result {
        Ok(()) => {
            if let Some(parent) = marker.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Err(error) = std::fs::write(&marker, target_alias) {
                log::warn!("could not persist app icon alias: {error}");
            }
        }
        Err(error) => log::warn!("could not switch app icon alias: {error}"),
    }
}
