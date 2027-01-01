use std::path::PathBuf;

#[cfg(target_os = "android")]
mod android;

#[cfg(target_os = "android")]
pub use android::*;

#[cfg(target_family = "wasm")]
pub fn system_uses_24_hour_time() -> Option<bool> {
    use js_sys::{Array, Intl::DateTimeFormat, Object, Reflect};
    let options = Object::new();
    Reflect::set(&options, &"hour".into(), &"numeric".into()).ok()?;
    let resolved = DateTimeFormat::new(&Array::new(), &options).resolved_options();
    Reflect::get(&resolved, &"hour12".into())
        .ok()?
        .as_bool()
        .map(|hour12| !hour12)
}

#[cfg(target_os = "linux")]
pub fn system_uses_24_hour_time() -> Option<bool> {
    unsafe {
        let locale = libc::newlocale(libc::LC_TIME_MASK, c"".as_ptr(), std::ptr::null_mut());
        if locale.is_null() {
            return None;
        }
        let pattern = libc::nl_langinfo_l(libc::T_FMT, locale);
        let cycle = if pattern.is_null() {
            None
        } else {
            std::ffi::CStr::from_ptr(pattern)
                .to_bytes()
                .split(|b| *b == b'%')
                .skip(1)
                .find_map(
                    |part| match part.strip_prefix(b"O").unwrap_or(part).first()? {
                        b'H' | b'k' | b'T' | b'R' => Some(true),
                        b'I' | b'l' | b'r' => Some(false),
                        _ => None,
                    },
                )
        };
        libc::freelocale(locale);
        cycle
    }
}

#[cfg(target_os = "windows")]
pub fn system_uses_24_hour_time() -> Option<bool> {
    use windows_sys::Win32::Globalization::{GetLocaleInfoEx, LOCALE_ITIME};
    let mut value = [0u16; 2];
    let len = unsafe { GetLocaleInfoEx(std::ptr::null(), LOCALE_ITIME, value.as_mut_ptr(), 2) };
    (len == 2).then_some(value[0] == u16::from(b'1'))
}

#[cfg(target_os = "macos")]
pub fn system_uses_24_hour_time() -> Option<bool> {
    use objc2_foundation::{NSDateFormatter, NSLocale, NSString};
    let pattern = NSDateFormatter::dateFormatFromTemplate_options_locale(
        &NSString::from_str("j"),
        0,
        Some(&NSLocale::currentLocale()),
    )?;
    Some(pattern.to_string().contains(['H', 'k']))
}

#[cfg(not(any(
    target_os = "android",
    target_os = "linux",
    target_os = "windows",
    target_os = "macos",
    target_family = "wasm"
)))]
pub fn system_uses_24_hour_time() -> Option<bool> {
    None
}

#[cfg(not(target_os = "android"))]
pub fn set_navigation_bar_hidden(_hide: bool) {}

/// Content shared into the app by another application.
#[derive(Clone, Debug)]
pub struct SharedIntent {
    pub text: Option<String>,
    pub files: Vec<SharedFile>,
}

#[derive(Clone, Debug)]
pub struct SharedFile {
    pub name: String,
    pub mime: String,
    pub bytes: Vec<u8>,
}

#[cfg(not(target_os = "android"))]
pub fn share_file(path: &std::path::Path, mime: &str, _subject: &str, filename: Option<&str>) {
    #[cfg(not(target_family = "wasm"))]
    {
        let _ = open::that_detached(path);
    }
    #[cfg(target_family = "wasm")]
    {
        use wasm_bindgen::JsCast;
        let Some(url) = blob_object_url(path, mime) else {
            return;
        };
        let Some(window) = web_sys::window() else {
            return;
        };
        let Some(document) = window.document() else {
            return;
        };
        let Ok(element) = document.create_element("a") else {
            return;
        };
        let Ok(anchor) = element.dyn_into::<web_sys::HtmlAnchorElement>() else {
            return;
        };
        anchor.set_href(&url);
        anchor.set_download(
            filename
                .map(str::to_owned)
                .or_else(|| {
                    path.file_name()
                        .and_then(|name| name.to_str())
                        .map(str::to_owned)
                })
                .unwrap_or_else(|| "download".to_owned()),
        );
        let _ = anchor.click();
        keep_object_url(url);
    }
}

#[cfg(target_family = "wasm")]
fn blob_object_url(path: &std::path::Path, mime: &str) -> Option<String> {
    use game_utils::storage::{FsStorage, Storage};
    let bytes = FsStorage.read(path).ok().flatten()?;
    let bytes = js_sys::Uint8Array::from(bytes.as_slice());
    let parts = js_sys::Array::new();
    parts.push(&bytes);
    let options = web_sys::BlobPropertyBag::new();
    let mime = if mime.is_empty() {
        crate::store::mime_from_extension(path)
    } else {
        mime.to_owned()
    };
    options.set_type(&mime);
    let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &options).ok()?;
    web_sys::Url::create_object_url_with_blob(&blob).ok()
}

#[cfg(target_family = "wasm")]
fn keep_object_url(url: String) {
    OPEN_URLS.with(|urls| {
        let mut urls = urls.borrow_mut();
        for old in urls.drain(..) {
            let _ = web_sys::Url::revoke_object_url(&old);
        }
        urls.push(url);
    });
}

#[cfg(not(target_os = "android"))]
pub fn open_file(path: &std::path::Path, mime: &str) {
    #[cfg(not(target_family = "wasm"))]
    {
        let _ = open::that_detached(path);
    }
    #[cfg(target_family = "wasm")]
    {
        let Some(url) = blob_object_url(path, mime) else {
            return;
        };
        if let Some(window) = web_sys::window() {
            match window.open_with_url_and_target(&url, "_blank") {
                Ok(Some(_)) => keep_object_url(url),
                _ => {
                    let _ = web_sys::Url::revoke_object_url(&url);
                }
            }
        }
    }
}

#[cfg(target_family = "wasm")]
thread_local! {
    static OPEN_URLS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(not(target_os = "android"))]
pub fn data_dir() -> PathBuf {
    #[cfg(target_family = "wasm")]
    {
        PathBuf::from(".sages")
    }
    #[cfg(not(target_family = "wasm"))]
    {
        dirs::data_dir()
            .map(|dir| dir.join("sages"))
            .unwrap_or_else(|| PathBuf::from(".sages"))
    }
}

pub fn wake_event_loop() {
    repose_platform::wake_event_loop();
}

pub fn clipboard_write(text: &str) -> Result<(), String> {
    #[cfg(not(target_family = "wasm"))]
    {
        clipawl::blocking::write(text).map_err(|error| error.to_string())
    }
    #[cfg(target_family = "wasm")]
    {
        let owned = text.to_owned();
        let _ = crate::store::spawn_detached(async move {
            if let Ok(clipboard) = clipawl::Clipboard::new() {
                let _ = clipboard.write(&owned).await;
            }
        });
        Ok(())
    }
}

pub fn clipboard_read_image_png() -> Option<Vec<u8>> {
    #[cfg(not(target_family = "wasm"))]
    {
        clipawl::blocking::read_as("image/png").ok()
    }
    #[cfg(target_family = "wasm")]
    {
        None
    }
}

pub fn clipboard_has_image_png() -> bool {
    #[cfg(not(target_family = "wasm"))]
    {
        clipawl::blocking::mime_types()
            .is_ok_and(|types| types.iter().any(|mime| mime == "image/png"))
    }
    #[cfg(target_family = "wasm")]
    {
        false
    }
}

#[cfg(not(target_os = "android"))]
pub fn open_url(url: &str) -> std::io::Result<()> {
    #[cfg(not(target_family = "wasm"))]
    {
        open::that_detached(url)
    }
    #[cfg(target_family = "wasm")]
    {
        let window = web_sys::window().ok_or_else(|| std::io::Error::other("no browser window"))?;
        window
            .open_with_url_and_target(url, "_blank")
            .map(|_| ())
            .map_err(|_| std::io::Error::other("could not open the link"))
    }
}

#[cfg(target_family = "wasm")]
pub fn current_page_url() -> Result<(String, String), String> {
    let window = web_sys::window().ok_or_else(|| "no window".to_string())?;
    let location = window.location();
    let href = location.href().map_err(|_| "no location".to_string())?;
    let origin = location.origin().map_err(|_| "no location".to_string())?;
    let redirect = href.split(['?', '#']).next().unwrap_or(&href).to_string();
    Ok((redirect, origin))
}

/// One observation of the OAuth popup.
#[derive(Debug, PartialEq, Eq)]
enum OauthPoll {
    /// Nothing yet.
    Wait,
    /// The callback URL is known.
    Done(String),
    /// The popup is gone; a stored callback may still arrive.
    Closed,
}

#[cfg_attr(not(target_family = "wasm"), allow(dead_code))]
fn poll_oauth_popup(
    callback: Option<String>,
    popup_closed: bool,
    same_origin_href: Option<String>,
) -> OauthPoll {
    if let Some(callback) = callback {
        return OauthPoll::Done(callback);
    }
    // The URL is checked even after close: a severed opener can make the
    // popup look closed while its callback URL is still readable.
    if let Some(href) = same_origin_href.filter(|href| oauth_callback_href(href)) {
        return OauthPoll::Done(href);
    }
    if popup_closed {
        return OauthPoll::Closed;
    }
    OauthPoll::Wait
}

#[cfg_attr(not(target_family = "wasm"), allow(dead_code))]
fn oauth_callback_href(href: &str) -> bool {
    let query = href.split(['?', '#']).nth(1).unwrap_or_default();
    query.split('&').any(|pair| {
        let key = pair.split('=').next().unwrap_or_default();
        matches!(key, "code" | "state" | "error")
    })
}

#[cfg(target_family = "wasm")]
const OAUTH_CALLBACK_KEY: &str = "sages:oauth-callback";

/// Target name of the OAuth popup. The name can be cleared by the browser
/// when it severs the opener (COOP), so the popup is also marked in storage.
#[cfg(target_family = "wasm")]
const OAUTH_POPUP_NAME: &str = "sages-oauth-popup";

/// Storage marker written by the opener before it opens the popup: unlike
/// `window.opener` and `window.name`, it survives the cross-origin round trip.
#[cfg(target_family = "wasm")]
const OAUTH_POPUP_MARKER: &str = "sages:oauth-popup";

#[cfg(target_family = "wasm")]
pub fn install_unload_flush() {
    use wasm_bindgen::JsCast as _;
    let Some(window) = web_sys::window() else {
        return;
    };
    let pagehide =
        wasm_bindgen::closure::Closure::wrap(
            Box::new(|| crate::store::flush_persisted_state()) as Box<dyn FnMut()>
        );
    let _ = window.add_event_listener_with_callback("pagehide", pagehide.as_ref().unchecked_ref());
    pagehide.forget();
    let vis = wasm_bindgen::closure::Closure::wrap(Box::new(|| {
        let hidden = web_sys::window()
            .and_then(|w| w.document())
            .map(|d| d.hidden())
            .unwrap_or(false);
        if hidden {
            crate::store::flush_persisted_state();
        }
    }) as Box<dyn FnMut()>);
    let _ =
        window.add_event_listener_with_callback("visibilitychange", vis.as_ref().unchecked_ref());
    vis.forget();
}

#[cfg(target_family = "wasm")]
fn oauth_storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

#[cfg(target_family = "wasm")]
pub fn clear_oauth_callback() {
    if let Some(storage) = oauth_storage() {
        let _ = storage.remove_item(OAUTH_CALLBACK_KEY);
    }
}

#[cfg(target_family = "wasm")]
pub(crate) fn take_oauth_callback() -> Option<String> {
    let storage = oauth_storage()?;
    let value = storage.get_item(OAUTH_CALLBACK_KEY).ok().flatten()?;
    let _ = storage.remove_item(OAUTH_CALLBACK_KEY);
    Some(value)
}

#[cfg(target_family = "wasm")]
pub fn publish_oauth_callback_if_present() -> bool {
    let Some(window) = web_sys::window() else {
        return false;
    };
    let href = window.location().href().unwrap_or_default();
    if !oauth_callback_href(&href) {
        return false;
    }
    if let Some(storage) = oauth_storage() {
        let _ = storage.set_item(OAUTH_CALLBACK_KEY, &href);
    }
    let has_opener = window
        .opener()
        .ok()
        .is_some_and(|opener| !opener.is_undefined() && !opener.is_null());
    let is_popup = has_opener
        || oauth_storage()
            .and_then(|storage| storage.get_item(OAUTH_POPUP_MARKER).ok().flatten())
            .is_some();
    if is_popup {
        if let Some(storage) = oauth_storage() {
            let _ = storage.remove_item(OAUTH_POPUP_MARKER);
        }
        // Keep the callback in the URL: the opener reads location.href and
        // closes this window itself.
        return true;
    }
    let clean = href.split(['?', '#']).next().unwrap_or(&href);
    if let Ok(history) = window.history() {
        let _ = history.replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(clean));
    }
    false
}

#[cfg(target_family = "wasm")]
pub async fn oauth_popup_wait(url: &str, redirect_origin: &str) -> Result<String, String> {
    struct CloseOnDrop(web_sys::Window);
    impl Drop for CloseOnDrop {
        fn drop(&mut self) {
            let _ = self.0.close();
            if let Some(storage) = oauth_storage() {
                let _ = storage.remove_item(OAUTH_POPUP_MARKER);
            }
        }
    }
    // Opened here, with the real URL: a pre-opened about:blank window cannot
    // be relied on to navigate in every browser.
    let window = web_sys::window().ok_or_else(|| "OAuth popup closed or blocked".to_string())?;
    let popup = window
        .open_with_url_and_target_and_features(
            url,
            OAUTH_POPUP_NAME,
            "width=600,height=700,popup=yes",
        )
        .map_err(|_| "OAuth popup closed or blocked".to_string())?
        .ok_or_else(|| "OAuth popup closed or blocked".to_string())?;
    let popup = CloseOnDrop(popup);
    if let Some(storage) = oauth_storage() {
        // The popup loses both its opener and its name on the OAuth round
        // trip; this marker is what survives.
        let _ = storage.set_item(OAUTH_POPUP_MARKER, "1");
    }
    let mut closed_polls = 0u32;
    loop {
        matrix_sdk::sleep::sleep(web_time::Duration::from_millis(200)).await;
        let callback = take_oauth_callback();
        let closed = popup.0.closed().unwrap_or(false);
        // Read the location even when closed: a severed opener can report a
        // closed popup whose callback URL is still readable.
        let same_origin_href = if callback.is_none() {
            let location = popup.0.location();
            if location
                .origin()
                .is_ok_and(|origin| origin == redirect_origin)
            {
                location.href().ok()
            } else {
                None
            }
        } else {
            None
        };
        match poll_oauth_popup(callback, closed, same_origin_href) {
            OauthPoll::Done(href) => return Ok(href),
            OauthPoll::Wait => closed_polls = 0,
            OauthPoll::Closed => {
                closed_polls += 1;
                // The redirect can write the callback to storage just before
                // the popup window goes away, so keep polling for it after
                // close instead of failing on the first closed poll.
                if closed_polls > 900 {
                    return Err("OAuth popup closed or blocked".to_string());
                }
            }
        }
    }
}

#[cfg(not(target_os = "android"))]
pub fn viewer_cache_path(attachment: &sages_core::AttachmentInfo) -> PathBuf {
    data_dir().join("cache").join("viewer").join(format!(
        "{}.bin",
        attachment.mxc_uri.replace(['/', ':'], "_")
    ))
}

#[cfg(not(target_os = "android"))]
pub fn has_local_network_permission() -> bool {
    true
}

#[cfg(not(target_os = "android"))]
pub fn should_request_local_network_permission(_homeserver: &str) -> bool {
    false
}

#[cfg(not(target_os = "android"))]
pub fn request_local_network_permission_blocking() -> bool {
    true
}

#[cfg(not(target_os = "android"))]
pub fn open_app_permission_settings() {}

#[cfg(not(target_os = "android"))]
pub fn app_lock_available() -> bool {
    false
}

#[cfg(not(target_os = "android"))]
pub fn request_app_unlock(_title: &str, _subtitle: &str) -> bool {
    true
}

#[cfg(not(target_os = "android"))]
pub fn open_bubble_settings() {}

#[cfg(not(target_os = "android"))]
pub fn can_bubble() -> bool {
    false
}

#[cfg(not(target_os = "android"))]
pub fn open_room_in_bubble(
    _title: &str,
    _key: &crate::notification_key::NotificationKey,
    _avatar: Option<&[u8]>,
) -> bool {
    false
}

#[cfg(not(target_os = "android"))]
pub fn home_screen_shortcut_supported() -> bool {
    false
}

#[cfg(not(target_os = "android"))]
pub fn add_home_screen_shortcut(
    _label: &str,
    _key: &crate::notification_key::NotificationKey,
    _avatar: Option<&[u8]>,
) -> Result<(), String> {
    Err("Shortcuts are not available on this platform".to_string())
}

#[cfg(not(target_os = "android"))]
pub fn set_screen_security_enabled(_enabled: bool) {}

#[cfg(target_os = "linux")]
pub fn unified_push_distributors() -> Vec<(String, String)> {
    crate::desktop_push::distributors()
}

#[cfg(all(
    not(target_os = "android"),
    not(target_os = "linux"),
    not(target_family = "wasm")
))]
pub fn unified_push_distributors() -> Vec<(String, String)> {
    Vec::new()
}

#[cfg(target_family = "wasm")]
pub fn unified_push_distributors() -> Vec<(String, String)> {
    Vec::new()
}

#[cfg(target_os = "linux")]
pub fn select_unified_push_distributor(package: &str) -> bool {
    crate::desktop_push::select(package)
}

#[cfg(all(
    not(target_os = "android"),
    not(target_os = "linux"),
    not(target_family = "wasm")
))]
pub fn select_unified_push_distributor(_package: &str) -> bool {
    false
}

#[cfg(target_family = "wasm")]
pub fn select_unified_push_distributor(_package: &str) -> bool {
    false
}

#[cfg(target_os = "linux")]
pub fn register_unified_push() {
    crate::desktop_push::register();
}

#[cfg(all(
    not(target_os = "android"),
    not(target_os = "linux"),
    not(target_family = "wasm")
))]
pub fn register_unified_push() {}

#[cfg(target_os = "linux")]
pub fn unified_push_endpoint() -> Option<String> {
    crate::desktop_push::endpoint()
}

#[cfg(all(
    not(target_os = "android"),
    not(target_os = "linux"),
    not(target_family = "wasm")
))]
pub fn unified_push_endpoint() -> Option<String> {
    None
}

#[cfg(target_family = "wasm")]
pub fn unified_push_endpoint() -> Option<String> {
    crate::web_push::endpoint()
}

pub fn supports_unified_push() -> bool {
    cfg!(any(
        target_os = "android",
        target_os = "linux",
        target_family = "wasm"
    ))
}

#[cfg(target_os = "android")]
pub fn set_push_listeners(
    on_message: impl Fn() + Send + Sync + 'static,
    on_payload: impl Fn(String) + Send + Sync + 'static,
    on_endpoint: impl Fn(String) + Send + Sync + 'static,
) {
    crate::platform::android::set_push_listeners(on_message, on_payload, on_endpoint);
}

#[cfg(target_os = "linux")]
pub fn set_push_listeners(
    on_message: impl Fn() + Send + Sync + 'static,
    on_payload: impl Fn(String) + Send + Sync + 'static,
    on_endpoint: impl Fn(String) + Send + Sync + 'static,
) {
    crate::desktop_push::set_listeners(on_message, on_payload, on_endpoint);
}

#[cfg(target_family = "wasm")]
pub fn set_push_listeners(
    on_message: impl Fn() + 'static,
    on_payload: impl Fn(String) + 'static,
    _on_endpoint: impl Fn(String) + 'static,
) {
    crate::web_push::set_listeners(on_message, on_payload);
}

#[cfg(all(
    not(target_os = "android"),
    not(target_os = "linux"),
    not(target_family = "wasm")
))]
pub fn set_push_listeners(
    _on_message: impl Fn() + Send + Sync + 'static,
    _on_payload: impl Fn(String) + Send + Sync + 'static,
    _on_endpoint: impl Fn(String) + Send + Sync + 'static,
) {
}

#[cfg(not(target_os = "android"))]
pub fn device_model() -> String {
    if cfg!(target_family = "wasm") {
        "Web"
    } else {
        std::env::consts::OS
    }
    .to_string()
}

#[cfg(not(target_os = "android"))]
pub fn network_kind() -> &'static str {
    "Wi-Fi"
}

#[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
static NOTIFICATION_CLICK: std::sync::OnceLock<
    std::sync::Mutex<Option<std::sync::Arc<dyn Fn(String) + Send + Sync>>>,
> = std::sync::OnceLock::new();

#[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
pub fn set_notification_click_handler(handler: impl Fn(String) + Send + Sync + 'static) {
    let slot = NOTIFICATION_CLICK.get_or_init(|| std::sync::Mutex::new(None));
    *slot.lock().unwrap_or_else(|error| error.into_inner()) = Some(std::sync::Arc::new(handler));
}

#[cfg(target_os = "linux")]
struct PostedNotification {
    handle: std::sync::Arc<notify_rust::NotificationHandle>,
    link: String,
}

#[cfg(target_os = "linux")]
static POSTED: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<String, PostedNotification>>,
> = std::sync::LazyLock::new(Default::default);

#[cfg(target_os = "linux")]
fn post_linux(mut notification: notify_rust::Notification, alert: crate::notifications::Alert<'_>) {
    use std::sync::Arc;
    let tag = alert.tag();
    notification.action("default", &crate::l10n::text("notif_open"));
    notification.hint(notify_rust::Hint::SuppressSound(!alert.sound));
    if let Some(bytes) = alert.media.or(alert.avatar)
        && let Some(image) = sretch::thumbnail(bytes, 256)
        && let Ok(image) = notify_rust::Image::from_rgba(
            image.width() as i32,
            image.height() as i32,
            image.into_raw(),
        )
    {
        notification.image_data(image);
    }
    let mut posted = POSTED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(previous) = posted.get(&tag) {
        notification.id(previous.handle.id());
    }
    let Ok(handle) = notification.show() else {
        return;
    };
    if let Some(previous) = posted.get_mut(&tag)
        && previous.handle.id() == handle.id()
    {
        previous.link = alert.link();
        return;
    }
    let handle = Arc::new(handle);
    posted.insert(
        tag.clone(),
        PostedNotification {
            handle: handle.clone(),
            link: alert.link(),
        },
    );
    drop(posted);
    std::thread::spawn(move || {
        futures_lite::future::block_on(handle.wait_for_action_async(|response| {
            let mut posted = POSTED.lock().unwrap_or_else(|e| e.into_inner());
            if !posted
                .get(&tag)
                .is_some_and(|entry| Arc::ptr_eq(&entry.handle, &handle))
            {
                return;
            }
            let Some(entry) = posted.remove(&tag) else {
                return;
            };
            drop(posted);
            if matches!(
                response,
                notify_rust::NotificationResponse::Default
                    | notify_rust::NotificationResponse::Action(_)
            ) && let Some(handler) = NOTIFICATION_CLICK
                .get()
                .and_then(|s| s.lock().ok()?.clone())
            {
                handler(entry.link);
            }
        }));
    });
}

#[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
pub fn notify_room(alert: crate::notifications::Alert<'_>) {
    let mut notification = notify_rust::Notification::new();
    notification.summary(alert.title).body(alert.body);
    if alert.sound {
        notification.sound_name("message-new-instant");
    }
    #[cfg(target_os = "linux")]
    post_linux(notification, alert);
    #[cfg(not(target_os = "linux"))]
    {
        use std::hash::{Hash, Hasher};
        let mut id = std::collections::hash_map::DefaultHasher::new();
        alert.tag().hash(&mut id);
        notification.id(id.finish() as u32);
        let Ok(handle) = notification.show() else {
            return;
        };
        let handler = NOTIFICATION_CLICK.get().and_then(|slot| {
            slot.lock()
                .unwrap_or_else(|error| error.into_inner())
                .clone()
        });
        let Some(handler) = handler else {
            return;
        };
        let room = alert.link();
        std::thread::spawn(move || {
            let _ =
                handle.wait_for_response(move |response: &notify_rust::NotificationResponse| {
                    if matches!(
                        response,
                        notify_rust::NotificationResponse::Default
                            | notify_rust::NotificationResponse::Action(_)
                    ) {
                        handler(room.clone());
                    }
                });
        });
    }
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    static POSTED_NOTIFICATIONS:
        std::cell::RefCell<std::collections::HashMap<String, web_sys::Notification>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
    static NOTIFICATION_CLICK: std::cell::RefCell<Option<Box<dyn Fn(String)>>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(target_arch = "wasm32")]
pub fn set_notification_click_handler(handler: impl Fn(String) + 'static) {
    NOTIFICATION_CLICK.with(|slot| *slot.borrow_mut() = Some(Box::new(handler)));
}

#[cfg(target_arch = "wasm32")]
pub fn notify_room(alert: crate::notifications::Alert<'_>) {
    use wasm_bindgen::JsCast;

    if web_sys::Notification::permission() != web_sys::NotificationPermission::Granted {
        return;
    }
    if crate::web_push::send(serde_json::json!({
        "type":"SAGES_NOTIFY", "title":alert.title, "body":alert.body,
        "account":alert.account, "protocol":alert.protocol,
        "room_id":alert.room, "thread_id":alert.thread, "event_id":alert.event,
        "timestamp":alert.timestamp, "sound":alert.sound, "vibrate":alert.vibrate,
        "call":alert.call,
    })) {
        return;
    }
    let tag = alert.tag();
    let room_id = tag.as_str();
    let options = web_sys::NotificationOptions::new();
    options.set_body(alert.body);
    options.set_tag(room_id);
    let Ok(notification) = web_sys::Notification::new_with_options(alert.title, &options) else {
        return;
    };
    let room = alert.link();
    let click = wasm_bindgen::closure::Closure::once(move |_event: web_sys::Event| {
        if let Some(window) = web_sys::window() {
            let _ = window.focus();
        }
        let room = room.clone();
        NOTIFICATION_CLICK.with(|slot| {
            if let Some(handler) = slot.borrow().as_ref() {
                handler(room);
            }
        });
    });
    notification.set_onclick(Some(click.as_ref().unchecked_ref()));
    click.forget();
    POSTED_NOTIFICATIONS.with(|posted| {
        posted.borrow_mut().insert(room_id.to_owned(), notification);
    });
}

#[cfg(target_os = "linux")]
pub fn cancel_room_notifications(tag: &str) {
    let entry = POSTED.lock().unwrap_or_else(|e| e.into_inner()).remove(tag);
    if let Some(entry) = entry {
        std::thread::spawn(move || futures_lite::future::block_on(entry.handle.close_async()));
    }
}

#[cfg(not(any(target_os = "linux", target_os = "android", target_arch = "wasm32")))]
pub fn cancel_room_notifications(_room_id: &str) {}

#[cfg(target_arch = "wasm32")]
pub fn cancel_room_notifications(room_id: &str) {
    crate::web_push::send(serde_json::json!({"type":"SAGES_CANCEL", "tag":room_id}));
    POSTED_NOTIFICATIONS.with(|posted| {
        if let Some(notification) = posted.borrow_mut().remove(room_id) {
            notification.close();
        }
    });
}

#[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
pub fn notifications_granted() -> bool {
    true
}

#[cfg(target_arch = "wasm32")]
pub fn notifications_granted() -> bool {
    web_sys::Notification::permission() == web_sys::NotificationPermission::Granted
}

#[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
pub fn request_notification_permission() -> bool {
    true
}

#[cfg(not(target_os = "android"))]
pub fn record_audio_granted() -> bool {
    true
}

#[cfg(not(target_os = "android"))]
pub fn request_record_audio_permission() -> bool {
    true
}

#[cfg(target_arch = "wasm32")]
pub fn request_notification_permission() -> bool {
    request_notification_permission_async(|_| {});
    notifications_granted()
}

/// Ask the browser for notification permission and report the answer once
/// the user responds. The prompt only appears after a user gesture.
#[cfg(target_arch = "wasm32")]
pub fn request_notification_permission_async(callback: impl FnOnce(bool) + 'static) {
    if notifications_granted() {
        callback(true);
        return;
    }
    let Ok(promise) = web_sys::Notification::request_permission() else {
        callback(false);
        return;
    };
    wasm_bindgen_futures::spawn_local(async move {
        let granted = match wasm_bindgen_futures::JsFuture::from(promise).await {
            Ok(value) => value.as_string().as_deref() == Some("granted"),
            Err(_) => false,
        };
        callback(granted);
        repose_core::request_frame();
    });
}

#[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
pub fn pick_files(
    title: String,
    extensions: &'static [&'static str],
    multiple: bool,
    selected: impl FnOnce(Vec<PathBuf>) + 'static,
) {
    let mut dialog = rfd::FileDialog::new();
    if !extensions.is_empty() {
        dialog = dialog.add_filter(title, extensions);
    }
    let files = if multiple {
        dialog.pick_files()
    } else {
        dialog.pick_file().map(|path| vec![path])
    };
    if let Some(files) = files {
        selected(files);
    }
}

#[cfg(not(target_family = "wasm"))]
pub type PickedFile = PathBuf;

#[cfg(target_family = "wasm")]
#[derive(Clone, PartialEq)]
pub struct PickedFile {
    pub name: PathBuf,
    pub bytes: std::sync::Arc<[u8]>,
}

#[cfg(target_family = "wasm")]
impl std::ops::Deref for PickedFile {
    type Target = std::path::Path;
    fn deref(&self) -> &Self::Target {
        &self.name
    }
}

pub fn read_picked(file: &PickedFile) -> std::io::Result<Vec<u8>> {
    #[cfg(target_family = "wasm")]
    return Ok(file.bytes.to_vec());
    #[cfg(not(target_family = "wasm"))]
    std::fs::read(file)
}

#[cfg(target_family = "wasm")]
pub fn select_web_files(
    accept: &str,
    multiple: bool,
) -> impl std::future::Future<Output = Result<Option<web_sys::FileList>, wasm_bindgen::JsValue>> + use<>
{
    use wasm_bindgen::JsCast;
    let input = web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.create_element("input").ok())
        .and_then(|element| element.dyn_into::<web_sys::HtmlInputElement>().ok());
    let selection = input.map(|input| {
        input.set_type("file");
        input.set_multiple(multiple);
        input.set_accept(accept);
        let selection = js_sys::Promise::new(&mut |resolve, _| {
            input.set_onchange(Some(&resolve));
            input.set_oncancel(Some(&resolve));
        });
        input.click();
        (input, selection)
    });
    async move {
        let (input, selection) = selection.ok_or(wasm_bindgen::JsValue::NULL)?;
        wasm_bindgen_futures::JsFuture::from(selection).await?;
        Ok(input.files().filter(|files| files.length() != 0))
    }
}

#[cfg(target_family = "wasm")]
pub fn pick_files(
    _title: String,
    extensions: &'static [&'static str],
    multiple: bool,
    selected: impl FnOnce(Vec<PickedFile>) + 'static,
) {
    let accept = extensions
        .iter()
        .map(|ext| format!(".{ext}"))
        .collect::<Vec<_>>()
        .join(",");
    let selection = select_web_files(&accept, multiple);
    wasm_bindgen_futures::spawn_local(async move {
        let Ok(Some(files)) = selection.await else {
            return;
        };
        let mut selected_files = Vec::new();
        let mut remaining = 250 * 1024 * 1024_u64;
        for i in 0..files.length() {
            let Some(file) = files.item(i) else { continue };
            let size = file.size() as u64;
            if size > remaining {
                crate::app::show_snackbar("File selection exceeds 250 MiB.".into());
                return;
            }
            let Ok(buffer) = wasm_bindgen_futures::JsFuture::from(file.array_buffer()).await else {
                crate::app::show_snackbar(crate::l10n::text_with(
                    "upload_failed_named",
                    &[&file.name()],
                ));
                return;
            };
            selected_files.push(PickedFile {
                name: file.name().into(),
                bytes: js_sys::Uint8Array::new(&buffer).to_vec().into(),
            });
            remaining -= size;
        }
        selected(selected_files);
        repose_core::request_frame();
    });
}

#[cfg(not(target_family = "wasm"))]
pub fn capture_photo(selected: impl FnOnce(Vec<PathBuf>) + 'static) {
    match crate::components::camera_capture::capture_photo_frame() {
        Ok(path) => selected(vec![path]),
        Err(error) => crate::app::show_snackbar(error),
    }
}

#[cfg(target_family = "wasm")]
pub fn capture_photo(selected: impl FnOnce(Vec<PathBuf>) + 'static) {
    let _ = selected;
    crate::app::show_snackbar("Camera is not available on the web.".to_string());
}

pub fn pick_file(
    title: String,
    extensions: &'static [&'static str],
    selected: impl FnOnce(PickedFile) + 'static,
) {
    pick_files(title, extensions, false, move |files| {
        if let Some(file) = files.into_iter().next() {
            selected(file);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oauth_callback_is_recognised_in_query_and_fragment() {
        assert!(oauth_callback_href("https://app.example/?code=abc&state=x"));
        assert!(oauth_callback_href("https://app.example/#code=abc"));
        assert!(oauth_callback_href(
            "https://app.example/?error=access_denied"
        ));
        assert!(oauth_callback_href("https://app.example/?state=xyz"));
    }

    #[test]
    fn oauth_poll_prefers_a_stored_callback() {
        let callback = "https://app.example/?code=1".to_owned();
        assert_eq!(
            poll_oauth_popup(Some(callback.clone()), true, None),
            OauthPoll::Done(callback)
        );
    }

    #[test]
    fn oauth_poll_reads_the_popup_location() {
        let href = "https://app.example/?code=abc&state=x".to_owned();
        assert_eq!(
            poll_oauth_popup(None, false, Some(href.clone())),
            OauthPoll::Done(href)
        );
    }

    #[test]
    fn oauth_poll_reads_the_location_of_a_closed_popup() {
        let href = "https://app.example/?code=abc".to_owned();
        assert_eq!(
            poll_oauth_popup(None, true, Some(href.clone())),
            OauthPoll::Done(href)
        );
        assert_eq!(poll_oauth_popup(None, true, None), OauthPoll::Closed);
    }

    #[test]
    fn oauth_poll_keeps_waiting() {
        assert_eq!(poll_oauth_popup(None, false, None), OauthPoll::Wait);
        assert_eq!(
            poll_oauth_popup(None, false, Some("https://app.example/".into())),
            OauthPoll::Wait
        );
        assert_eq!(poll_oauth_popup(None, true, None), OauthPoll::Closed);
    }

    #[test]
    fn ordinary_urls_are_not_oauth_callbacks() {
        assert!(!oauth_callback_href("https://app.example/"));
        assert!(!oauth_callback_href("https://app.example/?foo=bar"));
        assert!(!oauth_callback_href("https://app.example/room/!id"));
    }
}
