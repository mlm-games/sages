use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    sync::{OnceLock, mpsc},
};

use jni::{JavaVM, jni_sig, jni_str, objects::JObject};
use repose_core::modifier::PaddingValues;
use repose_core::prelude::*;
use repose_ui::{Box as UiBox, ViewExt};
use rlobkit_dialogs::{OpenFileOptions, RlobKit, RlobKitMode, RlobKitType, SaveFileOptions};
use winit::platform::android::activity::AndroidApp;

mod browser;
pub(crate) mod call_media;
pub use browser::sign_in;

pub fn take_matrix_link() -> Option<crate::matrix_links::MatrixLink> {
    use rlobkit_app_events::intents::{IntentAction, drain_intents_from};

    drain_intents_from(&data_dir())
        .into_iter()
        .rev()
        .find_map(|intent| {
            if intent.action != IntentAction::View {
                return None;
            }
            crate::matrix_links::parse(intent.file()?.uri()?)
        })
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
    rlobkit_app_events::intents::set_on_new_intent(repose_platform::wake_event_loop);
    with_context(rustls_platform_verifier::android::init_with_env)?;
    Ok(())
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
    let context = ndk_context::android_context();
    let vm = unsafe { JavaVM::from_raw(context.vm().cast()) };
    vm.attach_current_thread_for_scope(|env| {
        let application = unsafe { JObject::from_raw(env, context.context().cast()) };
        let application = env.new_local_ref(&application)?;
        task(env, application)
    })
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

pub fn share_file(path: &Path, mime: &str) {
    let _ = with_context(|env, _ctx| {
        let path_str = env.new_string(path.to_string_lossy().as_ref())?;
        let mime_str = env.new_string(mime)?;
        env.call_static_method(
            jni_str!("rust/rlobkit/RlobKitMainActivity"),
            jni_str!("shareFile"),
            jni_sig!("(Ljava/lang/String;Ljava/lang/String;)V"),
            &[(&path_str).into(), (&mime_str).into()],
        )?;
        env.exception_catch()?;
        Ok(())
    });
}

pub fn open_file(path: &Path, mime: &str) {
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
