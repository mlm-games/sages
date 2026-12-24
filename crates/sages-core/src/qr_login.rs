use std::path::PathBuf;
use std::sync::Arc;

use crossbeam_channel::Sender;
use futures_util::StreamExt;
use matrix_sdk::authentication::oauth::qrcode::{
    CheckCodeSender, ContinuationMessageSender, GeneratedQrProgress, GrantLoginProgress,
    LoginProgress, QRCodeGrantLoginError, QRCodeLoginError, QrCodeData, QrProgress,
    SecureChannelError,
};
use matrix_sdk::authentication::oauth::registration::{
    ApplicationType, ClientMetadata, Localized, OAuthGrantType,
};
use matrix_sdk::reqwest::Url;
use matrix_sdk::ruma::serde::Raw;

use crate::{CoreClient, FfiError};

#[derive(Clone)]
pub struct QrMatrix {
    pub size: u32,
    pub modules: Vec<u8>,
}

#[derive(Clone)]
pub enum QrLoginEvent {
    Ready(QrMatrix),
    Scanned,
    WaitingForToken { user_code: String },
    SyncingSecrets,
    Done,
    Error { message: String },
}

#[derive(Clone)]
pub enum QrGrantEvent {
    CheckCode { code: u8 },
    WaitingForAuth { verification_uri: String },
    SyncingSecrets,
    Done,
    Error { message: String },
}

fn rendezvous_unsupported(error: &SecureChannelError) -> bool {
    matches!(
        error,
        SecureChannelError::RendezvousChannel(http)
            if matches!(
                http.client_api_error_kind(),
                Some(
                    matrix_sdk::ruma::api::error::ErrorKind::NotFound
                        | matrix_sdk::ruma::api::error::ErrorKind::Unrecognized
                )
            )
    )
}

fn qr_login_error_message(error: &QRCodeLoginError) -> String {
    if let QRCodeLoginError::SecureChannel(channel_error) = error {
        if rendezvous_unsupported(channel_error) {
            return "This server doesn't support QR code login".to_owned();
        }
    }
    error.to_string()
}

fn qr_grant_error_message(error: &QRCodeGrantLoginError) -> String {
    if let QRCodeGrantLoginError::SecureChannel(channel_error) = error {
        if rendezvous_unsupported(channel_error) {
            return "This server doesn't support QR code login".to_owned();
        }
    }
    error.to_string()
}

fn render_qr(data: &[u8]) -> Result<QrMatrix, String> {
    let code = qrcode::QrCode::new(data).map_err(|e| format!("Could not render QR code: {e}"))?;
    let size = code.width() as u32;
    let modules = code
        .to_colors()
        .into_iter()
        .map(|color| u8::from(color == qrcode::Color::Dark))
        .collect();
    Ok(QrMatrix { size, modules })
}

fn qr_registration() -> Raw<ClientMetadata> {
    let client_uri =
        Url::parse("https://github.com/mlm-games/sages").expect("static client URI should parse");
    let redirect_uri =
        Url::parse("com.github.mlm-games.sages:/oauth").expect("static redirect URI should parse");
    let client_uri = Localized::new(client_uri, []);
    let metadata = ClientMetadata {
        client_name: Some(Localized::new("Sages".to_owned(), [])),
        policy_uri: Some(client_uri.clone()),
        tos_uri: Some(client_uri.clone()),
        ..ClientMetadata::new(
            ApplicationType::Native,
            vec![
                OAuthGrantType::AuthorizationCode {
                    redirect_uris: vec![redirect_uri],
                },
                OAuthGrantType::DeviceCode,
            ],
            client_uri,
        )
    };
    Raw::new(&metadata).expect("client metadata should serialize")
}

pub struct QrLoginSession {
    task: crate::task_spawn::DetachedHandle,
    check_code: Arc<tokio::sync::Mutex<Option<CheckCodeSender>>>,
}

impl QrLoginSession {
    pub fn start(
        core: Arc<CoreClient>,
        store_dir: PathBuf,
        device_name: Option<String>,
        tx: Sender<QrLoginEvent>,
    ) -> Result<Self, FfiError> {
        let sdk = core.sdk.clone();
        let check_code = Arc::new(tokio::sync::Mutex::new(None));
        let session_check_code = check_code.clone();
        let progress_check_code = check_code.clone();
        let registration = qr_registration().into();

        let task = crate::task_spawn::spawn_detached(async move {
            let oauth = sdk.oauth();
            let mut login = oauth.login_with_qr_code(Some(&registration)).generate();
            login.with_msc4388_support();
            let mut progress = login.subscribe_to_progress();

            let progress_tx = tx.clone();
            let progress_task = crate::task_spawn::spawn_detached(async move {
                while let Some(update) = progress.next().await {
                    match update {
                        LoginProgress::Starting => {}
                        LoginProgress::EstablishingSecureChannel(GeneratedQrProgress::QrReady(
                            data,
                        )) => match render_qr(&data.to_bytes()) {
                            Ok(matrix) => {
                                let _ = progress_tx.send(QrLoginEvent::Ready(matrix));
                            }
                            Err(message) => {
                                let _ = progress_tx.send(QrLoginEvent::Error { message });
                            }
                        },
                        LoginProgress::EstablishingSecureChannel(
                            GeneratedQrProgress::QrScanned(sender),
                        ) => {
                            *progress_check_code.lock().await = Some(sender);
                            let _ = progress_tx.send(QrLoginEvent::Scanned);
                        }
                        LoginProgress::WaitingForToken { user_code } => {
                            let _ = progress_tx.send(QrLoginEvent::WaitingForToken { user_code });
                        }
                        LoginProgress::SyncingSecrets => {
                            let _ = progress_tx.send(QrLoginEvent::SyncingSecrets);
                        }
                        LoginProgress::Done => {}
                    }
                }
            });

            let outcome = login.await;
            progress_task.abort();
            *check_code.lock().await = None;

            match outcome {
                Ok(()) => {
                    core.finish_authenticated_setup_common().await;
                    crate::update_device_name(&core, device_name).await;
                    crate::platform::build_and_persist_session(&sdk, &store_dir).await;
                    let _ = tx.send(QrLoginEvent::Done);
                }
                Err(error) => {
                    let _ = tx.send(QrLoginEvent::Error {
                        message: qr_login_error_message(&error),
                    });
                }
            }
        });

        Ok(Self {
            task,
            check_code: session_check_code,
        })
    }

    pub async fn submit_check_code(&self, code: u8) -> Result<(), FfiError> {
        let sender =
            self.check_code.lock().await.take().ok_or_else(|| {
                FfiError::Msg("QR login is not waiting for a check code".to_owned())
            })?;
        sender
            .send(code)
            .await
            .map_err(|e| FfiError::Msg(e.to_string()))
    }

    pub async fn cancel(self) -> bool {
        let was_running = !self.task.is_finished();
        self.task.abort();
        *self.check_code.lock().await = None;
        was_running
    }
}

pub struct QrGrantSession {
    task: crate::task_spawn::DetachedHandle,
    continuation: Arc<tokio::sync::Mutex<Option<ContinuationMessageSender>>>,
}

impl QrGrantSession {
    pub fn start(
        core: Arc<CoreClient>,
        qr_data: Vec<u8>,
        tx: Sender<QrGrantEvent>,
    ) -> Result<Self, FfiError> {
        let sdk = core.sdk.clone();
        let continuation = Arc::new(tokio::sync::Mutex::new(None));
        let session_continuation = continuation.clone();
        let progress_continuation = continuation.clone();
        let progress_tx = tx.clone();

        let task = crate::task_spawn::spawn_detached(async move {
            let data = match QrCodeData::from_bytes(&qr_data) {
                Ok(data) => data,
                Err(error) => {
                    let _ = tx.send(QrGrantEvent::Error {
                        message: error.to_string(),
                    });
                    return;
                }
            };

            let oauth = sdk.oauth();
            let grant = oauth.grant_login_with_qr_code().scan(&data);
            let mut progress = grant.subscribe_to_progress();

            let progress_task = crate::task_spawn::spawn_detached(async move {
                while let Some(update) = progress.next().await {
                    match update {
                        GrantLoginProgress::Starting => {}
                        GrantLoginProgress::EstablishingSecureChannel(QrProgress {
                            check_code,
                        }) => {
                            let _ = progress_tx.send(QrGrantEvent::CheckCode { code: check_code });
                        }
                        GrantLoginProgress::WaitingForAuth {
                            verification_uri,
                            continuation_sender,
                        } => {
                            *progress_continuation.lock().await = Some(continuation_sender);
                            let _ = progress_tx.send(QrGrantEvent::WaitingForAuth {
                                verification_uri: verification_uri.to_string(),
                            });
                        }
                        GrantLoginProgress::SyncingSecrets => {
                            let _ = progress_tx.send(QrGrantEvent::SyncingSecrets);
                        }
                        GrantLoginProgress::Done => {}
                    }
                }
            });

            let outcome = grant.await;
            progress_task.abort();
            *continuation.lock().await = None;

            match outcome {
                Ok(()) => {
                    let _ = tx.send(QrGrantEvent::Done);
                }
                Err(error) => {
                    let _ = tx.send(QrGrantEvent::Error {
                        message: qr_grant_error_message(&error),
                    });
                }
            }
        });

        Ok(Self {
            task,
            continuation: session_continuation,
        })
    }

    pub async fn confirm(&self) -> Result<(), FfiError> {
        let sender = self.continuation.lock().await.take().ok_or_else(|| {
            FfiError::Msg("QR login grant is not waiting for confirmation".to_owned())
        })?;
        sender
            .confirm()
            .await
            .map_err(|e| FfiError::Msg(e.to_string()))
    }

    pub async fn cancel(self) -> bool {
        if let Some(sender) = self.continuation.lock().await.take() {
            let _ = sender.cancel().await;
            return true;
        }
        let was_running = !self.task.is_finished();
        self.task.abort();
        was_running
    }
}

pub fn decode_grant_image(path: &std::path::Path) -> Result<Vec<u8>, FfiError> {
    decode_grant_reader(image::ImageReader::open(path).map_err(FfiError::from)?)
}

pub fn decode_grant_bytes(bytes: &[u8]) -> Result<Vec<u8>, FfiError> {
    decode_grant_reader(image::ImageReader::new(std::io::Cursor::new(bytes)))
}

fn decode_grant_reader(
    reader: image::ImageReader<impl std::io::BufRead + std::io::Seek>,
) -> Result<Vec<u8>, FfiError> {
    let invalid = || FfiError::Msg("No QR code was found in that image.".to_owned());
    let mut reader = reader.with_guessed_format().map_err(FfiError::from)?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().map_err(|_| invalid())?.into_luma8();
    let mut source = rqrr::PreparedImage::prepare(image);
    for grid in source.detect_grids() {
        let mut bytes = Vec::new();
        if grid.decode_to(&mut bytes).is_ok() && QrCodeData::from_bytes(&bytes).is_ok() {
            return Ok(bytes);
        }
    }
    Err(invalid())
}
