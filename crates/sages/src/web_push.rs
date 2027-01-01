use std::cell::RefCell;

use ruma_common::serde::base64::{Base64, UrlSafe};
use sages_core::{CoreClient, PushTarget, WebPushRoute, driver::SessionGuard};
use serde_json::{Value, json};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    PushEncryptionKeyName, PushSubscription, PushSubscriptionOptionsInit, ServiceWorkerRegistration,
};

use crate::{matrix_links, settings::Settings};

thread_local! {
    static ENDPOINT: RefCell<Option<String>> = const { RefCell::new(None) };
    static ACTIVATION: RefCell<Option<(String, bool, SessionGuard)>> = const { RefCell::new(None) };
    static PREFERENCES: RefCell<Option<Value>> = const { RefCell::new(None) };
}

pub fn endpoint() -> Option<String> {
    ENDPOINT.with_borrow(Clone::clone)
}

fn key(subscription: &PushSubscription, name: PushEncryptionKeyName) -> Option<String> {
    let buffer = subscription.get_key(name).ok()??;
    Some(Base64::<UrlSafe>::new(js_sys::Uint8Array::new(&buffer).to_vec()).encode())
}

fn gateway() -> Option<(String, String, String)> {
    let url = url::Url::parse(option_env!("SAGES_WEB_PUSH_GATEWAY")?).ok()?;
    let id = option_env!("SAGES_WEB_PUSH_APP_ID")?.trim();
    let vapid = option_env!("SAGES_WEB_PUSH_VAPID")?.trim();
    if url.scheme() != "https"
        || url.password().is_some()
        || !url.username().is_empty()
        || id.is_empty()
        || id.len() > 64
        || vapid.is_empty()
    {
        return None;
    }
    Some((url.into(), id.to_owned(), vapid.to_owned()))
}

pub async fn subscribe(
    core: &CoreClient,
    account: &str,
    guard: &SessionGuard,
) -> Result<Option<PushTarget>, String> {
    let capability = core.web_push_capability().await;
    let (route, app_id, vapid) = if let Ok(Some((stable, key))) = capability {
        let suffix = account.rsplit('_').next().unwrap_or(account);
        (
            WebPushRoute::Homeserver { stable },
            format!("org.mlm.sages.web.{suffix}"),
            key,
        )
    } else if let Some((url, id, key)) = gateway() {
        (WebPushRoute::Sygnal(url), id, key)
    } else {
        capability.map_err(|e| e.to_string())?;
        log::info!("Web Push unavailable for this homeserver; using sync notifications");
        return Ok(None);
    };
    let public_key = Base64::<UrlSafe, [u8; 65]>::parse(vapid)
        .map_err(|_| "invalid Web Push application key")?
        .into_inner();
    if public_key[0] != 4 || app_id.len() > 64 {
        return Err("invalid Web Push configuration".into());
    }
    let subscription = subscribe_to_worker(&public_key, guard)
        .await
        .map_err(|_| "browser refused Web Push subscription")?;
    let endpoint = subscription.endpoint();
    let p256dh = key(&subscription, PushEncryptionKeyName::P256dh).ok_or("missing pushkey")?;
    let auth = key(&subscription, PushEncryptionKeyName::Auth).ok_or("missing auth key")?;
    if !guard.is_current() || !endpoint.starts_with("https://") {
        return Ok(None);
    }
    ENDPOINT.replace(Some(endpoint.clone()));
    ACTIVATION.replace(match route {
        WebPushRoute::Homeserver { stable } => Some((app_id.clone(), stable, guard.clone())),
        _ => None,
    });
    Ok(Some(PushTarget::WebPush {
        endpoint,
        p256dh,
        auth,
        app_id,
        route,
    }))
}

async fn subscribe_to_worker(
    key: &[u8],
    guard: &SessionGuard,
) -> Result<PushSubscription, JsValue> {
    let container = web_sys::window()
        .ok_or(JsValue::NULL)?
        .navigator()
        .service_worker();
    let registration = JsFuture::from(container.ready()?)
        .await?
        .dyn_into::<ServiceWorkerRegistration>()?;
    let manager = registration.push_manager()?;
    let existing = JsFuture::from(manager.get_subscription()?).await?;
    if !guard.is_current() {
        return Err(JsValue::NULL);
    }
    if let Ok(previous) = existing.dyn_into::<PushSubscription>() {
        if let Some(bound) = previous.options().application_server_key()? {
            if js_sys::Uint8Array::new(&bound).to_vec() == key {
                return Ok(previous);
            }
            let owners = crate::accounts::load_accounts(&crate::store::base_store_dir());
            if owners.accounts.iter().filter(|a| a.token_valid).count() > 1 {
                log::warn!(
                    "Another account uses a different push server key; retaining the existing subscription"
                );
                return Err(JsValue::NULL);
            }
        }
        JsFuture::from(previous.unsubscribe()?).await?;
    }
    let options = PushSubscriptionOptionsInit::new();
    options.set_user_visible_only(true);
    options.set_application_server_key_opt_u8_array(Some(&js_sys::Uint8Array::from(key)));
    JsFuture::from(manager.subscribe_with_options(&options)?)
        .await?
        .dyn_into()
}

pub async fn acknowledge(core: &CoreClient, app_id: &str, token: &str) {
    let stable = ACTIVATION.with_borrow(|slot| {
        slot.as_ref()
            .filter(|(id, _, guard)| id == app_id && guard.is_current())
            .map(|(_, stable, _)| *stable)
    });
    if let Some(stable) = stable
        && !token.is_empty()
        && token.len() <= 255
        && let Err(e) = core.acknowledge_push(stable, app_id, token).await
    {
        log::warn!("Web Push activation failed: {e}");
    }
}

pub fn send(message: Value) -> bool {
    let Some(controller) =
        web_sys::window().and_then(|w| w.navigator().service_worker().controller())
    else {
        return false;
    };
    js_sys::JSON::parse(&message.to_string())
        .and_then(|data| controller.post_message(&data))
        .is_ok()
}

pub fn update_preferences(
    settings: &Settings,
    user: Option<&str>,
    account: Option<&str>,
    visible: Option<&str>,
) {
    let prefs = json!({
        "type": "SAGES_PREFERENCES", "user": user, "account": account, "visible": visible,
        "enabled": account.is_some() && settings.notifications_enabled,
        "preview": settings.notification_show_preview, "sound": settings.notification_sound,
        "vibrate": settings.notification_vibrate, "once": settings.notify_sound_once_per_room,
        "whileOpen": settings.notify_while_room_open, "calls": settings.call_notifications_enabled,
        "quiet": settings.quiet_hours_enabled, "start": settings.quiet_hours_start_minutes,
        "end": settings.quiet_hours_end_minutes, "newMessage": crate::l10n::text("notif_new_message"),
        "invite": crate::l10n::text("room_invite"), "call": crate::l10n::text("incoming_call"),
    });
    PREFERENCES.with_borrow_mut(|old| {
        if old.as_ref() != Some(&prefs) && send(prefs.clone()) {
            *old = Some(prefs);
        }
    });
}

pub fn set_listeners(on_message: impl Fn() + 'static, on_payload: impl Fn(String) + 'static) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let container = window.navigator().service_worker();
    let callback =
        Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |event: web_sys::MessageEvent| {
            let data = event.data();
            let field = |name: &str| js_sys::Reflect::get(&data, &name.into()).ok()?.as_string();
            if field("type").as_deref() == Some("SAGES_PUSH") {
                if let Some(raw) = field("payload") {
                    on_payload(raw);
                }
                on_message();
                repose_core::request_frame();
            }
        });
    let _ =
        container.add_event_listener_with_callback("message", callback.as_ref().unchecked_ref());
    callback.forget();
    let refresh = Closure::<dyn FnMut()>::new(repose_core::request_frame);
    for event in ["hashchange", "visibilitychange", "focus", "blur"] {
        let _ = window.add_event_listener_with_callback(event, refresh.as_ref().unchecked_ref());
    }
    refresh.forget();
}

pub fn take_link() -> Option<matrix_links::MatrixLink> {
    let window = web_sys::window()?;
    let hash = window.location().hash().ok()?;
    let params = hash.strip_prefix("#sages-room?")?;
    let mut url = url::Url::parse("sages://room").ok()?;
    for (k, v) in url::form_urlencoded::parse(params.as_bytes()) {
        if matches!(
            k.as_ref(),
            "id" | "event" | "thread" | "account" | "protocol"
        ) {
            url.query_pairs_mut().append_pair(&k, &v);
        }
    }
    window
        .history()
        .ok()?
        .replace_state_with_url(
            &JsValue::NULL,
            "",
            Some(&window.location().pathname().ok()?),
        )
        .ok()?;
    matrix_links::parse(url.as_str())
}
