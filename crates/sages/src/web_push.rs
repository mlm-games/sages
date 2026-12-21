use std::cell::{Cell, RefCell};
use std::rc::Rc;

use wasm_bindgen::JsCast;
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{PushEncryptionKeyName, PushSubscriptionOptionsInit, ServiceWorkerRegistration};

thread_local! {
    static ENDPOINT: RefCell<Option<String>> = const { RefCell::new(None) };
    static KEYS: RefCell<Option<(String, String)>> = const { RefCell::new(None) };
    static ON_MESSAGE: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
    static ON_PAYLOAD: RefCell<Option<Rc<dyn Fn(String)>>> = const { RefCell::new(None) };
    static ON_ENDPOINT: RefCell<Option<Rc<dyn Fn(String)>>> = const { RefCell::new(None) };
    static LISTENING: Cell<bool> = const { Cell::new(false) };
}

pub fn set_listeners(
    on_message: impl Fn() + 'static,
    on_payload: impl Fn(String) + 'static,
    on_endpoint: impl Fn(String) + 'static,
) {
    ON_MESSAGE.with(|slot| *slot.borrow_mut() = Some(Rc::new(on_message)));
    ON_PAYLOAD.with(|slot| *slot.borrow_mut() = Some(Rc::new(on_payload)));
    ON_ENDPOINT.with(|slot| *slot.borrow_mut() = Some(Rc::new(on_endpoint)));
}

pub fn endpoint() -> Option<String> {
    ENDPOINT.with(|slot| slot.borrow().clone())
}

pub fn keys() -> Option<(String, String)> {
    KEYS.with(|slot| slot.borrow().clone())
}

fn subscription_key(
    subscription: &web_sys::PushSubscription,
    name: PushEncryptionKeyName,
) -> Option<String> {
    let buffer = subscription.get_key(name).ok().flatten()?;
    let value: wasm_bindgen::JsValue = buffer.into();
    Some(base64url(&js_sys::Uint8Array::new(&value).to_vec()))
}

fn base64url(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut encoded = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b1 = chunk[0] as u32;
        let b2 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b3 = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (b1 << 16) | (b2 << 8) | b3;
        encoded.push(ALPHABET[(triple >> 18) as usize & 63] as char);
        encoded.push(ALPHABET[(triple >> 12) as usize & 63] as char);
        if chunk.len() > 1 {
            encoded.push(ALPHABET[(triple >> 6) as usize & 63] as char);
        }
        if chunk.len() > 2 {
            encoded.push(ALPHABET[triple as usize & 63] as char);
        }
    }
    encoded
}

/// Subscribe the open page to WebPush and report the endpoint to the pusher
/// registration. The service worker shows the notifications.
pub fn register() {
    if web_sys::Notification::permission() != web_sys::NotificationPermission::Granted {
        return;
    }
    let Some(window) = web_sys::window() else {
        return;
    };
    let container = window.navigator().service_worker();
    listen_for_messages(&container);
    let Ok(ready) = container.ready() else {
        return;
    };
    spawn_local(async move {
        let Ok(registration) = JsFuture::from(ready).await else {
            return;
        };
        let Ok(registration) = registration.dyn_into::<ServiceWorkerRegistration>() else {
            return;
        };
        let Ok(push_manager) = registration.push_manager() else {
            return;
        };
        let existing = match push_manager.get_subscription() {
            Ok(promise) => JsFuture::from(promise)
                .await
                .ok()
                .and_then(|value| value.dyn_into::<web_sys::PushSubscription>().ok()),
            Err(_) => None,
        };
        let subscription = match existing {
            Some(subscription) => Some(subscription),
            None => {
                let options = PushSubscriptionOptionsInit::new();
                options.set_user_visible_only(true);
                match push_manager.subscribe_with_options(&options) {
                    Ok(promise) => JsFuture::from(promise)
                        .await
                        .ok()
                        .and_then(|value| value.dyn_into::<web_sys::PushSubscription>().ok()),
                    Err(_) => None,
                }
            }
        };
        let Some(subscription) = subscription else {
            return;
        };
        let endpoint = subscription.endpoint();
        if endpoint.is_empty() {
            return;
        }
        let p256dh = subscription_key(&subscription, PushEncryptionKeyName::P256dh);
        let auth = subscription_key(&subscription, PushEncryptionKeyName::Auth);
        let (Some(p256dh), Some(auth)) = (p256dh, auth) else {
            return;
        };
        KEYS.with(|slot| *slot.borrow_mut() = Some((p256dh, auth)));
        ENDPOINT.with(|slot| *slot.borrow_mut() = Some(endpoint.clone()));
        let callback = ON_ENDPOINT.with(|slot| slot.borrow().clone());
        if let Some(callback) = callback {
            callback(endpoint);
        }
        repose_core::request_frame();
    });
}

fn listen_for_messages(container: &web_sys::ServiceWorkerContainer) {
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::prelude::*;

    if LISTENING.replace(true) {
        return;
    }

    let callback =
        Closure::<dyn FnMut(web_sys::MessageEvent)>::new(|event: web_sys::MessageEvent| {
            let data = event.data();
            let Some(kind) = js_sys::Reflect::get(&data, &JsValue::from_str("type"))
                .ok()
                .and_then(|value| value.as_string())
            else {
                return;
            };
            if kind != "SAGES_PUSH" {
                return;
            }
            let payload = js_sys::Reflect::get(&data, &JsValue::from_str("payload"))
                .ok()
                .and_then(|value| value.as_string())
                .unwrap_or_default();
            let payload_callback = ON_PAYLOAD.with(|slot| slot.borrow().clone());
            if let Some(callback) = payload_callback {
                callback(payload);
            }
            let message_callback = ON_MESSAGE.with(|slot| slot.borrow().clone());
            if let Some(callback) = message_callback {
                callback();
            }
            repose_core::request_frame();
        });
    let _ =
        container.add_event_listener_with_callback("message", callback.as_ref().unchecked_ref());
    callback.forget();
}
