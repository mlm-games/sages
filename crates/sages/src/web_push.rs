use std::cell::{Cell, RefCell};
use std::rc::Rc;

use wasm_bindgen::JsCast;
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{PushSubscriptionOptionsInit, ServiceWorkerRegistration};

thread_local! {
    static ENDPOINT: RefCell<Option<String>> = const { RefCell::new(None) };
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
