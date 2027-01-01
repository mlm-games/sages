#![recursion_limit = "256"]

use js_int::UInt;
use matrix_sdk::live_locations_observer::LiveLocationShare;
use matrix_sdk::ruma::events::rtc::notification::CallIntent;

use matrix_sdk::authentication::oauth::registration::{
    ApplicationType, ClientMetadata, Localized, OAuthGrantType,
};
use matrix_sdk::config::RequestConfig;
use matrix_sdk::reqwest::Url;
use matrix_sdk::ruma::events::{AnySyncMessageLikeEvent, AnySyncStateEvent, AnySyncTimelineEvent};
use matrix_sdk::ruma::room_version_rules::RoomVersionRules;
use matrix_sdk::ruma::serde::Raw;
#[cfg(not(target_family = "wasm"))]
use matrix_sdk::search_index::SearchIndexStoreKind;
use matrix_sdk_ui::notification_client::NotificationItem;
use matrix_sdk_ui::timeline::default_event_filter;
use matrix_sdk_ui::{
    eyeball_im::Vector,
    timeline::{TimelineDetails, TimelineEventItemId},
};
use mime::Mime;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
use tracing::{trace, warn};
use web_time::Duration;

#[cfg(target_os = "android")]
mod android_tls;
mod auto_download;
pub use auto_download::AutoDownload;
mod core;
pub mod driver;
mod errors;
mod image_packs;
mod observe;
mod platform;
pub mod qr_login;
mod sections;
pub mod task_spawn;
mod types;
mod verification_flow;
pub use verification_flow::{EmojiEntry, VerifEvent};

pub use core::{CoreClient, DelayedContent, ROOM_MENTION_LINK, TimelineManager};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangePasswordKind {
    Success,
    WrongPassword,
    Rejected,
    Unsupported,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangePasswordOutcome {
    pub kind: ChangePasswordKind,
    pub message: Option<String>,
}

impl ChangePasswordOutcome {
    pub fn new(kind: ChangePasswordKind) -> Self {
        Self {
            kind,
            message: None,
        }
    }

    pub fn with_message(kind: ChangePasswordKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: Some(message.into()),
        }
    }
}
pub use image_packs::{PackImageDraft, PackWrite, suggest_image_shortcodes};
pub use types::*;

use errors::{IntoFfi, OptionFfi};

use matrix_sdk::{
    Client as SdkClient, Room,
    media::MediaRetentionPolicy,
    ruma::events::room::{EncryptedFile, MediaSource},
};
use matrix_sdk::{
    encryption::BackupDownloadStrategy,
    ruma::{OwnedMxcUri, OwnedRoomId, RoomId},
};
use matrix_sdk::{encryption::EncryptionSettings, ruma};
use matrix_sdk_base::event_cache::store::{DynEventCacheStore, EventCacheStoreLockState};
use matrix_sdk_ui::{
    eyeball_im::VectorDiff,
    notification_client::NotificationEvent,
    timeline::{
        EventSendState, EventTimelineItem, MsgLikeContent, MsgLikeKind, Timeline, TimelineItem,
        TimelineItemContent,
    },
};

use matrix_sdk::ruma::events::poll::{
    start::PollKind as RumaPollKind,
    unstable_start::{
        NewUnstablePollStartEventContent, UnstablePollAnswer, UnstablePollAnswers,
        UnstablePollStartContentBlock,
    },
};
use matrix_sdk::widget::{Capabilities, CapabilitiesProvider};
use std::panic::{AssertUnwindSafe, catch_unwind};

fn sages_client_metadata(redirect_uri: &Url) -> Raw<ClientMetadata> {
    let host_is_loopback = matches!(
        redirect_uri.host_str(),
        Some("localhost") | Some("127.0.0.1") | Some("[::1]")
    );
    let is_loopback_http = matches!(redirect_uri.scheme(), "http")
        && host_is_loopback
        && redirect_uri.port().is_some();

    let registered_redirect_uri = if is_loopback_http {
        let mut uri = redirect_uri.clone();
        uri.set_port(None)
            .expect("loopback http URL should accept clearing the port");
        uri
    } else {
        redirect_uri.clone()
    };

    let is_localhost = matches!(
        registered_redirect_uri.host_str(),
        Some("localhost") | Some("127.0.0.1") | Some("[::1]")
    );

    let is_web_redirect = matches!(registered_redirect_uri.scheme(), "http" | "https");
    let use_web_metadata = is_web_redirect && !is_localhost;

    let application_type = if use_web_metadata {
        ApplicationType::Web
    } else {
        ApplicationType::Native
    };

    let fallback_client_uri = Url::parse("https://github.com/mlm-games/sages").expect("valid URL");

    let client_uri = Localized::new(
        if use_web_metadata {
            Url::parse(&registered_redirect_uri.origin().ascii_serialization())
                .unwrap_or_else(|_| fallback_client_uri.clone())
        } else {
            fallback_client_uri.clone()
        },
        [],
    );

    let metadata = ClientMetadata {
        client_name: Some(Localized::new("Sages".to_owned(), [])),
        policy_uri: Some(client_uri.clone()),
        tos_uri: Some(client_uri.clone()),
        ..ClientMetadata::new(
            application_type,
            vec![OAuthGrantType::AuthorizationCode {
                redirect_uris: vec![registered_redirect_uri],
            }],
            client_uri,
        )
    };
    Raw::new(&metadata).expect("Couldn't serialize client metadata")
}

pub fn with_uploaded_image_info(
    config: matrix_sdk::attachment::AttachmentConfig,
    data: &[u8],
    mime_type: &Mime,
) -> matrix_sdk::attachment::AttachmentConfig {
    use matrix_sdk::attachment::{AttachmentInfo, BaseImageInfo};

    if mime_type.type_() != mime::IMAGE {
        return config;
    }
    let Some(image) = decode_upright_image(data) else {
        return config;
    };
    let thumb = image.thumbnail(32, 32).to_rgba8();
    let Ok(blurhash) = blurhash::encode_image(4, 3, &thumb) else {
        return config;
    };
    config.info(AttachmentInfo::Image(BaseImageInfo {
        width: matrix_sdk::ruma::UInt::new(u64::from(image.width())),
        height: matrix_sdk::ruma::UInt::new(u64::from(image.height())),
        size: matrix_sdk::ruma::UInt::new(data.len() as u64),
        blurhash: Some(blurhash),
        is_animated: (mime_type.essence_str() == "image/gif").then_some(true),
    }))
}

fn decode_upright_image(data: &[u8]) -> Option<image::DynamicImage> {
    use image::ImageDecoder;

    let mut reader = image::ImageReader::new(std::io::Cursor::new(data))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let orientation = decoder.orientation().ok()?;
    let mut image = image::DynamicImage::from_decoder(decoder).ok()?;
    image.apply_orientation(orientation);
    Some(image)
}

pub(crate) async fn queue_send_attachment(
    room: &Room,
    filename: String,
    mime_type: Mime,
    data: Vec<u8>,
    mut config: matrix_sdk::attachment::AttachmentConfig,
    progress: Option<Box<dyn ProgressObserver>>,
) -> bool {
    let transaction_id = config
        .txn_id
        .clone()
        .unwrap_or_else(matrix_sdk::ruma::TransactionId::new);
    config.txn_id = Some(transaction_id.clone());
    let transaction_id = transaction_id.to_string();
    let total = data.len() as u64;

    struct UploadProgressGuard(matrix_sdk::Client);
    impl Drop for UploadProgressGuard {
        fn drop(&mut self) {
            self.0.send_queue().enable_upload_progress(false);
        }
    }
    let _upload_progress = UploadProgressGuard(room.client().clone());
    room.client().send_queue().enable_upload_progress(true);
    let (_local_echoes, mut updates) = match room.send_queue().subscribe().await {
        Ok(value) => value,
        Err(error) => {
            warn!("cannot subscribe to send queue: {error}");
            return false;
        }
    };

    if let Some(observer) = progress.as_ref() {
        observer.on_progress(0, Some(total));
    }

    if room
        .send_queue()
        .send_attachment(filename, mime_type, data, config)
        .await
        .is_err()
    {
        return false;
    }

    let mut lagged = 0u32;
    loop {
        match updates.recv().await {
            Ok(matrix_sdk::send_queue::RoomSendQueueUpdate::MediaUpload {
                related_to,
                progress: upload_progress,
                ..
            }) if related_to.as_str() == transaction_id.as_str() => {
                if let Some(observer) = progress.as_ref() {
                    observer.on_progress(
                        upload_progress.current as u64,
                        Some(upload_progress.total as u64),
                    );
                }
            }
            Ok(matrix_sdk::send_queue::RoomSendQueueUpdate::SentEvent {
                transaction_id: sent_transaction_id,
                ..
            }) if sent_transaction_id.as_str() == transaction_id.as_str() => {
                if let Some(observer) = progress {
                    observer.on_progress(total, Some(total));
                }
                return true;
            }
            Ok(matrix_sdk::send_queue::RoomSendQueueUpdate::SendError {
                transaction_id: failed_transaction_id,
                error,
                ..
            }) if failed_transaction_id.as_str() == transaction_id.as_str() => {
                warn!("send queue failed for {transaction_id}: {error}");
                return false;
            }
            Ok(matrix_sdk::send_queue::RoomSendQueueUpdate::CancelledLocalEvent {
                transaction_id: cancelled_transaction_id,
            }) if cancelled_transaction_id.as_str() == transaction_id.as_str() => {
                return false;
            }
            Ok(_) => {}
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                // The terminal update for this txn may be the one dropped; give
                // up after a few retries instead of waiting forever.
                lagged += 1;
                if lagged > 3 {
                    return false;
                }
                continue;
            }
            Err(tokio::sync::broadcast::error::RecvError::Closed) => return false,
        }
    }
}

fn now_ms() -> u64 {
    web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

pub fn strip_matrix_path(mut u: Url) -> Url {
    if let Some(idx) = u.path().find("/_matrix/") {
        let new_path = u.path()[..idx].to_string();
        u.set_path(&new_path);
        u.set_query(None);
        u.set_fragment(None);
    }
    u
}

/// True for hard authentication failures (revoked/unknown token), false for
/// transport problems.
pub fn is_hard_auth_error(e: &matrix_sdk::Error) -> bool {
    use matrix_sdk::ruma::api::error::ErrorKind;
    matches!(e, matrix_sdk::Error::AuthenticationRequired)
        || matches!(e, matrix_sdk::Error::Http(inner) if is_hard_http_auth_error(inner))
        || matches!(e.client_api_error_kind(), Some(ErrorKind::UnknownToken(info)) if !info.soft_logout)
}

fn is_hard_http_auth_error(error: &matrix_sdk::HttpError) -> bool {
    use matrix_sdk::authentication::oauth::error::{
        BasicErrorResponseType, OAuthError, RequestTokenError,
    };
    use matrix_sdk::ruma::api::error::ErrorKind;
    use matrix_sdk::{HttpError, RefreshTokenError};

    match error {
        HttpError::RefreshToken(RefreshTokenError::RefreshTokenRequired) => true,
        HttpError::RefreshToken(RefreshTokenError::MatrixAuth(inner)) => {
            matches!(inner.client_api_error_kind(), Some(ErrorKind::UnknownToken(info)) if !info.soft_logout)
        }
        HttpError::RefreshToken(RefreshTokenError::OAuth(error)) => matches!(
            &**error,
            OAuthError::RefreshToken(RequestTokenError::ServerResponse(response))
                if *response.error() == BasicErrorResponseType::InvalidGrant
        ),
        _ => {
            matches!(error.client_api_error_kind(), Some(ErrorKind::UnknownToken(info)) if !info.soft_logout)
        }
    }
}

fn cache_dir(dir: &PathBuf) -> PathBuf {
    dir.join("media_cache")
}

fn media_policy_from(
    max_cache_size_bytes: Option<u64>,
    max_file_size_bytes: Option<u64>,
    last_access_expiry_days: Option<u64>,
) -> MediaRetentionPolicy {
    let mut policy = MediaRetentionPolicy::empty()
        .with_max_cache_size(max_cache_size_bytes)
        .with_max_file_size(max_file_size_bytes)
        .with_last_access_expiry(
            last_access_expiry_days.map(|days| Duration::from_secs(days.min(3650) * 86_400)),
        );
    if policy.has_limitations() {
        policy = policy.with_cleanup_frequency(Some(Duration::from_secs(86_400)));
    }
    policy
}

pub(crate) async fn read_media_policy(
    sdk: &SdkClient,
) -> Result<MediaRetentionPolicyInfo, matrix_sdk::Error> {
    let policy = sdk.media().media_retention_policy().await?;
    Ok(MediaRetentionPolicyInfo {
        max_cache_size_bytes: policy.max_cache_size,
        max_file_size_bytes: policy.max_file_size,
        last_access_expiry_days: policy
            .last_access_expiry
            .map(|expiry| expiry.as_secs() / 86_400),
    })
}

pub(crate) async fn apply_media_policy(
    sdk: &SdkClient,
    max_cache_size_bytes: Option<u64>,
    max_file_size_bytes: Option<u64>,
    last_access_expiry_days: Option<u64>,
) -> Result<(), matrix_sdk::Error> {
    let media = sdk.media();
    media
        .set_media_retention_policy(media_policy_from(
            max_cache_size_bytes,
            max_file_size_bytes,
            last_access_expiry_days,
        ))
        .await?;
    media.clean().await?;
    Ok(())
}

async fn apply_policy_and_restore(
    sdk: &SdkClient,
    policy: MediaRetentionPolicy,
) -> Result<(), matrix_sdk::Error> {
    let media = sdk.media();
    let previous = media.media_retention_policy().await?;
    media.set_media_retention_policy(policy).await?;
    let cleaned = media.clean().await;
    let restored = media.set_media_retention_policy(previous).await;
    cleaned?;
    restored?;
    Ok(())
}

pub(crate) async fn wipe_media_cache(sdk: &SdkClient) -> Result<(), matrix_sdk::Error> {
    apply_policy_and_restore(
        sdk,
        MediaRetentionPolicy::empty().with_max_cache_size(Some(0)),
    )
    .await
}

pub(crate) async fn expire_media_cache(
    sdk: &SdkClient,
    days: u64,
) -> Result<(), matrix_sdk::Error> {
    apply_policy_and_restore(
        sdk,
        MediaRetentionPolicy::empty()
            .with_last_access_expiry(Some(Duration::from_secs(days.min(3650) * 86_400))),
    )
    .await
}

pub fn sanitize_filename(name: &str) -> String {
    let mut s = String::with_capacity(name.len());
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || "-_.".contains(ch) {
            s.push(ch);
        } else {
            s.push('_');
        }
    }
    s.trim_matches('_').to_string()
}

/// Cache path for a media download. The name is content-addressed: two
/// downloads that start in the same millisecond must not write to one file,
/// which a clock-derived name cannot guarantee.
pub fn download_cache_file(
    dir: &std::path::Path,
    identity: &str,
    hint: Option<&str>,
    fallback: &str,
) -> PathBuf {
    let hint = hint
        .map(sanitize_filename)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| fallback.to_string());
    let key = blake3::hash(identity.as_bytes()).to_hex().to_string();
    dir.join(format!("dl_{key}_{hint}"))
}

/// Writes through a sibling temp file so a crash mid-write cannot leave a
/// truncated file under the name the cache reuses.
pub fn write_cache_file(
    dir: &std::path::Path,
    out: &std::path::Path,
    data: &[u8],
) -> Result<(), FfiError> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!("write-{}-{seq}.part", now_ms()));
    std::fs::write(&tmp, data).ffi()?;
    if let Err(error) = std::fs::rename(&tmp, out) {
        // Windows refuses to rename over an existing file.
        if std::fs::remove_file(out).is_ok() && std::fs::rename(&tmp, out).is_ok() {
            return Ok(());
        }
        std::fs::remove_file(&tmp).ok();
        return Err(FfiError::Msg(format!("cache write failed: {error}")));
    }
    Ok(())
}

pub fn safe_call<F: FnOnce()>(f: F) {
    let _ = catch_unwind(AssertUnwindSafe(f));
}

/// Account id prefix the login screen probes homeservers under.
pub const PROBE_ACCOUNT_PREFIX: &str = "probe_";

pub const HOMESERVER_DISCOVERY_TIMEOUT: Duration = Duration::from_secs(20);

/// [`matrix_sdk::timeout::timeout`], re-exported for the wasm bridge.
pub use matrix_sdk::timeout::timeout;

pub fn request_config(is_probe: bool) -> RequestConfig {
    let config = RequestConfig::new().timeout(if is_probe {
        Duration::from_secs(10)
    } else {
        Duration::from_secs(30)
    });

    if is_probe {
        config.disable_retry()
    } else {
        config
    }
}

async fn build_client(
    builder: matrix_sdk::ClientBuilder,
    is_probe: bool,
) -> Result<SdkClient, FfiError> {
    let build = builder.build();

    if !is_probe {
        return build
            .await
            .map_err(|e| FfiError::Msg(format!("failed to build client: {e}")));
    }

    match timeout(build, HOMESERVER_DISCOVERY_TIMEOUT).await {
        Ok(result) => result.map_err(|e| FfiError::Msg(format!("failed to build client: {e}"))),
        Err(_) => Err(FfiError::Msg(format!(
            "homeserver lookup timed out after {}s",
            HOMESERVER_DISCOVERY_TIMEOUT.as_secs()
        ))),
    }
}

pub fn build_unstable_poll_content(
    def: &PollDefinition,
) -> Result<NewUnstablePollStartEventContent, FfiError> {
    let kind = match def.kind {
        PollKind::Disclosed => RumaPollKind::Disclosed,
        PollKind::Undisclosed => RumaPollKind::Undisclosed,
    };
    let answers: Vec<UnstablePollAnswer> = def
        .answers
        .iter()
        .enumerate()
        .map(|(i, text)| UnstablePollAnswer::new(format!("{i}"), text))
        .collect();
    let poll_answers = UnstablePollAnswers::try_from(answers).ffi()?;
    let mut block = UnstablePollStartContentBlock::new(&def.question, poll_answers);
    block.kind = kind;
    block.max_selections = UInt::try_from(def.max_selections as u64).unwrap_or(UInt::from(1u32));
    Ok(NewUnstablePollStartEventContent::new(block))
}

fn map_sender_profile(
    _sender_mxid: &ruma::UserId,
    details: &TimelineDetails<matrix_sdk_ui::timeline::Profile>,
) -> (Option<String>, Option<String>) {
    match details {
        TimelineDetails::Ready(p) => (
            p.display_name.clone(),
            p.avatar_url.as_ref().map(|u| u.to_string()),
        ),
        _ => {
            // No profile yet (Unavailable/Pending/Error)
            // Return None so Kotlin can fall back to localpart formatting if it wants
            (None, None)
        }
    }
}

fn extract_reactions(
    item: &EventTimelineItem,
    me: &str,
    user_limit: usize,
) -> Vec<ReactionSummary> {
    use matrix_sdk_ui::timeline::EventSendState;
    let mut reactions = Vec::new();
    for (key, senders) in item.reactions().iter() {
        let mut count = 0;
        let mut mine = false;
        let mut user_ids = Vec::new();
        for (sender, info) in senders.iter() {
            if matches!(info.send_state, Some(EventSendState::SendingFailed { .. })) {
                continue;
            }
            count += 1;
            mine |= sender.as_str() == me;
            if user_ids.len() < user_limit {
                user_ids.push(sender.to_string());
            }
        }
        if count == 0 {
            continue;
        }
        reactions.push(ReactionSummary {
            key: key.clone(),
            count,
            mine,
            user_ids,
        });
    }
    reactions
}

fn extract_sticker_info(sticker_event: &matrix_sdk_ui::timeline::Sticker) -> StickerInfo {
    let content = sticker_event.content();
    let info = &content.info;
    let (mxc_uri, encrypted) = match &content.source {
        matrix_sdk::ruma::events::sticker::StickerMediaSource::Plain(url) => {
            (url.to_string(), None)
        }
        matrix_sdk::ruma::events::sticker::StickerMediaSource::Encrypted(file) => {
            (file.url.to_string(), Some(enc_to_record(file)))
        }
        _ => (String::new(), None),
    };
    let (thumbnail_mxc_uri, thumbnail_encrypted) = match &info.thumbnail_source {
        Some(matrix_sdk::ruma::events::room::MediaSource::Plain(url)) => {
            (Some(url.to_string()), None)
        }
        Some(matrix_sdk::ruma::events::room::MediaSource::Encrypted(file)) => {
            (Some(file.url.to_string()), Some(enc_to_record(file)))
        }
        None => (None, None),
    };

    StickerInfo {
        mxc_uri,
        mime: info.mimetype.clone(),
        size_bytes: info.size.map(|value| value.try_into().unwrap_or(0)),
        width: info.width.map(|value| value.try_into().unwrap_or(0)),
        height: info.height.map(|value| value.try_into().unwrap_or(0)),
        thumbnail_mxc_uri,
        encrypted,
        thumbnail_encrypted,
        is_animated: info.is_animated,
        blurhash: info.blurhash.clone(),
    }
}

// MSC2530 leaves `body` holding the filename when no caption was typed, so a
// filename is not a caption. Mirrors AttachmentInfo.captionOr in Kotlin.
fn media_caption(info: Option<&AttachmentInfo>, body: &str) -> Option<String> {
    let text = body.trim();
    let name = info?.file_name.as_deref()?.trim();
    (!text.is_empty() && text != name).then(|| text.to_owned())
}

fn map_reply_preview(
    ev: &matrix_sdk_ui::timeline::EmbeddedEvent,
    me: &str,
) -> Option<ReplyPreview> {
    let content = &ev.content;
    match content {
        TimelineItemContent::MsgLike(ml) => match &ml.kind {
            MsgLikeKind::Message(msg) => {
                use matrix_sdk::ruma::events::room::message::MessageType;

                let attachment = extract_attachment(msg.msgtype(), msg.body());
                let is_voice = attachment
                    .as_ref()
                    .and_then(|info| info.is_voice)
                    .unwrap_or(false)
                    || matches!(msg.msgtype(), MessageType::Audio(content) if content.voice.is_some());
                let kind = match msg.msgtype() {
                    MessageType::Image(_) => ReplyPreviewKind::Image,
                    MessageType::Video(_) => ReplyPreviewKind::Video,
                    MessageType::Audio(_) if is_voice => ReplyPreviewKind::Voice,
                    MessageType::Audio(_) => ReplyPreviewKind::Audio,
                    MessageType::File(_) => ReplyPreviewKind::File,
                    MessageType::Location(_) => ReplyPreviewKind::Location,
                    _ => ReplyPreviewKind::Text,
                };
                let body = reply_body(msg.body(), ml.in_reply_to.is_some());
                let body = body.trim();
                let text = if is_voice {
                    Some("Voice message".to_owned())
                } else if matches!(kind, ReplyPreviewKind::Location) {
                    Some("Shared location".to_owned())
                } else if matches!(
                    kind,
                    ReplyPreviewKind::Image | ReplyPreviewKind::Video | ReplyPreviewKind::Audio
                ) {
                    // A filename only identifies a file attachment; for media it is
                    // just the caption-less body.
                    media_caption(attachment.as_ref(), body).or_else(|| {
                        Some(
                            match kind {
                                ReplyPreviewKind::Video => "Video",
                                ReplyPreviewKind::Audio => "Audio",
                                _ => "Image",
                            }
                            .to_owned(),
                        )
                    })
                } else if !body.is_empty() {
                    Some(body.to_owned())
                } else {
                    attachment
                        .as_ref()
                        .and_then(|info| {
                            info.file_name
                                .clone()
                                .filter(|name| !name.trim().is_empty())
                        })
                        .or_else(|| {
                            Some(
                                match kind {
                                    ReplyPreviewKind::Image => "Image",
                                    ReplyPreviewKind::Video => "Video",
                                    ReplyPreviewKind::Audio => "Audio",
                                    ReplyPreviewKind::File => "File",
                                    ReplyPreviewKind::Location => "Shared location",
                                    _ => "Message",
                                }
                                .to_owned(),
                            )
                        })
                };
                Some(ReplyPreview {
                    kind,
                    text,
                    attachment,
                    sticker: None,
                })
            }
            MsgLikeKind::Poll(poll) => Some(ReplyPreview {
                kind: ReplyPreviewKind::Poll,
                text: Some(map_poll_state(poll, me).question),
                attachment: None,
                sticker: None,
            }),
            MsgLikeKind::Sticker(sticker) => Some(ReplyPreview {
                kind: ReplyPreviewKind::Sticker,
                text: None,
                attachment: None,
                sticker: Some(extract_sticker_info(sticker)),
            }),
            MsgLikeKind::LiveLocation(_) => Some(ReplyPreview {
                kind: ReplyPreviewKind::LiveLocation,
                text: Some("Shared live location".to_owned()),
                attachment: None,
                sticker: None,
            }),
            MsgLikeKind::Redacted => Some(ReplyPreview {
                kind: ReplyPreviewKind::Redacted,
                text: Some("Message deleted".to_owned()),
                attachment: None,
                sticker: None,
            }),
            MsgLikeKind::UnableToDecrypt(_) => Some(ReplyPreview {
                kind: ReplyPreviewKind::Encrypted,
                text: Some("Unable to decrypt this message".to_owned()),
                attachment: None,
                sticker: None,
            }),
            MsgLikeKind::Other(_) => Some(ReplyPreview {
                kind: ReplyPreviewKind::Unsupported,
                text: Some("Unsupported event".to_owned()),
                attachment: None,
                sticker: None,
            }),
        },
        TimelineItemContent::CallInvite => Some(ReplyPreview {
            kind: ReplyPreviewKind::Call,
            text: Some("Call".to_owned()),
            attachment: None,
            sticker: None,
        }),
        TimelineItemContent::RtcNotification { call_intent, .. } => {
            let (kind, text) = match call_intent {
                Some(CallIntent::Video) => (ReplyPreviewKind::VideoCall, "Video call"),
                Some(CallIntent::Audio) => (ReplyPreviewKind::VoiceCall, "Voice call"),
                Some(_) | None => (ReplyPreviewKind::Call, "Call"),
            };
            Some(ReplyPreview {
                kind,
                text: Some(text.to_owned()),
                attachment: None,
                sticker: None,
            })
        }
        TimelineItemContent::MembershipChange(change) => Some(ReplyPreview {
            kind: ReplyPreviewKind::Unsupported,
            text: Some(format!("{} updated membership", change.user_id())),
            attachment: None,
            sticker: None,
        }),
        TimelineItemContent::ProfileChange(_) => Some(ReplyPreview {
            kind: ReplyPreviewKind::Unsupported,
            text: Some("Profile updated".to_owned()),
            attachment: None,
            sticker: None,
        }),
        TimelineItemContent::OtherState(state) => Some(ReplyPreview {
            kind: ReplyPreviewKind::Unsupported,
            text: Some(format!("State updated: {}", state.content().event_type())),
            attachment: None,
            sticker: None,
        }),
        _ => None,
    }
}

const UNSUPPORTED_EVENT_BODY: &str = "Unsupported event";

fn pending_send_state(state: Option<&EventSendState>) -> Option<SendState> {
    state.map(|state| match state {
        EventSendState::NotSentYet { .. } => SendState::Sending,
        EventSendState::SendingFailed { .. } => SendState::Failed,
        EventSendState::Sent { .. } => SendState::Sent,
    })
}

fn map_timeline_event(
    ev: &EventTimelineItem,
    room_id: &str,
    item_id: Option<&str>,
    me: &str,
) -> Option<MessageEvent> {
    let ts: u64 = ev.timestamp().0.into();

    let direct_event_id = ev.event_id().map(|e| e.to_string());

    let raw_json = ev.latest_json().and_then(|j| {
        let mut buf = String::new();
        let _ = serde_json::to_string(&*j).map(|s| buf = s);
        if buf.is_empty() { None } else { Some(buf) }
    });

    let edit_send_state = pending_send_state(ev.edit_send_state());
    let redaction_send_state = pending_send_state(ev.redaction_send_state());

    let sdk_send_state = ev.send_state();
    let (send_state, event_id_from_send_state) = match sdk_send_state {
        Some(EventSendState::NotSentYet { .. }) => (Some(SendState::Sending), None),
        Some(EventSendState::SendingFailed { .. }) => (Some(SendState::Failed), None),
        Some(EventSendState::Sent { event_id }) => {
            (Some(SendState::Sent), Some(event_id.to_string()))
        }
        None => {
            if direct_event_id.is_some() {
                (Some(SendState::Sent), None)
            } else {
                (Some(SendState::Sending), None)
            }
        }
    };

    let event_id = direct_event_id
        .clone()
        .or(event_id_from_send_state)
        .unwrap_or_default();

    let txn_id = ev.transaction_id().map(|t| t.to_string());

    let item_id_str = item_id
        .map(|s| s.to_string())
        .unwrap_or_else(|| match ev.identifier() {
            TimelineEventItemId::EventId(e) => e.to_string(),
            TimelineEventItemId::TransactionId(t) => t.to_string(),
        });

    let mut reply_to_event_id: Option<String> = None;
    let mut reply_to_sender: Option<String> = None;
    let mut reply_to_body: Option<String> = None;
    let mut reply_preview: Option<ReplyPreview> = None;
    let mut attachment: Option<AttachmentInfo> = None;
    let mut sticker: Option<StickerInfo> = None;
    let thread_root_event_id = ev.content().thread_root().map(|id| id.to_string());
    let body: String;
    let mut formatted_body: Option<String> = None;
    let mut is_edited = false;
    let mut poll_data: Option<PollData> = None;
    let mut reply_to_sender_display_name: Option<String> = None;
    let mut event_type = EventType::Message;
    let content = ev.content();
    let is_redacted = content.is_redacted();
    let mut state_event_type: Option<String> = None;
    let mut call_type: Option<String> = None;
    let mut call_declined = false;
    let mut call_expires_at_ms: Option<u64> = None;
    let mut call_is_ring = false;
    let mut live_location: Option<LiveLocationEvent> = None;
    let mut mentioned_user_ids: Vec<String> = Vec::new();
    let mut mentions_room = false;

    #[allow(unreachable_patterns)]
    match content {
        TimelineItemContent::MsgLike(ml) => {
            if let Some(details) = &ml.in_reply_to {
                reply_to_event_id = Some(details.event_id.to_string());
                if let TimelineDetails::Ready(embed) = &details.event {
                    reply_to_sender = Some(embed.sender.to_string());

                    let (dn, _av) = map_sender_profile(&embed.sender, &embed.sender_profile);
                    reply_to_sender_display_name = dn;

                    reply_preview = map_reply_preview(embed, me);
                    reply_to_body = reply_preview
                        .as_ref()
                        .and_then(|preview| preview.text.clone());
                }
            }

            match &ml.kind {
                MsgLikeKind::Message(msg) => {
                    if is_verification_request(msg.msgtype()) {
                        return None;
                    }
                    if let Some(mentions) = msg.mentions() {
                        mentioned_user_ids =
                            mentions.user_ids.iter().map(|id| id.to_string()).collect();
                        mentions_room = mentions.room;
                    }
                    attachment = extract_attachment(msg.msgtype(), msg.body());
                    is_edited = msg.is_edited();
                    let raw = msg.body();
                    body = reply_body(raw, reply_to_event_id.is_some());

                    use matrix_sdk::ruma::events::room::message::MessageType;
                    match msg.msgtype() {
                        MessageType::Text(c) => {
                            formatted_body = c.formatted.as_ref().map(|f| f.body.clone());
                        }
                        MessageType::Notice(c) => {
                            formatted_body = c.formatted.as_ref().map(|f| f.body.clone());
                        }
                        MessageType::Emote(c) => {
                            event_type = EventType::Emote;
                            formatted_body = c.formatted.as_ref().map(|f| f.body.clone());
                        }
                        MessageType::Image(c) => {
                            formatted_body = c.formatted_caption().map(|f| f.body.clone());
                        }
                        MessageType::Video(c) => {
                            formatted_body = c.formatted_caption().map(|f| f.body.clone());
                        }
                        MessageType::File(c) => {
                            formatted_body = c.formatted_caption().map(|f| f.body.clone());
                        }
                        MessageType::Audio(c) => {
                            formatted_body = c.formatted_caption().map(|f| f.body.clone());
                        }
                        MessageType::Location(loc) => {
                            event_type = EventType::Location;
                            live_location = Some(LiveLocationEvent {
                                user_id: ev.sender().to_string(),
                                geo_uri: loc.geo_uri.clone(),
                                ts_ms: 0,
                                is_live: false,
                                beacon_info_event_id: String::new(),
                            });
                        }
                        _ => {}
                    }
                    if reply_to_event_id.is_some() {
                        formatted_body =
                            formatted_body.map(|html| strip_reply_fallback_html(&html));
                    }
                }
                MsgLikeKind::Poll(poll_state) => {
                    let data = map_poll_state(poll_state, me);
                    body = data.question.clone();
                    poll_data = Some(data);
                    event_type = EventType::Poll;
                }
                MsgLikeKind::Sticker(sticker_event) => {
                    let content = sticker_event.content();
                    body = match content.body.trim() {
                        "" => "Sent a sticker".to_owned(),
                        alt => alt.to_owned(),
                    };
                    event_type = EventType::Sticker;
                    sticker = Some(extract_sticker(content));
                }
                MsgLikeKind::LiveLocation(ll_state) => {
                    event_type = EventType::LiveLocation;
                    let beacon_info_event_id = direct_event_id.clone().unwrap_or_default();
                    if let Some(beacon) = ll_state.latest_location() {
                        live_location = Some(LiveLocationEvent {
                            user_id: ev.sender().to_string(),
                            geo_uri: beacon.geo_uri().to_owned(),
                            ts_ms: beacon.ts().0.into(),
                            is_live: ll_state.is_live(),
                            beacon_info_event_id,
                        });
                        body = format!("{} shared live location", ev.sender());
                    } else {
                        live_location = Some(LiveLocationEvent {
                            user_id: ev.sender().to_string(),
                            geo_uri: String::new(),
                            ts_ms: 0,
                            is_live: ll_state.is_live(),
                            beacon_info_event_id,
                        });
                        body = format!("{} started sharing live location", ev.sender());
                    }
                }
                _ => {
                    body = render_msg_like(ev, ml);
                }
            }
        }
        TimelineItemContent::MembershipChange(_) => {
            body = render_timeline_text(ev, me);
            event_type = EventType::MembershipChange;
        }
        TimelineItemContent::ProfileChange(_) => {
            body = render_timeline_text(ev, me);
            event_type = EventType::ProfileChange;
        }
        TimelineItemContent::OtherState(state) => {
            body = render_timeline_text(ev, me);
            event_type = map_other_state_type(state);
            state_event_type = Some(state.content().event_type().to_string());
        }
        TimelineItemContent::CallInvite => {
            body = "Call".to_owned();
            event_type = EventType::CallInvite;
            call_is_ring = true;
        }
        TimelineItemContent::RtcNotification {
            call_intent,
            declined_by,
            ..
        } => {
            call_type = match call_intent {
                Some(CallIntent::Video) => Some("video".to_owned()),
                Some(CallIntent::Audio) => Some("audio".to_owned()),
                Some(_) | None => None,
            };
            call_declined = !declined_by.is_empty();
            let (ring, expires) = rtc_ring_and_expiry(&raw_json, ts);
            call_is_ring = ring;
            call_expires_at_ms = expires;
            body = match call_intent {
                Some(CallIntent::Video) => "Video Call started".to_string(),
                Some(CallIntent::Audio) => "Audio Call started".to_string(),
                Some(_) | None => "Call started".to_string(),
            };
            event_type = EventType::CallNotification;
        }
        TimelineItemContent::FailedToParseMessageLike { .. }
        | TimelineItemContent::FailedToParseState { .. } => {
            body = UNSUPPORTED_EVENT_BODY.to_owned();
            event_type = EventType::Unsupported;
        }
        _ => {
            body = render_timeline_text(ev, me);
        }
    }

    // `m.sticker` and attachments routinely carry an empty `body` (it is only
    // alt text), yet the media is the whole message. Dropping the event here
    // also shortens the mapped list, since callers `filter_map` over it.
    if body.trim().is_empty() && sticker.is_none() && attachment.is_none() && poll_data.is_none() {
        return None;
    }

    let (sender_display_name, sender_avatar_url) =
        map_sender_profile(ev.sender(), ev.sender_profile());

    let reactions = extract_reactions(ev, me, 3);

    let shield = map_shield(ev);
    let send_failure = match send_state {
        Some(SendState::Failed) => Some(map_send_failure(ev)),
        _ => None,
    };
    let utd = map_utd(ev);
    let read_receipts = ev
        .read_receipts()
        .iter()
        .filter(|(user_id, _)| user_id.as_str() != me)
        .map(|(user_id, receipt)| ReadReceiptUser {
            user_id: user_id.to_string(),
            ts_ms: receipt.ts.map(|t| t.0.into()),
        })
        .collect();

    Some(MessageEvent {
        item_id: item_id_str,
        event_id,
        room_id: room_id.to_string(),
        sender: ev.sender().to_string(),
        sender_display_name,
        sender_avatar_url,
        body,
        formatted_body,
        mentioned_user_ids,
        mentions_room,
        timestamp_ms: ts,
        send_state,
        edit_send_state,
        redaction_send_state,
        txn_id,
        reply_to_event_id,
        reply_to_sender,
        reply_to_sender_display_name,
        reply_to_body,
        reply_preview,
        attachment,
        sticker,
        thread_root_event_id,
        thread_reply_count: ev
            .content()
            .thread_summary()
            .map(|summary| summary.num_replies),
        is_edited,
        poll_data,
        reactions,
        event_type,
        is_redacted,
        state_event_type,
        call_type,
        call_declined,
        call_expires_at_ms,
        call_is_ring,
        delay_id: raw_json.as_deref().and_then(delay_id_of),
        live_location,
        raw_json,
        shield,
        send_failure,
        utd,
        read_receipts,
    })
}

fn rtc_ring_and_expiry(raw_json: &Option<String>, ts: u64) -> (bool, Option<u64>) {
    let Some(raw) = raw_json else {
        return (false, None);
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(raw) else {
        return (false, None);
    };
    let Some(content) = value.pointer("/content") else {
        return (false, None);
    };
    let ring = content.get("notification_type").and_then(|t| t.as_str()) == Some("ring");
    let expires_at_ms = (|| {
        let lifetime = content.get("lifetime")?.as_u64()?;
        let sender_ts = content
            .get("sender_ts")
            .and_then(|v| v.as_u64())
            .unwrap_or(ts);
        let start = if sender_ts.abs_diff(ts) > 20_000 {
            ts
        } else {
            sender_ts
        };
        Some(start.saturating_add(lifetime))
    })();
    (ring, expires_at_ms)
}

fn delay_id_of(raw: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(raw).ok()?;
    value
        .pointer("/unsigned/org.matrix.msc4140.delay_id")
        .or_else(|| value.pointer("/unsigned/delay_id"))
        .and_then(|value| value.as_str())
        .map(ToOwned::to_owned)
}

fn map_shield(ev: &EventTimelineItem) -> Option<MessageShield> {
    use matrix_sdk_ui::timeline::TimelineEventShieldState;
    match ev.get_shield(true) {
        TimelineEventShieldState::None => None,
        TimelineEventShieldState::Red { code } => Some(MessageShield {
            level: ShieldLevel::Red,
            code: map_shield_code(code),
        }),
        TimelineEventShieldState::Grey { code } => Some(MessageShield {
            level: ShieldLevel::Grey,
            code: map_shield_code(code),
        }),
    }
}

fn map_shield_code(code: matrix_sdk_ui::timeline::TimelineEventShieldStateCode) -> ShieldCode {
    use matrix_sdk_ui::timeline::TimelineEventShieldStateCode as C;
    match code {
        C::AuthenticityNotGuaranteed => ShieldCode::AuthenticityNotGuaranteed,
        C::UnknownDevice => ShieldCode::UnknownDevice,
        C::UnsignedDevice => ShieldCode::UnsignedDevice,
        C::UnverifiedIdentity => ShieldCode::UnverifiedIdentity,
        C::VerificationViolation => ShieldCode::VerificationViolation,
        C::MismatchedSender => ShieldCode::MismatchedSender,
        C::SentInClear => ShieldCode::SentInClear,
    }
}

fn map_send_failure(ev: &EventTimelineItem) -> SendFailureReason {
    let Some(EventSendState::SendingFailed { error, .. }) = ev.send_state() else {
        return SendFailureReason::Unknown;
    };
    let text = error.to_string();
    let lower = text.to_ascii_lowercase();
    if lower.contains("too large") || lower.contains("m_too_large") {
        SendFailureReason::TooLarge
    } else if lower.contains("unknown device") {
        SendFailureReason::UnknownDevice
    } else if lower.contains("unverified") || lower.contains("not verified") {
        SendFailureReason::UnverifiedDevice
    } else if lower.contains("mismatch") || lower.contains("identity") {
        SendFailureReason::UserIdentityMismatch
    } else {
        SendFailureReason::Unknown
    }
}

fn map_utd(ev: &EventTimelineItem) -> Option<UtdInfo> {
    if !ev.content().is_unable_to_decrypt() {
        return None;
    }
    let raw = ev.latest_json()?;
    let parsed: serde_json::Value = serde_json::from_str(raw.json().get()).ok()?;
    let algorithm = parsed
        .get("content")
        .and_then(|c| c.get("algorithm"))
        .and_then(|a| a.as_str())
        .unwrap_or_default()
        .to_owned();
    Some(UtdInfo {
        algorithm_known: !algorithm.is_empty(),
        is_megolm: algorithm == "m.megolm.v1.aes-sha2",
    })
}

fn extract_sticker(
    content: &matrix_sdk::ruma::events::sticker::StickerEventContent,
) -> StickerInfo {
    use matrix_sdk::ruma::events::{room::MediaSource, sticker::StickerMediaSource};

    fn enc(source: &matrix_sdk::ruma::events::room::EncryptedFile) -> EncFile {
        enc_to_record(source)
    }

    let (mxc_uri, encrypted) = match &content.source {
        StickerMediaSource::Plain(url) => (url.to_string(), None),
        StickerMediaSource::Encrypted(file) => (file.url.to_string(), Some(enc(file))),
        _ => (String::new(), None),
    };

    let (thumbnail_mxc_uri, thumbnail_encrypted) = match &content.info.thumbnail_source {
        Some(MediaSource::Plain(url)) => (Some(url.to_string()), None),
        Some(MediaSource::Encrypted(file)) => (Some(file.url.to_string()), Some(enc(file))),
        None => (None, None),
    };

    StickerInfo {
        mxc_uri,
        mime: content.info.mimetype.clone(),
        size_bytes: content.info.size.map(|v| v.try_into().unwrap_or(0)),
        width: content.info.width.map(|v| v.try_into().unwrap_or(0)),
        height: content.info.height.map(|v| v.try_into().unwrap_or(0)),
        thumbnail_mxc_uri,
        encrypted,
        thumbnail_encrypted,
        is_animated: content.info.is_animated,
        blurhash: content.info.blurhash.clone(),
    }
}

fn attachment_name_from_body(body: &str) -> Option<String> {
    let text = body.trim();
    if text.is_empty()
        || text.len() > 255
        || text
            .chars()
            .any(|c| matches!(c, '\n' | '\r' | '/' | '\\' | '\u{1f}'))
    {
        return None;
    }
    if matches!(
        text.to_ascii_lowercase().as_str(),
        "image" | "video" | "audio" | "file" | "voice message"
    ) {
        return None;
    }
    let name = std::path::Path::new(text).file_name()?.to_str()?;
    let (_, ext) = name.rsplit_once('.')?;
    if ext.is_empty() || ext.len() > 10 || !ext.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    Some(name.to_owned())
}

fn extract_attachment(
    msgtype: &matrix_sdk::ruma::events::room::message::MessageType,
    body: &str,
) -> Option<AttachmentInfo> {
    use matrix_sdk::ruma::events::room::{MediaSource, message::MessageType as MT};

    // Helper: split a MediaSource into MXC URI and optional EncFile
    fn split_source(source: &MediaSource) -> (String, Option<EncFile>) {
        match source {
            MediaSource::Plain(url) => (url.to_string(), None),
            MediaSource::Encrypted(file) => {
                let url = file.url.to_string();
                let enc = enc_to_record(file.as_ref());
                (url, Some(enc))
            }
        }
    }

    // Helper: same, but for Option<&MediaSource> (used for thumbnails)
    fn split_opt_source(source: Option<&MediaSource>) -> (Option<String>, Option<EncFile>) {
        match source {
            Some(MediaSource::Plain(url)) => (Some(url.to_string()), None),
            Some(MediaSource::Encrypted(file)) => {
                let url = file.url.to_string();
                let enc = enc_to_record(file.as_ref());
                (Some(url), Some(enc))
            }
            None => (None, None),
        }
    }

    match msgtype {
        MT::Image(c) => {
            // main image source
            let (mxc_uri, encrypted) = split_source(&c.source);
            let file_name = c
                .filename
                .clone()
                .or_else(|| attachment_name_from_body(body));

            // metadata + thumbnail
            let (w, h, size, mime, thumb_mxc, thumb_enc, blurhash) = c
                .info
                .as_ref()
                .map(|info| {
                    let (thumb_mxc, thumb_enc) = split_opt_source(info.thumbnail_source.as_ref());
                    (
                        info.width.map(|v| u32::try_from(v).unwrap_or(0)),
                        info.height.map(|v| u32::try_from(v).unwrap_or(0)),
                        info.size.map(u64::from),
                        info.mimetype.clone(),
                        thumb_mxc,
                        thumb_enc,
                        info.blurhash.clone(),
                    )
                })
                .unwrap_or((None, None, None, None, None, None, None));

            Some(AttachmentInfo {
                kind: AttachmentKind::Image,
                mxc_uri,
                file_name,
                mime,
                size_bytes: size,
                width: w,
                height: h,
                duration_ms: None,
                thumbnail_mxc_uri: thumb_mxc,
                encrypted,
                thumbnail_encrypted: thumb_enc,
                waveform: None,
                is_voice: None,
                blurhash,
            })
        }

        MT::Video(c) => {
            let (mxc_uri, encrypted) = split_source(&c.source);
            let file_name = c
                .filename
                .clone()
                .or_else(|| attachment_name_from_body(body));

            let (w, h, size, mime, dur, thumb_mxc, thumb_enc, blurhash) = c
                .info
                .as_ref()
                .map(|info| {
                    let (thumb_mxc, thumb_enc) = split_opt_source(info.thumbnail_source.as_ref());
                    (
                        info.width.map(|v| u32::try_from(v).unwrap_or(0)),
                        info.height.map(|v| u32::try_from(v).unwrap_or(0)),
                        info.size.map(u64::from),
                        info.mimetype.clone(),
                        info.duration.map(|d| d.as_millis() as u64),
                        thumb_mxc,
                        thumb_enc,
                        info.blurhash.clone(),
                    )
                })
                .unwrap_or((None, None, None, None, None, None, None, None));
            let (thumb_mxc, thumb_enc) = if thumb_mxc.is_some() {
                (thumb_mxc, thumb_enc)
            } else {
                (Some(mxc_uri.clone()), encrypted.clone())
            };

            Some(AttachmentInfo {
                kind: AttachmentKind::Video,
                mxc_uri: mxc_uri.clone(),
                file_name,
                mime,
                size_bytes: size,
                width: w,
                height: h,
                duration_ms: dur,
                thumbnail_mxc_uri: thumb_mxc.or_else(|| Some(mxc_uri.clone())),
                encrypted,
                thumbnail_encrypted: thumb_enc,
                waveform: None,
                is_voice: None,
                blurhash,
            })
        }

        MT::File(c) => {
            let (mxc_uri, encrypted) = split_source(&c.source);
            let file_name = c
                .filename
                .clone()
                .or_else(|| attachment_name_from_body(body));

            let (size, mime, thumb_mxc, thumb_enc) = c
                .info
                .as_ref()
                .map(|info| {
                    let (thumb_mxc, thumb_enc) = split_opt_source(info.thumbnail_source.as_ref());
                    (
                        info.size.map(u64::from),
                        info.mimetype.clone(),
                        thumb_mxc,
                        thumb_enc,
                    )
                })
                .unwrap_or((None, None, None, None));

            Some(AttachmentInfo {
                kind: AttachmentKind::File,
                mxc_uri,
                file_name,
                mime,
                size_bytes: size,
                width: None,
                height: None,
                duration_ms: None,
                thumbnail_mxc_uri: thumb_mxc,
                encrypted,
                thumbnail_encrypted: thumb_enc,
                waveform: None,
                is_voice: None,
                blurhash: None,
            })
        }

        MT::Audio(c) => {
            let (mxc_uri, encrypted) = split_source(&c.source);
            let file_name = c
                .filename
                .clone()
                .or_else(|| attachment_name_from_body(body));

            let (size, mime, dur) = c
                .info
                .as_ref()
                .map(|info| {
                    (
                        info.size.map(u64::from),
                        info.mimetype.clone(),
                        info.duration.map(|d| d.as_millis() as u64),
                    )
                })
                .unwrap_or((None, None, None));

            let (waveform, is_voice) = match c.audio.as_ref() {
                Some(details) => (
                    {
                        let w: Vec<f32> = details
                            .waveform
                            .iter()
                            .map(|a| u32::try_from(a.get()).unwrap_or(0).min(1024) as f32 / 1024.0)
                            .collect();
                        if w.is_empty() { None } else { Some(w) }
                    },
                    Some(c.voice.is_some()),
                ),
                None => (None, if c.voice.is_some() { Some(true) } else { None }),
            };
            let dur = dur.or_else(|| {
                c.audio
                    .as_ref()
                    .map(|details| details.duration.as_millis() as u64)
            });

            Some(AttachmentInfo {
                kind: AttachmentKind::Audio,
                mxc_uri,
                file_name,
                mime,
                size_bytes: size,
                width: None,
                height: None,
                duration_ms: dur,
                thumbnail_mxc_uri: None,
                encrypted,
                thumbnail_encrypted: None,
                waveform,
                is_voice,
                blurhash: None,
            })
        }

        _ => None,
    }
}

fn enc_to_record(ef: &EncryptedFile) -> EncFile {
    EncFile {
        url: ef.url.to_string(),
        json: serde_json::to_string(ef).unwrap_or_default(),
    }
}

async fn map_event_id_via_timeline(
    mgr: &TimelineManager,
    client: &SdkClient,
    rid: &ruma::OwnedRoomId,
    eid: &ruma::OwnedEventId,
) -> Option<MessageEvent> {
    let tl = mgr.timeline_for(rid).await?;
    let _ = tl.fetch_details_for_event(eid.as_ref()).await;

    let item = tl.item_by_event_id(eid).await?;
    let item_id = match item.identifier() {
        TimelineEventItemId::EventId(id) => id.to_string(),
        TimelineEventItemId::TransactionId(id) => id.to_string(),
    };
    let me = client.user_id().map(|u| u.to_string()).unwrap_or_default();
    map_timeline_event(&item, rid.as_str(), Some(&item_id), &me)
}

fn mentions_me_from_raw(
    raw: &matrix_sdk::ruma::serde::Raw<matrix_sdk::ruma::events::AnySyncTimelineEvent>,
    me: &str,
) -> bool {
    if me.is_empty() {
        return false;
    }
    let Ok(value) = raw.deserialize_as::<serde_json::Value>() else {
        return false;
    };
    let mentions = &value["content"]["m.mentions"];
    if mentions["room"].as_bool() == Some(true) {
        return true;
    }
    mentions["user_ids"]
        .as_array()
        .is_some_and(|ids| ids.iter().any(|id| id.as_str() == Some(me)))
}

fn search_hit_from_event(
    ev: &matrix_sdk_base::deserialized_responses::TimelineEvent,
    room_id: &str,
    me: &str,
) -> Option<SearchHit> {
    let event: AnySyncTimelineEvent = ev.raw().deserialize().ok()?;
    let body = match event {
        AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::RoomMessage(message)) => {
            let content = &message.as_original()?.content;
            let body = room_message_search_body(&content.msgtype)?;
            Some(reply_body(&body, is_reply_content(content)))
        }
        AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::Sticker(sticker)) => {
            let body = sticker.as_original()?.content.body.trim().to_owned();
            (!body.is_empty()).then_some(body)
        }
        _ => None,
    }?;
    let timestamp_ms: u64 = ev.timestamp().map(|ts| ts.0.into()).unwrap_or(0);
    Some(SearchHit {
        room_id: room_id.to_owned(),
        event_id: ev.event_id().map(|id| id.to_string()).unwrap_or_default(),
        sender: ev.sender().map(|user| user.to_string()).unwrap_or_default(),
        body,
        timestamp_ms,
        mentions_me: mentions_me_from_raw(ev.raw(), me),
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum MediaKind {
    Image,
    Video,
    Audio,
    File,
    Other,
}

impl MediaKind {
    pub fn as_str(self) -> &'static str {
        match self {
            MediaKind::Image => "image",
            MediaKind::Video => "video",
            MediaKind::Audio => "audio",
            MediaKind::File => "file",
            MediaKind::Other => "other",
        }
    }

    pub fn from_str(value: &str) -> Option<Self> {
        match value {
            "image" => Some(MediaKind::Image),
            "video" => Some(MediaKind::Video),
            "audio" => Some(MediaKind::Audio),
            "file" => Some(MediaKind::File),
            "other" => Some(MediaKind::Other),
            _ => None,
        }
    }
}

pub struct RoomMedia {
    pub(crate) messages: u64,
    pub(crate) files: u64,
    pub(crate) uris: Vec<(String, MediaKind)>,
}

pub struct MediaItemSource {
    uri: String,
    thumbnail_uri: Option<String>,
    kind: MediaKind,
    body: String,
    room_id: OwnedRoomId,
    timestamp_ms: u64,
}

pub(crate) async fn collect_room_media(
    store: &DynEventCacheStore,
    room_id: &RoomId,
) -> Result<RoomMedia, FfiError> {
    let mut media = RoomMedia {
        messages: 0,
        files: 0,
        uris: Vec::new(),
    };

    for (event_type, is_message) in [("m.room.message", true), ("m.sticker", false)] {
        let events = store
            .get_room_events(room_id, Some(event_type), None)
            .await
            .ffi()?;
        for event in &events {
            if is_message {
                media.messages += 1;
            }
            if let Some((kind, uris)) = media_of(event) {
                media.files += 1;
                media.uris.extend(uris.into_iter().map(|uri| (uri, kind)));
            }
        }
    }

    Ok(media)
}

pub(crate) async fn collect_media_items(
    sdk: &SdkClient,
    room_id: Option<&RoomId>,
    kind_filter: Option<MediaKind>,
) -> Result<Vec<MediaItem>, FfiError> {
    let room_ids: Vec<OwnedRoomId> = match room_id {
        Some(room_id) => vec![room_id.to_owned()],
        None => sdk
            .rooms()
            .into_iter()
            .map(|room| room.room_id().to_owned())
            .collect(),
    };

    let mut sources = Vec::new();
    {
        let Ok(state) = sdk.event_cache_store().lock().await else {
            return Ok(Vec::new());
        };
        let store = match state {
            EventCacheStoreLockState::Clean(store) | EventCacheStoreLockState::Dirty(store) => {
                store
            }
        };

        for room_id in &room_ids {
            for event_type in ["m.room.message", "m.sticker"] {
                let events = store
                    .get_room_events(room_id, Some(event_type), None)
                    .await
                    .ffi()?;
                for event in &events {
                    let Some(item) = media_item_of(event, room_id) else {
                        continue;
                    };
                    if kind_filter.map_or(true, |kind| kind == item.kind) {
                        sources.push(item);
                    }
                }
            }
        }
    }

    let mut seen = std::collections::HashSet::new();
    sources.retain(|item| seen.insert(item.uri.clone()));

    let uris =
        media_store_uris(sources.iter().flat_map(|item| {
            std::iter::once(item.uri.as_str()).chain(item.thumbnail_uri.as_deref())
        }));
    let sizes_result = media_sizes_of(sdk, &uris).await;
    let sized = sizes_result.is_some();
    let sizes: HashMap<String, u64> = sizes_result
        .unwrap_or_default()
        .into_iter()
        .map(|(uri, size)| (uri.to_string(), size))
        .collect();

    let mut items: Vec<MediaItem> = sources
        .into_iter()
        .map(|item| {
            let main = sizes.get(&item.uri).copied().unwrap_or(0);
            let thumbnail = item
                .thumbnail_uri
                .as_deref()
                .filter(|thumbnail| *thumbnail != item.uri.as_str())
                .and_then(|thumbnail| sizes.get(thumbnail).copied())
                .unwrap_or(0);
            MediaItem {
                uri: item.uri,
                thumbnail_uri: item.thumbnail_uri,
                kind: item.kind.as_str().to_owned(),
                size: main + thumbnail,
                body: item.body,
                room_id: item.room_id.to_string(),
                timestamp_ms: item.timestamp_ms,
            }
        })
        .filter(|item| !sized || item.size > 0)
        .collect();

    items.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.body.cmp(&b.body)));
    Ok(items)
}

pub(crate) async fn clear_media_uris(sdk: &SdkClient, uris: &[String]) -> Result<(), FfiError> {
    let uris = media_store_uris(uris.iter().map(String::as_str));
    let media = sdk.media();
    for uri in &uris {
        media.remove_media_content_for_uri(uri).await.ffi()?;
    }
    Ok(())
}

fn media_item_uris(item: &MediaItem) -> Vec<String> {
    let mut uris = vec![item.uri.clone()];
    if let Some(thumbnail_uri) = &item.thumbnail_uri {
        if thumbnail_uri != &item.uri {
            uris.push(thumbnail_uri.clone());
        }
    }
    uris
}

pub(crate) async fn clear_media_type_for(sdk: &SdkClient, kind: MediaKind) -> Result<(), FfiError> {
    let items = collect_media_items(sdk, None, Some(kind)).await?;
    let uris: Vec<String> = items.iter().flat_map(media_item_uris).collect();
    clear_media_uris(sdk, &uris).await
}

pub(crate) async fn clear_media_above_size_for(
    sdk: &SdkClient,
    min_size: u64,
) -> Result<(), FfiError> {
    let items = collect_media_items(sdk, None, None).await?;
    let uris: Vec<String> = items
        .iter()
        .filter(|item| item.size > min_size)
        .flat_map(media_item_uris)
        .collect();
    clear_media_uris(sdk, &uris).await
}

pub fn media_store_uris<'a>(uris: impl IntoIterator<Item = &'a str>) -> Vec<OwnedMxcUri> {
    let mut uris: Vec<&str> = uris.into_iter().collect();
    uris.sort_unstable();
    uris.dedup();
    uris.into_iter()
        .filter_map(|uri| OwnedMxcUri::try_from(uri).ok())
        .collect()
}

pub(crate) async fn media_sizes_of(
    sdk: &SdkClient,
    uris: &[OwnedMxcUri],
) -> Option<Vec<(OwnedMxcUri, u64)>> {
    if uris.is_empty() {
        return Some(Vec::new());
    }

    match sdk.media_store().lock().await {
        Ok(store) => Some(
            store
                .media_sizes(uris)
                .await
                .unwrap_or_default()
                .into_iter()
                .collect(),
        ),
        Err(_) => None,
    }
}

fn media_of(
    ev: &matrix_sdk_base::deserialized_responses::TimelineEvent,
) -> Option<(MediaKind, Vec<String>)> {
    use matrix_sdk::ruma::events::{room::MediaSource, sticker::StickerMediaSource};

    let event: AnySyncTimelineEvent = ev.raw().deserialize().ok()?;
    match event {
        AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::RoomMessage(message)) => {
            let msgtype = &message.as_original()?.content.msgtype;
            let kind = match msgtype {
                matrix_sdk::ruma::events::room::message::MessageType::Image(_) => MediaKind::Image,
                matrix_sdk::ruma::events::room::message::MessageType::Video(_) => MediaKind::Video,
                matrix_sdk::ruma::events::room::message::MessageType::Audio(_) => MediaKind::Audio,
                matrix_sdk::ruma::events::room::message::MessageType::File(_) => MediaKind::File,
                _ => MediaKind::Other,
            };
            let attachment = extract_attachment(msgtype, &message.as_original()?.content.body)?;
            let mut uris = vec![attachment.mxc_uri];
            uris.extend(attachment.thumbnail_mxc_uri);
            Some((kind, uris))
        }
        AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::Sticker(sticker)) => {
            let content = &sticker.as_original()?.content;
            let mut uris = vec![match &content.source {
                StickerMediaSource::Plain(url) => url.to_string(),
                StickerMediaSource::Encrypted(file) => file.url.to_string(),
                _ => return None,
            }];
            uris.extend(
                content
                    .info
                    .thumbnail_source
                    .as_ref()
                    .map(|source| match source {
                        MediaSource::Plain(url) => url.to_string(),
                        MediaSource::Encrypted(file) => file.url.to_string(),
                    }),
            );
            Some((MediaKind::Image, uris))
        }
        _ => None,
    }
}

fn media_item_of(
    ev: &matrix_sdk_base::deserialized_responses::TimelineEvent,
    room_id: &RoomId,
) -> Option<MediaItemSource> {
    use matrix_sdk::media::MediaEventContent;
    use matrix_sdk::ruma::events::room::message::MessageType;

    fn source_uri(source: MediaSource) -> String {
        match source {
            MediaSource::Plain(uri) => uri.to_string(),
            MediaSource::Encrypted(file) => file.url.to_string(),
        }
    }

    fn media_sources(content: &dyn MediaEventContent) -> Option<(String, Option<String>)> {
        let source = content.source();
        let thumbnail = content.thumbnail_source();
        match (source, thumbnail) {
            (Some(source), thumbnail) => {
                let uri = source_uri(source);
                let thumbnail_uri = thumbnail
                    .map(source_uri)
                    .filter(|thumbnail| *thumbnail != uri.as_str());
                Some((uri, thumbnail_uri))
            }
            (None, Some(thumbnail)) => Some((source_uri(thumbnail), None)),
            (None, None) => None,
        }
    }

    let event: AnySyncTimelineEvent = ev.raw().deserialize().ok()?;
    let (kind, body, (uri, thumbnail_uri)) = match event {
        AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::RoomMessage(message)) => {
            let content = &message.as_original()?.content;
            let (kind, body, content): (MediaKind, String, &dyn MediaEventContent) = match &content
                .msgtype
            {
                MessageType::Image(content) => (
                    MediaKind::Image,
                    content
                        .filename
                        .clone()
                        .unwrap_or_else(|| content.body.clone()),
                    content,
                ),
                MessageType::Video(content) => (
                    MediaKind::Video,
                    content
                        .filename
                        .clone()
                        .unwrap_or_else(|| content.body.clone()),
                    content,
                ),
                MessageType::Audio(content) => (
                    MediaKind::Audio,
                    content
                        .filename
                        .clone()
                        .unwrap_or_else(|| content.body.clone()),
                    content,
                ),
                MessageType::File(content) => (
                    MediaKind::File,
                    content
                        .filename
                        .clone()
                        .unwrap_or_else(|| content.body.clone()),
                    content,
                ),
                MessageType::Location(content) => (MediaKind::Other, content.body.clone(), content),
                _ => return None,
            };
            (kind, body, media_sources(content)?)
        }
        AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::Sticker(sticker)) => {
            let content = &sticker.as_original()?.content;
            (
                MediaKind::Image,
                content.body.clone(),
                media_sources(content)?,
            )
        }
        _ => return None,
    };

    Some(MediaItemSource {
        uri,
        thumbnail_uri,
        kind,
        body,
        room_id: room_id.to_owned(),
        timestamp_ms: ev.timestamp().map(|ts| ts.0.into()).unwrap_or(0),
    })
}

fn room_message_search_body(
    msgtype: &matrix_sdk::ruma::events::room::message::MessageType,
) -> Option<String> {
    use matrix_sdk::ruma::events::room::message::MessageType;

    let body = match msgtype {
        MessageType::Text(content) => content.body.clone(),
        MessageType::Emote(content) => content.body.clone(),
        MessageType::Notice(content) => content.body.clone(),
        MessageType::ServerNotice(content) => content.body.clone(),
        MessageType::Location(content) => content.body.clone(),
        MessageType::Image(content) => media_search_label(content.filename(), content.caption()),
        MessageType::Video(content) => media_search_label(content.filename(), content.caption()),
        MessageType::Audio(content) => media_search_label(content.filename(), content.caption()),
        MessageType::File(content) => media_search_label(content.filename(), content.caption()),
        _ => return None,
    };
    let trimmed = body.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

fn media_search_label(filename: &str, caption: Option<&str>) -> String {
    match caption.map(str::trim) {
        Some(caption) if !caption.is_empty() => format!("{filename} {caption}"),
        _ => filename.to_owned(),
    }
}

fn render_timeline_text(ev: &EventTimelineItem, me: &str) -> String {
    #[allow(unreachable_patterns)]
    match ev.content() {
        TimelineItemContent::MsgLike(msg_like) => render_msg_like(ev, msg_like),
        TimelineItemContent::MembershipChange(change) => render_membership_change(ev, change, me),
        TimelineItemContent::ProfileChange(change) => render_profile_change(ev, change, me),
        TimelineItemContent::OtherState(state) => render_other_state(ev, state, me),

        TimelineItemContent::FailedToParseMessageLike { event_type, .. } => {
            format!("Unsupported message-like event: {}", event_type)
        }
        TimelineItemContent::FailedToParseState { event_type, .. } => {
            format!("Unsupported state event: {}", event_type)
        }

        // don't show call signalling messages
        TimelineItemContent::CallInvite => String::new(),
        TimelineItemContent::RtcNotification { .. } => String::new(),

        _ => String::new(),
    }
}

fn render_msg_like(_ev: &EventTimelineItem, ml: &MsgLikeContent) -> String {
    use MsgLikeKind::*;
    match &ml.kind {
        Message(m) => render_message_text(m, ml.in_reply_to.is_some()),
        Sticker(_s) => "sent a sticker".to_string(),
        Poll(_p) => "started a poll".to_string(),
        Redacted => "Message deleted".to_string(),
        UnableToDecrypt(_e) => "Unable to decrypt this message".to_string(),
        Other(_) => "Custom message".to_string(),
        LiveLocation(_) => "shared live location".to_string(),
    }
}

fn render_message_text(msg: &matrix_sdk_ui::timeline::Message, is_reply: bool) -> String {
    let s = reply_body(msg.body(), is_reply);
    if s.trim().is_empty() {
        "Encrypted or unsupported message. Verify this session or restore keys to view.".to_owned()
    } else {
        s
    }
}

fn is_verification_request(msgtype: &matrix_sdk::ruma::events::room::message::MessageType) -> bool {
    matches!(
        msgtype,
        matrix_sdk::ruma::events::room::message::MessageType::VerificationRequest(_)
    )
}

fn is_call_noise(event: &AnySyncTimelineEvent) -> bool {
    let ty = event.event_type().to_string();

    (ty.starts_with("m.rtc.") && !ty.contains("notify"))
        || (ty.starts_with("org.matrix.msc3401.call.") && !ty.contains("notify"))
        || (ty.starts_with("m.call.") && !ty.contains("notify") && !ty.contains("hangup"))
}

pub fn timeline_event_filter(event: &AnySyncTimelineEvent, rules: &RoomVersionRules) -> bool {
    default_event_filter(event, rules) && !is_call_noise(event)
}

pub(crate) async fn latest_room_event_for(
    room: &Room,
    mgr: &TimelineManager,
) -> Option<LatestRoomEvent> {
    use matrix_sdk_ui::timeline::{LatestEventValue, RoomExt as _};

    let latest = room.latest_event().await;
    let me = room.own_user_id().to_string();

    let mapped = match latest {
        LatestEventValue::None => None,
        LatestEventValue::Remote {
            timestamp,
            sender,
            is_own: _,
            profile,
            content,
        } => map_latest_event_from_content(content, timestamp, sender, &profile, &me),
        LatestEventValue::RemoteInvite {
            timestamp,
            inviter,
            inviter_profile,
        } => Some(LatestRoomEvent {
            event_id: "".to_owned(),
            thread_id: None,
            sender_display_name: inviter
                .as_ref()
                .and_then(|u| map_sender_profile(u, &inviter_profile).0),
            sender: inviter.map(|u| u.to_string()).unwrap_or_default(),
            body: Some("Invited you to join".to_owned()),
            msgtype: None,
            event_type: "m.room.member".to_owned(),
            timestamp: i64::from(timestamp.get()),
            is_redacted: false,
            is_encrypted: false,
            sticker: None,
            attachment: None,
            call_type: None,
        }),
        LatestEventValue::Local {
            timestamp,
            sender,
            profile,
            content,
            state: _,
        } => map_latest_event_from_content(content, timestamp, sender, &profile, &me),
    };
    if mapped.is_some() {
        return mapped;
    }
    let rid = room.room_id().to_owned();
    latest_room_event_from_timeline_scan(mgr, &rid).await
}

fn map_latest_event_from_content(
    content: matrix_sdk_ui::timeline::TimelineItemContent,
    timestamp: ruma::MilliSecondsSinceUnixEpoch,
    sender: ruma::OwnedUserId,
    profile: &TimelineDetails<matrix_sdk_ui::timeline::Profile>,
    me: &str,
) -> Option<LatestRoomEvent> {
    use matrix_sdk_ui::timeline::TimelineItemContent;

    let actor_name = profile_display_name(&sender, profile);
    let actor_is_me = !me.is_empty() && sender.as_str() == me;
    let sender_display_name = map_sender_profile(&sender, profile).0;
    let thread_id = content.thread_root().map(|id| id.to_string());

    let event_type: String;
    let msgtype: Option<String>;
    let body: Option<String>;
    let is_redacted: bool;
    let is_encrypted: bool;
    let mut sticker: Option<StickerInfo> = None;
    let mut attachment: Option<AttachmentInfo> = None;
    let mut call_type: Option<String> = None;

    match content {
        TimelineItemContent::MsgLike(ml) => {
            use matrix_sdk_ui::timeline::MsgLikeKind;
            match &ml.kind {
                MsgLikeKind::Message(m) => {
                    if is_verification_request(m.msgtype()) {
                        return None;
                    }
                    let text = render_message_text(m, ml.in_reply_to.is_some());
                    if text.trim().is_empty() {
                        return None;
                    }
                    body = Some(text);
                    event_type = "m.room.message".to_owned();
                    attachment = extract_attachment(m.msgtype(), m.body());
                    msgtype = Some(match m.msgtype() {
                        matrix_sdk::ruma::events::room::message::MessageType::Image(_) => {
                            "m.image".to_owned()
                        }
                        matrix_sdk::ruma::events::room::message::MessageType::Video(_) => {
                            "m.video".to_owned()
                        }
                        matrix_sdk::ruma::events::room::message::MessageType::Audio(_) => {
                            "m.audio".to_owned()
                        }
                        matrix_sdk::ruma::events::room::message::MessageType::File(_) => {
                            "m.file".to_owned()
                        }
                        matrix_sdk::ruma::events::room::message::MessageType::Text(_) => {
                            "m.text".to_owned()
                        }
                        matrix_sdk::ruma::events::room::message::MessageType::Notice(_) => {
                            "m.notice".to_owned()
                        }
                        matrix_sdk::ruma::events::room::message::MessageType::Emote(_) => {
                            "m.emote".to_owned()
                        }
                        matrix_sdk::ruma::events::room::message::MessageType::Location(_) => {
                            "m.location".to_owned()
                        }
                        other => {
                            trace!(
                                "Unknown m.room.message msgtype (map_latest_event): {}",
                                other.msgtype()
                            );
                            "m.text".to_owned()
                        }
                    });
                    is_redacted = false;
                    is_encrypted = false;
                }
                MsgLikeKind::Sticker(sticker_event) => {
                    sticker = Some(extract_sticker_info(sticker_event));
                    msgtype = Some("m.sticker".to_owned());
                    body = None;
                    event_type = "m.sticker".to_owned();
                    is_redacted = false;
                    is_encrypted = false;
                }
                MsgLikeKind::Poll(_) => {
                    msgtype = None;
                    body = Some("Started a poll".to_owned());
                    event_type = "m.poll.start".to_owned();
                    is_redacted = false;
                    is_encrypted = false;
                }
                MsgLikeKind::Redacted => {
                    msgtype = None;
                    body = None;
                    event_type = "m.room.message".to_owned();
                    is_redacted = true;
                    is_encrypted = false;
                }
                MsgLikeKind::UnableToDecrypt(_) => {
                    msgtype = None;
                    body = None;
                    event_type = "m.room.encrypted".to_owned();
                    is_redacted = false;
                    is_encrypted = true;
                }
                MsgLikeKind::Other(_) => {
                    msgtype = None;
                    body = Some("Custom event".to_owned());
                    event_type = "m.room.message".to_owned();
                    is_redacted = false;
                    is_encrypted = false;
                }
                MsgLikeKind::LiveLocation(_) => {
                    msgtype = Some("m.location".to_owned());
                    body = Some("shared live location".to_owned());
                    event_type = "m.location".to_owned();
                    is_redacted = false;
                    is_encrypted = false;
                }
            }
        }
        TimelineItemContent::CallInvite => {
            msgtype = None;
            body = None;
            event_type = "m.call.invite".to_owned();
            is_redacted = false;
            is_encrypted = false;
        }
        TimelineItemContent::RtcNotification { call_intent, .. } => {
            msgtype = None;
            call_type = match call_intent {
                Some(CallIntent::Video) => Some("video".to_owned()),
                Some(CallIntent::Audio) => Some("audio".to_owned()),
                Some(_) | None => None,
            };
            body = match call_intent {
                Some(CallIntent::Video) => Some("Video Call started".to_string()),
                Some(CallIntent::Audio) => Some("Audio Call started".to_string()),
                Some(_) | None => Some("Call started".to_string()),
            };
            event_type = "m.rtc.notification".to_owned();
            is_redacted = false;
            is_encrypted = false;
        }
        TimelineItemContent::MembershipChange(ch) => {
            use matrix_sdk_ui::timeline::MembershipChange as MC;
            let subject = display_name_or_localpart(ch.user_id(), ch.display_name());
            body = Some(match ch.change() {
                Some(MC::Joined) => format!("{subject} joined the room"),
                Some(MC::Left) => format!("{subject} left the room"),
                Some(MC::Invited) => format!("{subject} was invited"),
                Some(MC::Kicked) => format!("{subject} was removed"),
                Some(MC::Banned) => format!("{subject} was banned"),
                Some(MC::Unbanned) => format!("{subject} was unbanned"),
                Some(MC::InvitationAccepted) => format!("{subject} joined"),
                Some(MC::InvitationRejected) => format!("{subject} rejected invite"),
                Some(MC::InvitationRevoked) => format!("{subject} invite revoked"),
                Some(MC::KickedAndBanned) => format!("{subject} was removed and banned"),
                Some(MC::Knocked) => format!("{subject} knocked"),
                Some(MC::KnockAccepted) => format!("{subject} knock accepted"),
                Some(MC::KnockDenied) => format!("{subject} knock denied"),
                Some(MC::KnockRetracted) => format!("{subject} knock retracted"),
                _ => format!("{subject} membership changed"),
            });
            msgtype = None;
            event_type = "m.room.member".to_owned();
            is_redacted = false;
            is_encrypted = false;
        }
        TimelineItemContent::ProfileChange(_) => {
            return None;
        }
        TimelineItemContent::OtherState(state) => {
            let text = render_other_state_text(&actor_name, actor_is_me, state.content());
            if text.is_empty() {
                return None;
            }
            body = Some(text);
            msgtype = None;
            event_type = state.content().event_type().to_string();
            is_redacted = false;
            is_encrypted = false;
        }
        TimelineItemContent::FailedToParseMessageLike { .. } => {
            return None;
        }
        TimelineItemContent::FailedToParseState { .. } => {
            return None;
        }
    };

    if is_room_list_preview_noise(&event_type) {
        return None;
    }

    Some(LatestRoomEvent {
        event_id: "".to_owned(),
        thread_id,
        sender: sender.to_string(),
        sender_display_name,
        body,
        msgtype,
        event_type,
        timestamp: i64::from(timestamp.get()),
        is_redacted,
        is_encrypted,
        sticker,
        attachment,
        call_type,
    })
}

fn is_room_list_preview_noise(event_type: &str) -> bool {
    event_type == "org.matrix.msc3401.call.member"
        || event_type == "m.call.member"
        || event_type == "m.rtc.member"
}

async fn latest_room_event_from_timeline_scan(
    mgr: &TimelineManager,
    room_id: &matrix_sdk::ruma::OwnedRoomId,
) -> Option<LatestRoomEvent> {
    let tl = mgr.timeline_for(room_id).await?;

    let items = tl.items().await;
    for ev in items.iter().rev().filter_map(|it| it.as_event()) {
        if let Some(mapped) = try_map_timeline_event(ev) {
            if !is_room_list_preview_noise(&mapped.event_type) {
                return Some(mapped);
            }
        }
    }
    None
}

fn try_map_timeline_event(
    ev: &matrix_sdk_ui::timeline::EventTimelineItem,
) -> Option<LatestRoomEvent> {
    use matrix_sdk::ruma::events::room::message::MessageType;

    let ts: u64 = ev.timestamp().0.into();
    let event_id = ev.event_id().map(|e| e.to_string()).unwrap_or_default();
    let sender = ev.sender().to_string();
    let sender_display_name = map_sender_profile(ev.sender(), ev.sender_profile()).0;

    let mut msgtype: Option<String> = None;
    let mut event_type = "m.room.message".to_owned();
    let mut is_redacted = false;
    let mut is_encrypted = false;
    let mut sticker: Option<StickerInfo> = None;
    let mut attachment: Option<AttachmentInfo> = None;
    let mut call_type: Option<String> = None;
    let body: Option<String>;

    match ev.content() {
        TimelineItemContent::MsgLike(ml) => match &ml.kind {
            MsgLikeKind::Message(m) => {
                if is_verification_request(m.msgtype()) {
                    return None;
                }
                let text = render_message_text(m, ml.in_reply_to.is_some());
                if text.trim().is_empty() {
                    return None;
                }
                body = Some(text);

                attachment = extract_attachment(m.msgtype(), m.body());
                match m.msgtype() {
                    MessageType::Image(_) => msgtype = Some("m.image".to_owned()),
                    MessageType::Video(_) => msgtype = Some("m.video".to_owned()),
                    MessageType::Audio(_) => msgtype = Some("m.audio".to_owned()),
                    MessageType::File(_) => msgtype = Some("m.file".to_owned()),
                    MessageType::Text(_) => msgtype = Some("m.text".to_owned()),
                    MessageType::Notice(_) => msgtype = Some("m.notice".to_owned()),
                    MessageType::Emote(_) => msgtype = Some("m.emote".to_owned()),
                    MessageType::Location(_) => msgtype = Some("m.location".to_owned()),
                    other => {
                        trace!("Unknown m.room.message msgtype: {}", other.msgtype());
                    }
                }
            }
            MsgLikeKind::Sticker(sticker_event) => {
                sticker = Some(extract_sticker_info(sticker_event));
                msgtype = Some("m.sticker".to_owned());
                body = None;
            }
            MsgLikeKind::Poll(_) => {
                event_type = "m.poll.start".to_owned();
                body = None;
            }
            MsgLikeKind::Redacted => {
                is_redacted = true;
                body = None;
            }
            MsgLikeKind::UnableToDecrypt(_) => {
                is_encrypted = true;
                body = None;
            }
            MsgLikeKind::Other(_) => {
                body = Some("Custom event".to_owned());
            }
            MsgLikeKind::LiveLocation(_) => {
                msgtype = Some("m.location".to_owned());
                body = Some("shared live location".to_owned());
            }
        },
        TimelineItemContent::CallInvite => {
            event_type = "m.call.invite".to_owned();
            body = None;
        }
        TimelineItemContent::RtcNotification { call_intent, .. } => {
            event_type = "m.rtc.notification".to_owned();
            call_type = match call_intent {
                Some(CallIntent::Video) => Some("video".to_owned()),
                Some(CallIntent::Audio) => Some("audio".to_owned()),
                Some(_) | None => None,
            };
            body = match call_intent {
                Some(CallIntent::Video) => Some("Video Call started".to_string()),
                Some(CallIntent::Audio) => Some("Audio Call started".to_string()),
                Some(_) | None => Some("Call started".to_string()),
            };
        }
        TimelineItemContent::MembershipChange(ch) => {
            use matrix_sdk_ui::timeline::MembershipChange as MC;
            let subject = display_name_or_localpart(ch.user_id(), ch.display_name());
            body = Some(match ch.change() {
                Some(MC::Joined) => format!("{subject} joined the room"),
                Some(MC::Left) => format!("{subject} left the room"),
                Some(MC::Invited) => format!("{subject} was invited"),
                Some(MC::Kicked) => format!("{subject} was removed"),
                Some(MC::Banned) => format!("{subject} was banned"),
                Some(MC::Unbanned) => format!("{subject} was unbanned"),
                Some(MC::InvitationAccepted) => format!("{subject} joined"),
                Some(MC::InvitationRejected) => format!("{subject} rejected invite"),
                Some(MC::InvitationRevoked) => format!("{subject} invite revoked"),
                Some(MC::KickedAndBanned) => format!("{subject} was removed and banned"),
                Some(MC::Knocked) => format!("{subject} knocked"),
                Some(MC::KnockAccepted) => format!("{subject} knock accepted"),
                Some(MC::KnockDenied) => format!("{subject} knock denied"),
                Some(MC::KnockRetracted) => format!("{subject} knock retracted"),
                _ => format!("{subject} membership changed"),
            });
            msgtype = None;
            event_type = "m.room.member".to_owned();
            is_redacted = false;
            is_encrypted = false;
        }
        TimelineItemContent::ProfileChange(_) => {
            return None;
        }
        TimelineItemContent::OtherState(state) => {
            let text = render_other_state_text(
                &profile_display_name(ev.sender(), ev.sender_profile()),
                false,
                state.content(),
            );
            if text.is_empty() {
                return None;
            }
            body = Some(text);
            msgtype = None;
            event_type = state.content().event_type().to_string();
            is_redacted = false;
            is_encrypted = false;
        }
        TimelineItemContent::FailedToParseMessageLike { .. } => {
            return None;
        }
        TimelineItemContent::FailedToParseState { .. } => {
            return None;
        }
    }

    Some(LatestRoomEvent {
        event_id,
        thread_id: ev.content().thread_root().map(|id| id.to_string()),
        sender,
        sender_display_name,
        body,
        msgtype,
        event_type,
        timestamp: ts as i64,
        is_redacted,
        is_encrypted,
        sticker,
        attachment,
        call_type,
    })
}

fn strip_reply_fallback_html(html: &str) -> String {
    let mut current = html.to_owned();
    loop {
        let next = strip_reply_fallback_html_once(&current);
        if next == current {
            return current;
        }
        current = next;
    }
}

fn strip_reply_fallback_html_once(html: &str) -> String {
    const REPLY_OPEN: &str = "<mx-reply>";
    const REPLY_CLOSE: &str = "</mx-reply>";
    const QUOTE_OPEN: &str = "<blockquote>";
    const QUOTE_CLOSE: &str = "</blockquote>";

    let trimmed = html.trim_start();

    if let Some(rest) = trimmed.strip_prefix(REPLY_OPEN) {
        let Some(end) = rest.find(REPLY_CLOSE) else {
            return html.to_owned();
        };
        return rest[end + REPLY_CLOSE.len()..].trim_start().to_owned();
    }

    let Some(rest) = trimmed.strip_prefix(QUOTE_OPEN) else {
        return html.to_owned();
    };
    let Some(end) = blockquote_end(rest) else {
        return html.to_owned();
    };
    if !rest[..end].contains("In reply to") {
        return html.to_owned();
    }
    rest[end + QUOTE_CLOSE.len()..].trim_start().to_owned()
}

fn blockquote_end(rest: &str) -> Option<usize> {
    const OPEN: &str = "<blockquote>";
    const CLOSE: &str = "</blockquote>";

    let mut depth = 1usize;
    let mut offset = 0usize;
    loop {
        let open = rest[offset..].find(OPEN).map(|index| offset + index);
        let close = rest[offset..].find(CLOSE).map(|index| offset + index);
        let (index, opening) = match (open, close) {
            (Some(open), Some(close)) if open < close => (open, true),
            (Some(_), Some(close)) => (close, false),
            (Some(open), None) => (open, true),
            (None, Some(close)) => (close, false),
            (None, None) => return None,
        };
        if opening {
            depth += 1;
            offset = index + OPEN.len();
        } else {
            depth -= 1;
            if depth == 0 {
                return Some(index);
            }
            offset = index + CLOSE.len();
        }
    }
}

fn reply_body(body: &str, is_reply: bool) -> String {
    if is_reply {
        strip_reply_fallback(body)
    } else {
        body.to_owned()
    }
}

fn is_reply_content(
    content: &matrix_sdk::ruma::events::room::message::RoomMessageEventContent,
) -> bool {
    matches!(
        &content.relates_to,
        Some(matrix_sdk::ruma::events::room::message::Relation::Reply(_))
    )
}

fn strip_reply_fallback(body: &str) -> String {
    let stripped =
        matrix_sdk::ruma::events::room::message::sanitize::remove_plain_reply_fallback(body);
    if stripped.trim().is_empty() {
        body.to_owned()
    } else {
        stripped.to_owned()
    }
}

fn display_name_or_localpart(user_id: &ruma::UserId, display_name: Option<String>) -> String {
    display_name
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| user_id.localpart().to_string())
}

fn profile_display_name(
    user_id: &ruma::UserId,
    details: &TimelineDetails<matrix_sdk_ui::timeline::Profile>,
) -> String {
    let name = match details {
        TimelineDetails::Ready(profile) => profile
            .display_name
            .clone()
            .filter(|name| !name.is_empty())
            .map(|name| {
                if profile.display_name_ambiguous {
                    format!("{name} ({user_id})")
                } else {
                    name
                }
            }),
        _ => None,
    };
    name.unwrap_or_else(|| user_id.localpart().to_string())
}

fn sender_display_name(ev: &EventTimelineItem) -> String {
    profile_display_name(ev.sender(), ev.sender_profile())
}

fn render_membership_change(
    ev: &EventTimelineItem,
    ch: &matrix_sdk_ui::timeline::RoomMembershipChange,
    me: &str,
) -> String {
    use matrix_sdk::ruma::events::StateEventContentChange;
    use matrix_sdk_ui::timeline::MembershipChange as MC;

    let actor = sender_display_name(ev);
    let actor_is_me = !me.is_empty() && ev.sender().as_str() == me;
    let subject = display_name_or_localpart(ch.user_id(), ch.display_name());
    let subject_is_me = ch.user_id().as_str() == me;
    let actor_ref = if actor_is_me { "You" } else { actor.as_str() };
    let reason = match ch.content() {
        StateEventContentChange::Original { content, .. } => {
            content.reason.clone().filter(|reason| !reason.is_empty())
        }
        _ => None,
    };
    let with_reason = |text: String| match &reason {
        Some(reason) => format!("{text} ({reason})"),
        None => text,
    };

    match ch.change() {
        Some(MC::Joined) => {
            if subject_is_me {
                "You joined the room".to_string()
            } else {
                format!("{subject} joined the room")
            }
        }
        Some(MC::Left) => {
            if subject_is_me {
                "You left the room".to_string()
            } else {
                format!("{subject} left the room")
            }
        }
        Some(MC::Invited) => {
            if subject_is_me && !actor_is_me {
                format!("{actor} invited you")
            } else {
                format!("{actor_ref} invited {subject}")
            }
        }
        Some(MC::Kicked) => with_reason(format!("{actor_ref} removed {subject}")),
        Some(MC::Banned) => with_reason(format!("{actor_ref} banned {subject}")),
        Some(MC::Unbanned) => format!("{actor_ref} unbanned {subject}"),
        Some(MC::InvitationAccepted) => {
            if subject_is_me {
                "You accepted the invite".to_string()
            } else {
                format!("{subject} accepted the invite")
            }
        }
        Some(MC::InvitationRejected) => {
            if subject_is_me {
                "You rejected the invite".to_string()
            } else {
                format!("{subject} rejected the invite")
            }
        }
        Some(MC::InvitationRevoked) => {
            format!("{actor_ref} revoked the invite for {subject}")
        }
        Some(MC::KickedAndBanned) => {
            with_reason(format!("{actor_ref} removed and banned {subject}"))
        }
        Some(MC::Knocked) => {
            if subject_is_me {
                "You knocked".to_string()
            } else {
                format!("{subject} knocked")
            }
        }
        Some(MC::KnockAccepted) => {
            if subject_is_me && !actor_is_me {
                format!("{actor} accepted you")
            } else {
                format!("{actor_ref} accepted {subject}")
            }
        }
        Some(MC::KnockDenied) => {
            if subject_is_me && !actor_is_me {
                format!("{actor} denied you")
            } else {
                format!("{actor_ref} denied {subject}")
            }
        }
        Some(MC::KnockRetracted) => {
            if subject_is_me {
                "You retracted your knock".to_string()
            } else {
                format!("{subject} retracted their knock")
            }
        }
        _ => format!("{subject} updated membership"),
    }
}

fn render_profile_change(
    ev: &EventTimelineItem,
    pc: &matrix_sdk_ui::timeline::MemberProfileChange,
    me: &str,
) -> String {
    let subject = if pc.user_id() == ev.sender() {
        sender_display_name(ev)
    } else {
        pc.user_id().localpart().to_string()
    };
    let subject_is_me = pc.user_id().as_str() == me;
    let name_ref = if subject_is_me {
        "You"
    } else {
        subject.as_str()
    };
    let possessive = if subject_is_me { "your" } else { "their" };

    let mut parts: Vec<String> = Vec::new();

    if let Some(ch) = pc.displayname_change() {
        match (&ch.old, &ch.new) {
            (None, Some(new)) => parts.push(format!(
                "{name_ref} set {possessive} display name to \"{new}\""
            )),
            (Some(old), Some(new)) if old != new => parts.push(format!(
                "{name_ref} changed {possessive} display name from \"{old}\" to \"{new}\""
            )),
            (Some(_), None) => parts.push(format!("{name_ref} removed {possessive} display name")),
            _ => {}
        }
    }

    if let Some(ch) = pc.avatar_url_change() {
        match (&ch.old, &ch.new) {
            (_, Some(_)) => parts.push(format!("{name_ref} changed {possessive} avatar")),
            (Some(_), None) => parts.push(format!("{name_ref} removed {possessive} avatar")),
            _ => {}
        }
    }

    if parts.is_empty() {
        format!("{subject} updated their profile")
    } else {
        parts.join(" ")
    }
}

fn map_other_state_type(s: &matrix_sdk_ui::timeline::OtherState) -> EventType {
    use matrix_sdk_ui::timeline::AnyOtherStateEventContentChange as A;

    match s.content() {
        A::RoomName(_) => EventType::RoomName,
        A::RoomTopic(_) => EventType::RoomTopic,
        A::RoomAvatar(_) => EventType::RoomAvatar,
        A::RoomEncryption(_) => EventType::RoomEncryption,
        A::RoomPinnedEvents(_) => EventType::RoomPinnedEvents,
        A::RoomPowerLevels(_) => EventType::RoomPowerLevels,
        A::RoomCanonicalAlias(_) => EventType::RoomCanonicalAlias,
        _ => EventType::OtherState,
    }
}

fn history_visibility_label(
    visibility: &matrix_sdk::ruma::events::room::history_visibility::HistoryVisibility,
) -> String {
    use matrix_sdk::ruma::events::room::history_visibility::HistoryVisibility;

    match visibility {
        HistoryVisibility::Invited => "invited members".to_string(),
        HistoryVisibility::Joined => "joined members".to_string(),
        HistoryVisibility::Shared => "shared".to_string(),
        HistoryVisibility::WorldReadable => "world-readable".to_string(),
        _ => "custom".to_string(),
    }
}

fn join_rule_label(join_rule: &matrix_sdk::ruma::events::room::join_rules::JoinRule) -> String {
    use matrix_sdk::ruma::events::room::join_rules::JoinRule;

    match join_rule {
        JoinRule::Public => "public".to_string(),
        JoinRule::Invite => "invite-only".to_string(),
        JoinRule::Knock => "knock".to_string(),
        JoinRule::Private => "private".to_string(),
        JoinRule::Restricted(_) => "restricted".to_string(),
        JoinRule::KnockRestricted(_) => "knock-restricted".to_string(),
        _ => "custom".to_string(),
    }
}

fn render_power_level_change(
    actor: &str,
    change: &matrix_sdk::ruma::events::StateEventContentChange<
        matrix_sdk::ruma::events::room::power_levels::RoomPowerLevelsEventContent,
    >,
) -> String {
    use matrix_sdk::ruma::events::StateEventContentChange;

    let StateEventContentChange::Original {
        content,
        prev_content,
    } = change
    else {
        return format!("{actor} changed power levels");
    };
    let Some(prev) = prev_content.as_ref() else {
        return format!("{actor} changed power levels");
    };

    let mut changes: Vec<String> = Vec::new();

    let mut user_ids: Vec<_> = prev.users.keys().chain(content.users.keys()).collect();
    user_ids.sort();
    user_ids.dedup();
    for user_id in user_ids {
        let old = prev
            .users
            .get(user_id)
            .copied()
            .unwrap_or(prev.users_default);
        let new = content
            .users
            .get(user_id)
            .copied()
            .unwrap_or(content.users_default);
        if old != new {
            changes.push(format!(
                "{}'s power level from {old} to {new}",
                user_id.localpart()
            ));
        }
    }

    let mut event_types: Vec<_> = prev.events.keys().chain(content.events.keys()).collect();
    event_types.sort();
    event_types.dedup();
    for event_type in event_types {
        let old = prev
            .events
            .get(event_type)
            .copied()
            .unwrap_or(prev.events_default);
        let new = content
            .events
            .get(event_type)
            .copied()
            .unwrap_or(content.events_default);
        if old != new {
            changes.push(format!("the {event_type} power level from {old} to {new}"));
        }
    }

    let scalars: [(&str, ruma::Int, ruma::Int); 7] = [
        (
            "default power level",
            prev.users_default,
            content.users_default,
        ),
        (
            "default message power level",
            prev.events_default,
            content.events_default,
        ),
        (
            "default state power level",
            prev.state_default,
            content.state_default,
        ),
        ("invite power level", prev.invite, content.invite),
        ("kick power level", prev.kick, content.kick),
        ("ban power level", prev.ban, content.ban),
        ("redact power level", prev.redact, content.redact),
    ];
    for (label, old, new) in scalars {
        if old != new {
            changes.push(format!("the {label} from {old} to {new}"));
        }
    }

    if changes.is_empty() {
        format!("{actor} changed power levels")
    } else {
        format!("{actor} changed power levels: {}", changes.join("; "))
    }
}

fn render_other_state(
    ev: &EventTimelineItem,
    s: &matrix_sdk_ui::timeline::OtherState,
    me: &str,
) -> String {
    let actor = sender_display_name(ev);
    let actor_is_me = !me.is_empty() && ev.sender().as_str() == me;
    render_other_state_text(&actor, actor_is_me, s.content())
}

fn render_other_state_text(
    actor: &str,
    actor_is_me: bool,
    content: &matrix_sdk_ui::timeline::AnyOtherStateEventContentChange,
) -> String {
    use matrix_sdk::ruma::events::StateEventContentChange;
    use matrix_sdk::ruma::events::room::guest_access::GuestAccess;
    use matrix_sdk_ui::timeline::AnyOtherStateEventContentChange as A;

    let actor_ref = if actor_is_me { "You" } else { actor };
    let ty = content.event_type().to_string();

    // Drop MatrixRTC membership state spam
    if ty == "org.matrix.msc3401.call.member" || ty == "m.call.member" || ty == "m.rtc.member" {
        return String::new();
    }

    // The room upgrade banner already covers this
    if ty == "m.room.tombstone" {
        return String::new();
    }

    match content {
        A::RoomName(c) => {
            let (new_name, old_name) = match c {
                StateEventContentChange::Original {
                    content,
                    prev_content,
                } => (
                    content.name.clone(),
                    prev_content.as_ref().and_then(|prev| prev.name.clone()),
                ),
                _ => (String::new(), None),
            };
            if new_name.is_empty() {
                format!("{actor_ref} removed the room name")
            } else if let Some(old_name) = old_name.filter(|old| !old.is_empty()) {
                if old_name == new_name {
                    format!("{actor_ref} changed the room name to {new_name}")
                } else {
                    format!("{actor_ref} changed the room name from {old_name} to {new_name}")
                }
            } else {
                format!("{actor_ref} changed the room name to {new_name}")
            }
        }
        A::RoomTopic(c) => {
            let (new_topic, old_topic) = match c {
                StateEventContentChange::Original {
                    content,
                    prev_content,
                } => (
                    content.topic.clone(),
                    prev_content.as_ref().and_then(|prev| prev.topic.clone()),
                ),
                _ => (String::new(), None),
            };
            if new_topic.is_empty() {
                format!("{actor_ref} removed the room topic")
            } else if let Some(old_topic) = old_topic.filter(|old| !old.is_empty()) {
                if old_topic == new_topic {
                    format!("{actor_ref} changed the topic to {new_topic}")
                } else {
                    format!("{actor_ref} changed the topic from {old_topic} to {new_topic}")
                }
            } else {
                format!("{actor_ref} changed the topic to {new_topic}")
            }
        }
        A::RoomAvatar(c) => {
            let has_avatar = matches!(
                c,
                StateEventContentChange::Original { content, .. } if content.url.is_some()
            );
            if has_avatar {
                format!("{actor_ref} changed the room avatar")
            } else {
                format!("{actor_ref} removed the room avatar")
            }
        }
        A::RoomEncryption(_) => "Encryption enabled for this room".to_string(),
        A::RoomCreate(_) => format!("{actor_ref} created the room"),
        A::RoomGuestAccess(c) => {
            let allowed = matches!(
                c,
                StateEventContentChange::Original { content, .. }
                    if matches!(content.guest_access, GuestAccess::CanJoin)
            );
            if allowed {
                format!("{actor_ref} allowed guests to join the room")
            } else {
                format!("{actor_ref} forbade guests from joining the room")
            }
        }
        A::RoomHistoryVisibility(c) => {
            let label = match c {
                StateEventContentChange::Original { content, .. } => {
                    history_visibility_label(&content.history_visibility)
                }
                _ => "updated".to_string(),
            };
            format!("{actor_ref} changed the room history visibility to {label}")
        }
        A::RoomJoinRules(c) => {
            let label = match c {
                StateEventContentChange::Original { content, .. } => {
                    join_rule_label(&content.join_rule)
                }
                _ => "updated".to_string(),
            };
            format!("{actor_ref} changed the join rules to {label}")
        }
        A::RoomServerAcl(c) => {
            let deny: Vec<String> = match c {
                StateEventContentChange::Original { content, .. } => content.deny.clone(),
                _ => Vec::new(),
            };
            if deny.is_empty() {
                format!("{actor_ref} updated the server ACL")
            } else {
                let shown = deny.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
                let extra = if deny.len() > 3 {
                    format!(" and {} more", deny.len() - 3)
                } else {
                    String::new()
                };
                format!("{actor_ref} updated the server ACL (denied: {shown}{extra})")
            }
        }
        A::RoomThirdPartyInvite(c) => {
            let display_name = match c {
                StateEventContentChange::Original { content, .. } => content.display_name.clone(),
                _ => String::new(),
            };
            if display_name.is_empty() {
                format!("{actor_ref} sent a third-party invite")
            } else {
                format!("{actor_ref} invited {display_name}")
            }
        }
        A::RoomPinnedEvents(c) => {
            let (new_pinned, old_pinned) = match c {
                StateEventContentChange::Original {
                    content,
                    prev_content,
                } => (
                    content.pinned.clone(),
                    prev_content
                        .as_ref()
                        .and_then(|prev| prev.pinned.clone())
                        .unwrap_or_default(),
                ),
                _ => (Vec::new(), Vec::new()),
            };
            let added = new_pinned.iter().any(|id| !old_pinned.contains(id));
            let removed = old_pinned.iter().any(|id| !new_pinned.contains(id));
            match (added, removed) {
                (true, false) => format!("{actor_ref} pinned a message"),
                (false, true) => format!("{actor_ref} unpinned a message"),
                (true, true) => format!("{actor_ref} changed the pinned messages"),
                (false, false) => format!("{actor_ref} updated pinned messages"),
            }
        }
        A::RoomPowerLevels(c) => render_power_level_change(actor_ref, c),
        A::RoomCanonicalAlias(c) => {
            let (new_alias, old_alias) = match c {
                StateEventContentChange::Original {
                    content,
                    prev_content,
                } => (
                    content.alias.clone(),
                    prev_content.as_ref().and_then(|prev| prev.alias.clone()),
                ),
                _ => (None, None),
            };
            match (old_alias, new_alias) {
                (_, None) => format!("{actor_ref} removed the main address"),
                (Some(old_alias), Some(new_alias)) if old_alias != new_alias => {
                    format!("{actor_ref} changed the main address from {old_alias} to {new_alias}")
                }
                (_, Some(new_alias)) => {
                    format!("{actor_ref} changed the main address to {new_alias}")
                }
            }
        }
        A::SpaceChild(_) => format!("{actor_ref} updated the space children"),
        A::SpaceParent(_) => format!("{actor_ref} updated the space parents"),
        A::PolicyRuleRoom(_) => format!("{actor_ref} updated the room rules"),
        A::PolicyRuleServer(_) => format!("{actor_ref} updated the server rules"),
        A::PolicyRuleUser(_) => format!("{actor_ref} updated the user rules"),
        _ => format!("{actor_ref} updated state: {ty}"),
    }
}

fn _mxc_from_media_source(src: &matrix_sdk::ruma::events::room::MediaSource) -> Option<String> {
    use matrix_sdk::ruma::events::room::MediaSource as MS;
    match src {
        MS::Plain(mxc) => Some(mxc.to_string()),
        MS::Encrypted(file) => Some(file.url.to_string()),
    }
}

pub fn missing_reply_event_id(ev: &EventTimelineItem) -> Option<matrix_sdk::ruma::OwnedEventId> {
    if !ev.is_remote_event() {
        return None;
    }
    let TimelineItemContent::MsgLike(ml) = ev.content() else {
        return None;
    };
    let details = ml.in_reply_to.as_ref()?;
    use matrix_sdk_ui::timeline::TimelineDetails;
    if !matches!(details.event, TimelineDetails::Ready(_)) {
        return ev.event_id().map(ToOwned::to_owned);
    }
    None
}

pub fn map_vec_diff(
    diff: VectorDiff<Arc<TimelineItem>>,
    room_id: &OwnedRoomId,
    tl: &Arc<Timeline>,
    me: &str,
) -> Option<TimelineDiffKind> {
    match diff {
        VectorDiff::Append { values } => {
            let vals: Vec<_> = values
                .iter()
                .filter_map(|v| {
                    v.as_event().and_then(|ei| {
                        fetch_reply_if_needed(ei, tl);
                        map_timeline_event(
                            ei,
                            room_id.as_str(),
                            Some(&v.unique_id().0.to_string()),
                            &me,
                        )
                    })
                })
                .collect();

            if vals.is_empty() {
                None
            } else {
                Some(TimelineDiffKind::Append { values: vals })
            }
        }

        VectorDiff::PushBack { value } => value
            .as_event()
            .and_then(|ei| {
                fetch_reply_if_needed(ei, tl);
                map_timeline_event(
                    ei,
                    room_id.as_str(),
                    Some(&value.unique_id().0.to_string()),
                    &me,
                )
            })
            .map(|v| TimelineDiffKind::PushBack { value: v }),

        VectorDiff::PushFront { value } => value
            .as_event()
            .and_then(|ei| {
                fetch_reply_if_needed(ei, tl);
                map_timeline_event(
                    ei,
                    room_id.as_str(),
                    Some(&value.unique_id().0.to_string()),
                    &me,
                )
            })
            .map(|v| TimelineDiffKind::PushFront { value: v }),

        VectorDiff::Set { index: _, value } => {
            let item_id = value.unique_id().0.clone();
            value
                .as_event()
                .and_then(|ei| {
                    fetch_reply_if_needed(ei, tl);
                    map_timeline_event(ei, room_id.as_str(), Some(&item_id), &me)
                })
                .map(|v| TimelineDiffKind::UpdateByItemId { item_id, value: v })
        }

        VectorDiff::Insert { index: _, value } => {
            let item_id = value.unique_id().0.clone();
            value
                .as_event()
                .and_then(|ei| {
                    fetch_reply_if_needed(ei, tl);
                    map_timeline_event(ei, room_id.as_str(), Some(&item_id), &me)
                })
                .map(|v| TimelineDiffKind::UpsertByItemId { item_id, value: v })
        }

        VectorDiff::Remove { index: _ } => {
            // Handled in observe_timeline via shadow Vec + RemoveByItemId.
            None
        }

        // Ports drop the raw kinds, so do not emit them.
        VectorDiff::PopBack => None,
        VectorDiff::PopFront => None,

        VectorDiff::Truncate { length: _ } => None,

        VectorDiff::Clear => Some(TimelineDiffKind::Clear),

        VectorDiff::Reset { values } => {
            let vals: Vec<_> = values
                .iter()
                .filter_map(|v| {
                    v.as_event().and_then(|ei| {
                        fetch_reply_if_needed(ei, tl);
                        map_timeline_event(
                            ei,
                            room_id.as_str(),
                            Some(&v.unique_id().0.to_string()),
                            &me,
                        )
                    })
                })
                .collect();
            Some(TimelineDiffKind::Reset { values: vals })
        }
    }
}

pub fn map_live_location_share(s: &LiveLocationShare) -> LiveLocationShareInfo {
    let end_ms: u64 = s.beacon_info.ts.0.into();
    let timeout_ms: u64 = s
        .beacon_info
        .timeout
        .as_millis()
        .try_into()
        .unwrap_or(u64::MAX);
    LiveLocationShareInfo {
        user_id: s.user_id.to_string(),
        geo_uri: s
            .last_location
            .as_ref()
            .map(|l| l.location.uri.clone())
            .unwrap_or_default(),
        ts_ms: s.last_location.as_ref().map(|l| l.ts.0.into()).unwrap_or(0),
        is_live: s.beacon_info.is_live(),
        beacon_info_event_id: s.beacon_id.to_string(),
        end_timestamp_ms: end_ms.saturating_add(timeout_ms),
    }
}

pub fn map_live_location_vec_diff(
    diff: VectorDiff<LiveLocationShare>,
) -> Option<VectorDiff<LiveLocationShareInfo>> {
    Some(match diff {
        VectorDiff::Append { values } => VectorDiff::Append {
            values: values.iter().map(map_live_location_share).collect(),
        },
        VectorDiff::Insert { index, value } => VectorDiff::Insert {
            index,
            value: map_live_location_share(&value),
        },
        VectorDiff::Set { index, value } => VectorDiff::Set {
            index,
            value: map_live_location_share(&value),
        },
        VectorDiff::Remove { index } => VectorDiff::Remove { index },
        VectorDiff::PushBack { value } => VectorDiff::PushBack {
            value: map_live_location_share(&value),
        },
        VectorDiff::PopBack => VectorDiff::PopBack,
        VectorDiff::PushFront { value } => VectorDiff::PushFront {
            value: map_live_location_share(&value),
        },
        VectorDiff::PopFront => VectorDiff::PopFront,
        VectorDiff::Clear => VectorDiff::Clear,
        VectorDiff::Truncate { length } => VectorDiff::Truncate { length },
        VectorDiff::Reset { values } => VectorDiff::Reset {
            values: values.iter().map(map_live_location_share).collect(),
        },
    })
}

fn map_poll_state(state: &matrix_sdk_ui::timeline::PollState, me: &str) -> PollData {
    let results = state.results();

    let is_ended = results.end_time.is_some();

    let mut vote_counts: HashMap<String, u32> = HashMap::new();
    let mut my_votes: Vec<String> = Vec::new();

    for (answer_id, voters) in &results.votes {
        vote_counts.insert(answer_id.clone(), voters.len() as u32);

        if voters.iter().any(|u| u == me) {
            my_votes.push(answer_id.clone());
        }
    }

    let total_votes: u32 = vote_counts.values().sum();
    let max_votes = if is_ended {
        vote_counts.values().max().cloned().unwrap_or(0)
    } else {
        0
    };

    let options: Vec<PollOption> = results
        .answers
        .iter()
        .map(|a| {
            let count = *vote_counts.get(&a.id).unwrap_or(&0);
            PollOption {
                id: a.id.clone(),
                text: a.text.clone(),
                votes: count,
                is_selected: my_votes.contains(&a.id),
                is_winner: is_ended && count > 0 && count == max_votes,
            }
        })
        .collect();

    let kind = match results.kind {
        matrix_sdk::ruma::events::poll::start::PollKind::Disclosed => PollKind::Disclosed,
        matrix_sdk::ruma::events::poll::start::PollKind::Undisclosed => PollKind::Undisclosed,
        _ => PollKind::Disclosed,
    };

    PollData {
        question: results.question,
        kind,
        max_selections: results.max_selections as u32,
        options,
        votes: vote_counts,
        my_selections: my_votes,
        total_votes,
        is_ended,
    }
}

fn fetch_reply_if_needed(ei: &EventTimelineItem, tl: &Arc<Timeline>) {
    if let Some(eid) = missing_reply_event_id(ei) {
        let tlc = tl.clone();
        let _ = crate::task_spawn::spawn_detached(async move {
            let _ = tlc.fetch_details_for_event(eid.as_ref()).await;
        });
    }
}

fn is_live_location_start(state: &AnySyncStateEvent) -> bool {
    matches!(
        state,
        AnySyncStateEvent::BeaconInfo(beacon)
            if beacon.as_original().is_some_and(|orig| orig.content.live)
    )
}

fn should_filter_notification_event(ev: &AnySyncTimelineEvent) -> bool {
    match ev {
        AnySyncTimelineEvent::State(state) => !is_live_location_start(state),
        // A running share pings every few seconds; only its start notifies.
        AnySyncTimelineEvent::MessageLike(m) => match m {
            AnySyncMessageLikeEvent::Beacon(_) => true,
            AnySyncMessageLikeEvent::RoomMessage(rm) => rm
                .as_original()
                .is_some_and(|orig| is_verification_request(&orig.content.msgtype)),
            _ => false,
        },
    }
}

async fn count_visible_room_view(tl: &Arc<Timeline>, rid: &OwnedRoomId, me: &str) -> usize {
    let items = tl.items().await;

    items
        .iter()
        .filter_map(|it| {
            let ev = it.as_event()?;
            let item_id = it.unique_id().0.to_string();

            // Use your existing mapper so "visible" matches Kotlin.
            let mapped = map_timeline_event(ev, rid.as_str(), Some(&item_id), me)?;

            // Room view hides thread replies.
            if mapped.thread_root_event_id.is_some() {
                return None;
            }
            Some(())
        })
        .count()
}

pub(crate) fn map_timeline_item(
    item: &Arc<TimelineItem>,
    rid: &OwnedRoomId,
    tl: &Arc<Timeline>,
    me: &str,
) -> Option<MessageEvent> {
    let ev = item.as_event()?;
    fetch_reply_if_needed(ev, tl);
    map_timeline_event(ev, rid.as_str(), Some(&item.unique_id().0.to_string()), me)
}

pub fn map_timeline_items_to_events(
    items: &Vector<Arc<TimelineItem>>,
    rid: &OwnedRoomId,
    tl: &Arc<Timeline>,
    me: &str,
) -> Vec<MessageEvent> {
    items
        .iter()
        .filter_map(|it| {
            it.as_event().and_then(|ei| {
                fetch_reply_if_needed(ei, tl);
                map_timeline_event(ei, rid.as_str(), Some(&it.unique_id().0.to_string()), me)
            })
        })
        .collect()
}

// Kept for potential future callers that need a filled snapshot on demand.
#[allow(dead_code)]
pub(crate) async fn emit_timeline_reset_filled(
    obs: &Arc<dyn TimelineObserver>,
    tl: &Arc<Timeline>,
    rid: &OwnedRoomId,
    me: &str,
) {
    let items = tl.items().await;
    let mapped = map_timeline_items_to_events(&items, rid, tl, me);

    safe_call(|| obs.on_diff(TimelineDiffKind::Reset { values: mapped }));
}

async fn paginate_backwards_visible(
    tl: &Arc<Timeline>,
    rid: &OwnedRoomId,
    me: &str,
    want_more_visible: usize,
) -> Result<bool, FfiError> {
    const CHUNK: u16 = 20;
    const MAX_ROUNDS: u8 = 8;

    let before = count_visible_room_view(tl, rid, me).await;
    let target = before.saturating_add(want_more_visible);

    let mut hit_start = false;

    if want_more_visible == 0 {
        return Ok(false);
    }

    for _ in 0..MAX_ROUNDS {
        hit_start = tl.paginate_backwards(CHUNK).await.ffi()?;

        let after = count_visible_room_view(tl, rid, me).await;
        if after >= target || hit_start {
            break;
        }
    }

    Ok(hit_start)
}

fn classify_notification_kind_and_expiry(
    ev: &AnySyncTimelineEvent,
) -> (NotificationKind, Option<u64>) {
    use ruma::events::rtc::notification::NotificationType as RtcType;

    match ev {
        AnySyncTimelineEvent::MessageLike(m) => match m {
            AnySyncMessageLikeEvent::Reaction(_) => (NotificationKind::Reaction, None),
            AnySyncMessageLikeEvent::RtcNotification(rtc) => {
                if let Some(o) = rtc.as_original() {
                    let expires_at_ms: u64 = o
                        .content
                        .expiration_ts(o.origin_server_ts, None)
                        .get()
                        .into();

                    let kind = match o.content.notification_type {
                        RtcType::Ring => NotificationKind::CallRing,
                        _ => NotificationKind::CallNotify,
                    };
                    (kind, Some(expires_at_ms))
                } else {
                    (NotificationKind::CallNotify, None)
                }
            }
            AnySyncMessageLikeEvent::CallNotify(_) => (NotificationKind::CallNotify, None),
            AnySyncMessageLikeEvent::CallInvite(_) => (NotificationKind::CallInvite, None),
            _ => (NotificationKind::Message, None),
        },
        AnySyncTimelineEvent::State(ev) => {
            if is_live_location_start(ev) {
                (NotificationKind::Message, None)
            } else {
                (NotificationKind::StateEvent, None)
            }
        }
    }
}

fn notification_text(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(text) if !text.trim().is_empty() => Some(text.clone()),
        serde_json::Value::Object(map) => [
            "body",
            "question",
            "text",
            "m.text",
            "org.matrix.msc1767.text",
            "org.matrix.msc1767.message",
            "org.matrix.msc1767.emote",
            "org.matrix.msc3488.location",
            "org.matrix.msc3672.beacon",
            "description",
            "name",
            "filename",
            "topic",
        ]
        .iter()
        .find_map(|key| map.get(*key).and_then(notification_text)),
        _ => None,
    }
}

fn raw_notification_content(item: &NotificationItem) -> Option<serde_json::Value> {
    let raw = match &item.raw_event {
        matrix_sdk_ui::notification_client::RawNotificationEvent::Timeline(raw) => raw.json().get(),
        matrix_sdk_ui::notification_client::RawNotificationEvent::Invite(_) => return None,
    };
    let value: serde_json::Value = serde_json::from_str(raw).ok()?;
    value.get("content").cloned()
}

fn classify_notification_content(
    ev: &AnySyncTimelineEvent,
    item: &NotificationItem,
) -> NotificationContent {
    let content = raw_notification_content(item);

    fn text_at(content: &Option<serde_json::Value>, keys: &[&str]) -> Option<String> {
        let c = content.as_ref()?;
        keys.iter()
            .find_map(|k| c.get(*k).and_then(notification_text))
    }

    let AnySyncTimelineEvent::MessageLike(m) = ev else {
        let AnySyncTimelineEvent::State(state) = ev else {
            return NotificationContent::unknown();
        };
        if !is_live_location_start(state) {
            return NotificationContent::unknown();
        }
        return NotificationContent::location(String::new(), true);
    };

    match m {
        AnySyncMessageLikeEvent::RoomMessage(ev) => {
            let Some(orig) = ev.as_original() else {
                return NotificationContent::unknown();
            };
            let is_reply = is_reply_content(&orig.content);

            if let Some(attachment) =
                extract_attachment(&orig.content.msgtype, &orig.content.body)
            {
                let is_voice = attachment.is_voice.unwrap_or(false)
                    || matches!(
                        &orig.content.msgtype,
                        matrix_sdk::ruma::events::room::message::MessageType::Audio(c)
                            if c.voice.is_some()
                    );
                let mut attachment = attachment;
                attachment.is_voice = Some(is_voice);
                return NotificationContent::media(
                    &attachment,
                    reply_body(orig.content.body(), is_reply),
                );
            }

            if let matrix_sdk::ruma::events::room::message::MessageType::Location(loc) =
                &orig.content.msgtype
            {
                return NotificationContent::location(loc.geo_uri.clone(), false);
            }

            let formatted_body = match &orig.content.msgtype {
                matrix_sdk::ruma::events::room::message::MessageType::Text(c) => {
                    c.formatted.as_ref().map(|f| f.body.clone())
                }
                matrix_sdk::ruma::events::room::message::MessageType::Notice(c) => {
                    c.formatted.as_ref().map(|f| f.body.clone())
                }
                matrix_sdk::ruma::events::room::message::MessageType::Emote(c) => {
                    c.formatted.as_ref().map(|f| f.body.clone())
                }
                _ => None,
            };
            let formatted_body = if is_reply {
                formatted_body.map(|html| strip_reply_fallback_html(&html))
            } else {
                formatted_body
            };

            NotificationContent::text(reply_body(orig.content.body(), is_reply), formatted_body)
        }
        AnySyncMessageLikeEvent::Reaction(ev) => {
            let Some(orig) = ev.as_original() else {
                return NotificationContent::unknown();
            };
            NotificationContent::reaction(orig.content.relates_to.key.as_str().to_owned())
        }
        AnySyncMessageLikeEvent::CallInvite(_) => NotificationContent::call(true),
        AnySyncMessageLikeEvent::CallNotify(_) | AnySyncMessageLikeEvent::RtcNotification(_) => {
            NotificationContent::call(false)
        }
        AnySyncMessageLikeEvent::PollStart(_) | AnySyncMessageLikeEvent::UnstablePollStart(_) => {
            NotificationContent::poll(
                text_at(
                    &content,
                    &[
                        "m.poll",
                        "m.poll.start",
                        "org.matrix.msc3381.poll.start",
                        "question",
                    ],
                )
                .unwrap_or_default(),
                false,
            )
        }
        AnySyncMessageLikeEvent::PollEnd(_) | AnySyncMessageLikeEvent::UnstablePollEnd(_) => {
            NotificationContent::poll(
                text_at(
                    &content,
                    &[
                        "m.poll",
                        "m.poll.end",
                        "org.matrix.msc3381.poll.end",
                        "question",
                    ],
                )
                .unwrap_or_default(),
                true,
            )
        }
        AnySyncMessageLikeEvent::Sticker(ev) => {
            let Some(orig) = ev.as_original() else {
                return NotificationContent::unknown();
            };
            NotificationContent::sticker(&extract_sticker(&orig.content))
        }
        // MSC3489. The catch-all probe below cannot tell a beacon from a plain
        // location: a beacon carries its coordinates under
        // "org.matrix.msc3488.location" and has no "m.beacon" key of its own, so
        // the flag it derives always came out false and live location announced
        // itself as a one-off location share.
        AnySyncMessageLikeEvent::Beacon(ev) => {
            let Some(orig) = ev.as_original() else {
                return NotificationContent::unknown();
            };
            NotificationContent::location(orig.content.location.uri.to_owned(), true)
        }
        _ => {
            let geo_uri = text_at(&content, &["m.location", "org.matrix.msc3488.location"]);
            if geo_uri.is_some() {
                return NotificationContent::location(geo_uri.unwrap_or_default(), false);
            }
            NotificationContent::unknown()
        }
    }
}

fn notification_thread_id(item: &NotificationItem) -> Option<String> {
    let content = raw_notification_content(item)?;
    let relates = content.get("m.relates_to")?;
    if relates.get("rel_type")?.as_str()? != "m.thread" {
        return None;
    }
    relates.get("event_id")?.as_str().map(ToOwned::to_owned)
}

pub fn map_notification_item_to_rendered(
    rid: &ruma::OwnedRoomId,
    eid: &ruma::OwnedEventId,
    item: &NotificationItem,
    call_is_audio: Option<bool>,
) -> Option<RenderedNotification> {
    let room_name = item.room_computed_display_name.clone();
    let sender_user_id = item.event.sender().to_string();
    let ts_ms: u64 = notification_event_ts_ms(&item.event);
    let is_dm = item.is_direct_message_room;

    let mut sender = item
        .sender_display_name
        .clone()
        .unwrap_or_else(|| item.event.sender().localpart().to_string());

    let mut kind = NotificationKind::Message;
    let mut expires_at_ms: Option<u64> = None;
    let mut content = NotificationContent::unknown();

    if let NotificationEvent::Timeline(tl) = &item.event {
        let ev = tl.as_ref();

        if should_filter_notification_event(ev) {
            return None;
        }

        let (k, exp) = classify_notification_kind_and_expiry(ev);
        kind = k;
        expires_at_ms = exp;

        content = classify_notification_content(ev, item);
    }

    if let NotificationEvent::Invite(invite) = &item.event {
        kind = NotificationKind::Invite;
        sender = item
            .sender_display_name
            .clone()
            .unwrap_or_else(|| invite.sender.to_string());
        content = NotificationContent::invite();
    }

    Some(RenderedNotification {
        room_id: rid.to_string(),
        event_id: eid.to_string(),
        room_name,
        sender,
        sender_user_id,
        content,
        is_noisy: item.is_noisy.unwrap_or(false),
        has_mention: item.has_mention.unwrap_or(false),
        is_dm,
        ts_ms,
        kind,
        call_is_audio,
        thread_id: notification_thread_id(item),
        expires_at_ms,
        sender_avatar_url: item.sender_avatar_url.clone(),
        room_avatar_url: item.room_avatar_url.clone(),
    })
}

fn notification_event_ts_ms(ev: &NotificationEvent) -> u64 {
    match ev {
        NotificationEvent::Timeline(timeline_ev) => timeline_ev.origin_server_ts().get().into(),
        NotificationEvent::Invite(_) => now_ms(),
    }
}

pub struct ElementCallCapabilitiesProvider {}
impl CapabilitiesProvider for ElementCallCapabilitiesProvider {
    fn acquire_capabilities(
        &self,
        requested: Capabilities,
    ) -> impl Future<Output = Capabilities> + Send {
        async move { requested }
    }
}

#[cfg(test)]
mod media_cache_naming_tests {
    use super::download_cache_file;
    use std::path::Path;

    #[test]
    fn different_media_never_share_a_cache_path() {
        let dir = Path::new("/cache");
        let first = download_cache_file(dir, "mxc://server/a", Some("sticker.bin"), "sticker.bin");
        let second = download_cache_file(dir, "mxc://server/b", Some("sticker.bin"), "sticker.bin");
        assert_ne!(first, second);
    }

    #[test]
    fn one_media_keeps_one_cache_path() {
        let dir = Path::new("/cache");
        let first = download_cache_file(dir, "mxc://server/a", None, "sticker.bin");
        let again = download_cache_file(dir, "mxc://server/a", None, "sticker.bin");
        assert_eq!(first, again);
    }
}

#[cfg(test)]
mod reply_fallback_tests {
    use super::{reply_body, strip_reply_fallback_html};

    #[test]
    fn edited_reply_fallback_is_removed() {
        let html = "<mx-reply><blockquote><a href=\"https://matrix.to/#/!r/$e?via=x\">In reply to</a> <a href=\"https://matrix.to/#/@a:b\">A</a><br>quoted</blockquote></mx-reply>answer";
        assert_eq!(strip_reply_fallback_html(html), "answer");
    }

    #[test]
    fn stacked_reply_fallback_is_removed() {
        let html = "<mx-reply><blockquote>In reply to</blockquote></mx-reply><mx-reply><blockquote>In reply to</blockquote></mx-reply>answer";
        assert_eq!(strip_reply_fallback_html(html), "answer");
    }

    #[test]
    fn localized_wrapped_fallback_is_removed() {
        let html = "<mx-reply><blockquote><a href=\"https://matrix.to/#/!r/$e\">Als Antwort auf</a><br>zitiert</blockquote></mx-reply>antwort";
        assert_eq!(strip_reply_fallback_html(html), "antwort");
    }

    #[test]
    fn sanitized_edit_fallback_is_removed() {
        use matrix_sdk::ruma::events::room::message::{MessageType, RoomMessageEventContent};
        use matrix_sdk::ruma::html::{HtmlSanitizerMode, RemoveReplyFallback};

        let mut content: RoomMessageEventContent = serde_json::from_value(serde_json::json!({
            "msgtype": "m.text",
            "body": "> <@a101.b202:matrix.org> quoted\n\nanswer",
            "format": "org.matrix.custom.html",
            "formatted_body": "<mx-reply><blockquote><a href=\"https://matrix.to/#/!r/$e\">In reply to</a> <a href=\"https://matrix.to/#/@a101.b202:matrix.org\">A101</a><br />quoted</blockquote></mx-reply>answer"
        }))
        .unwrap();

        content.sanitize(HtmlSanitizerMode::Compat, RemoveReplyFallback::No);

        let MessageType::Text(text) = &content.msgtype else {
            panic!("expected a text message");
        };
        let html = &text.formatted.as_ref().unwrap().body;
        assert_eq!(strip_reply_fallback_html(html), "answer");
    }

    #[test]
    fn nested_blockquote_fallback_is_removed() {
        let html = "<blockquote><a href=\"https://matrix.to/#/!r/$e\">In reply to</a><br><blockquote>older</blockquote></blockquote>answer";
        assert_eq!(strip_reply_fallback_html(html), "answer");
    }

    #[test]
    fn user_blockquote_is_kept() {
        let html = "<blockquote>quoted</blockquote>answer";
        assert_eq!(strip_reply_fallback_html(html), html);
    }

    #[test]
    fn quote_is_kept_for_non_replies() {
        let body = "> quoted\nanswer";
        assert_eq!(reply_body(body, false), body);
    }

    #[test]
    fn fallback_is_removed_for_replies() {
        let body = "> <@a:b> quoted\n> lines\n\nanswer";
        assert_eq!(reply_body(body, true), "answer");
    }
}

/// Options for opening (or probing) a local account session.
///
/// `account_id` keeps per-account store data isolated under
/// `<base_store_dir>/accounts/<id>`. An id starting with `probe_` builds a
/// temporary session used by the login probes and never touches the on-disk
/// session state.
pub struct OpenAccount {
    pub core: Arc<CoreClient>,
    pub store_dir: PathBuf,
}

pub async fn open_account(
    homeserver_url: &str,
    base_store_dir: &str,
    account_id: Option<&str>,
    proxy: Option<&str>,
    enable_share_history_on_invite: Option<bool>,
) -> Result<OpenAccount, FfiError> {
    platform::init_tracing();

    let raw = homeserver_url.trim();
    let server_name_or_url = if let Ok(url) = Url::parse(raw) {
        strip_matrix_path(url).to_string()
    } else {
        raw.to_owned()
    };

    let store_dir_path = if let Some(id) = account_id {
        PathBuf::from(base_store_dir).join("accounts").join(id)
    } else {
        PathBuf::from(base_store_dir)
    };

    let is_probe = account_id.is_some_and(|id| id.starts_with(PROBE_ACCOUNT_PREFIX));

    let use_direct_homeserver_url = !is_probe
        && platform::has_session_file(&store_dir_path)
        && platform::has_current_session_file(&store_dir_path);

    #[cfg(not(target_family = "wasm"))]
    if !is_probe {
        let _ = std::fs::create_dir_all(&store_dir_path);
        platform::restrict_to_owner(&store_dir_path);
    }

    if !is_probe {
        platform::sweep_probe_dirs(&store_dir_path);
    }

    // NOTE: for previous unsafe wipes
    #[cfg(not(target_family = "wasm"))]
    if !is_probe && let Some(parent) = store_dir_path.parent() {
        let prefix = store_dir_path
            .file_name()
            .map(|n| format!("{}.trash.", n.to_string_lossy()))
            .unwrap_or_default();
        if let Ok(entries) = std::fs::read_dir(parent) {
            for entry in entries.flatten() {
                let path = entry.path();
                if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                    if name.starts_with(&prefix) {
                        let _ = std::fs::remove_dir_all(&path);
                    }
                }
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    let search_idx = if is_probe {
        None
    } else {
        Some(
            platform::search_index_config(&store_dir_path)
                .ok_or_else(|| FfiError::Msg("failed to configure search index store".into()))?,
        )
    };

    #[cfg(not(target_arch = "wasm32"))]
    let sdk = {
        let mut builder = if use_direct_homeserver_url {
            SdkClient::builder().homeserver_url(server_name_or_url.clone())
        } else {
            SdkClient::builder().server_name_or_homeserver_url(server_name_or_url.clone())
        }
        .request_config(request_config(is_probe))
        .sliding_sync_version_builder(if use_direct_homeserver_url {
            matrix_sdk::sliding_sync::VersionBuilder::Unstable
        } else {
            matrix_sdk::sliding_sync::VersionBuilder::Discover
        })
        .with_encryption_settings(EncryptionSettings {
            auto_enable_cross_signing: true,
            auto_enable_backups: true,
            backup_download_strategy: BackupDownloadStrategy::OneShot,
            ..Default::default()
        })
        .dm_room_definition(matrix_sdk_base::DmRoomDefinition::TwoMembers)
        .handle_refresh_tokens();

        if let Some(idx) = search_idx {
            builder = builder
                .sqlite_store(&store_dir_path, None)
                .search_index_store(SearchIndexStoreKind::EncryptedDirectory(idx.dir, idx.key));
        }

        if let Some(proxy_url) = proxy {
            builder = builder.proxy(proxy_url);
        }

        if enable_share_history_on_invite.unwrap_or(true) {
            builder = builder.with_enable_share_history_on_invite(true);
        } else {
            builder = builder.with_enable_share_history_on_invite(false);
        }

        build_client(builder, is_probe).await?
    };

    #[cfg(target_arch = "wasm32")]
    let sdk = {
        let mut builder = if use_direct_homeserver_url {
            SdkClient::builder().homeserver_url(server_name_or_url.clone())
        } else {
            SdkClient::builder().server_name_or_homeserver_url(server_name_or_url.clone())
        }
        .request_config(request_config(is_probe))
        .sliding_sync_version_builder(if use_direct_homeserver_url {
            matrix_sdk::sliding_sync::VersionBuilder::Unstable
        } else {
            matrix_sdk::sliding_sync::VersionBuilder::Discover
        })
        .with_encryption_settings(EncryptionSettings {
            auto_enable_cross_signing: true,
            auto_enable_backups: true,
            backup_download_strategy: BackupDownloadStrategy::OneShot,
            ..Default::default()
        })
        .dm_room_definition(matrix_sdk_base::DmRoomDefinition::TwoMembers)
        .handle_refresh_tokens();
        if enable_share_history_on_invite.unwrap_or(true) {
            builder = builder.with_enable_share_history_on_invite(true);
        } else {
            builder = builder.with_enable_share_history_on_invite(false);
        }
        if !is_probe {
            builder = builder.indexeddb_store(&store_dir_path.to_string_lossy(), None);
        }
        build_client(builder, is_probe).await?
    };

    if !is_probe {
        let dir_save = store_dir_path.clone();
        let dir_reload = store_dir_path.clone();
        let _ = sdk.set_session_callbacks(
            Box::new(move |_client: matrix_sdk::Client| {
                let info = platform::load_session_sync(&dir_reload).ok_or_else(|| {
                    Box::<dyn std::error::Error + Send + Sync>::from("no stored session")
                })?;
                Ok(matrix_sdk::SessionTokens {
                    access_token: info.access_token,
                    refresh_token: info.refresh_token,
                })
            }),
            Box::new(move |client: matrix_sdk::Client| {
                let info = platform::session_info_from_client(&client).ok_or_else(|| {
                    Box::<dyn std::error::Error + Send + Sync>::from("no session to save")
                })?;
                platform::persist_session_sync(&dir_save, &info)
                    .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)?;
                Ok(())
            }),
        );
    }

    let core = Arc::new(CoreClient::new(sdk).await);
    Ok(OpenAccount {
        core,
        store_dir: store_dir_path,
    })
}

pub fn default_device_display_name() -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let nanos = web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map(|d| (d.as_nanos() as u64) ^ (d.as_secs() << 32))
        .unwrap_or(0x9E37_79B9_7F4A_7C15);
    let mut state = nanos ^ 0xA076_1D64_78BD_642F;
    let mut code = String::with_capacity(4);
    for _ in 0..4 {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        code.push(ALPHABET[(z & 31) as usize] as char);
    }
    #[cfg(target_family = "wasm")]
    let label = "Sages (Web";
    #[cfg(target_os = "android")]
    let label = "Sages (Android";
    #[cfg(all(not(target_family = "wasm"), not(target_os = "android")))]
    let label = "Sages (Desktop";
    format!("{label} - {code})")
}

/// Update the device's display name after a fresh login, when known.
pub async fn update_device_name(core: &CoreClient, device_name: Option<String>) {
    if let Some(name) = device_name
        && let Some(device_id) = core.sdk.device_id()
    {
        use matrix_sdk::ruma::api::client::device::update_device;
        let mut req = update_device::v3::Request::new(device_id.to_owned());
        req.display_name = Some(name);
        let _ = core.sdk.send(req).await;
    }
}

/// Persist the current session into the account store dir (called after login).
pub async fn persist_session(core: &CoreClient, store_dir: &std::path::Path) {
    platform::build_and_persist_session(&core.sdk, store_dir).await;
}

/// Everything that must happen after a successful login before the UI can
/// leave the sign-in screen. Mirrors the old FFI `finish_login_setup`.
pub async fn post_login_setup(core: &CoreClient, store_dir: &std::path::Path) {
    core.finish_authenticated_setup_common().await;
    platform::build_and_persist_session(&core.sdk, store_dir).await;
}

pub use platform::{
    LogLevel, StoredSession, TraceLogPacks, TracingConfiguration, has_session_file, init_logging,
    init_tracing, read_stored_session, remove_session_file,
};

/// Outcome of a session restore attempt at startup.
#[derive(Clone)]
pub enum RestoreOutcome {
    /// A session was found and activated. `user_id` comes from the stored
    /// session file, not the SDK.
    Restored { user_id: String },
    /// No usable session file exists; the user must sign in.
    NoSession,
    /// The stored session is invalid (expired/revoked token). The session
    /// file was removed so the next launch starts at the sign-in screen.
    Invalidated { message: String },
}

/// Reactivate the stored session for `store_dir`, mirroring the old FFI
/// restore path: load the session file, activate it on the SDK, then restart
/// e2ee/sync/event-cache. Non-auth failures (e.g. no network) keep the
/// session and proceed so sync can recover when connectivity returns.
pub async fn restore_session(core: &CoreClient, store_dir: &std::path::Path) -> RestoreOutcome {
    use matrix_sdk::authentication::matrix::MatrixSession;
    use matrix_sdk::authentication::oauth::{ClientId, OAuthSession, UserSession};
    use matrix_sdk::ruma::OwnedUserId;
    use matrix_sdk::{SessionMeta, SessionTokens};

    let Some(mut info) = platform::load_session(store_dir).await else {
        return RestoreOutcome::NoSession;
    };
    for attempt in 0..2 {
        let Ok(user_id) = info.user_id.parse::<OwnedUserId>() else {
            platform::remove_session_file(store_dir);
            return RestoreOutcome::Invalidated {
                message: "stored session is corrupt; sign in again".to_string(),
            };
        };
        let meta = SessionMeta {
            user_id,
            device_id: info.device_id.clone().into(),
        };
        let tokens = SessionTokens {
            access_token: info.access_token.clone(),
            refresh_token: info.refresh_token.clone(),
        };

        if info.auth_api == "oauth" && info.client_id.is_none() {
            warn!(
                "stored OAuth session for {} is missing client_id; removing it",
                info.user_id
            );
            platform::remove_session_file(store_dir);
            return RestoreOutcome::Invalidated {
                message: "stored OAuth session is invalid; sign in again".to_string(),
            };
        }

        let result = if info.auth_api == "oauth" {
            core.sdk
                .restore_session(OAuthSession {
                    client_id: ClientId::new(info.client_id.clone().unwrap()),
                    user: UserSession { meta, tokens },
                })
                .await
        } else {
            core.sdk
                .restore_session(MatrixSession { meta, tokens })
                .await
        };

        match result {
            Ok(()) => {
                tracing::info!("restore_session succeeded");
                core.finish_authenticated_setup_common().await;
                platform::build_and_persist_session(&core.sdk, store_dir).await;
                return RestoreOutcome::Restored {
                    user_id: info.user_id,
                };
            }
            Err(e) => {
                if is_hard_auth_error(&e) {
                    if attempt == 0
                        && let Some(fresh) = platform::load_session_sync(store_dir)
                        && (fresh.refresh_token != info.refresh_token
                            || fresh.access_token != info.access_token)
                    {
                        warn!(
                            "restore_session hard auth error but stored tokens changed; retrying once"
                        );
                        info = fresh;
                        continue;
                    }
                    warn!(
                        "restore_session failed with a hard auth error: {e:?}; removing session file"
                    );
                    platform::remove_session_file(store_dir);
                    return RestoreOutcome::Invalidated {
                        message: "session expired; sign in again".to_string(),
                    };
                }
                // Network or server problem: keep the session, start sync anyway;
                // the SDK retries and the room list fills in when reachable.
                warn!("restore_session failed transiently: {e:?}; continuing offline");
                core.ensure_sync_service().await;
                return RestoreOutcome::Restored {
                    user_id: info.user_id,
                };
            }
        }
    }
    RestoreOutcome::NoSession
}

/// Keep the stored session file fresh: persist on token refresh, drop the
/// session file on hard token invalidation. Runs until the SDK's session
/// stream closes. Mirrors the old FFI supervision task.
pub fn spawn_session_supervision(
    core: std::sync::Arc<CoreClient>,
    store_dir: std::path::PathBuf,
    generation: std::sync::Arc<std::sync::atomic::AtomicU64>,
) {
    let _ = crate::task_spawn::spawn_detached(async move {
        use std::sync::atomic::Ordering;
        let gen_at_spawn = generation.load(Ordering::SeqCst);
        let mut rx = core.sdk.subscribe_to_session_changes();
        loop {
            if generation.load(Ordering::SeqCst) != gen_at_spawn {
                break;
            }
            let event = tokio::select! {
                event = rx.recv() => event,
                _ = matrix_sdk::sleep::sleep(Duration::from_secs(30)) => continue,
            };
            if generation.load(Ordering::SeqCst) != gen_at_spawn {
                break;
            }
            match event {
                Ok(matrix_sdk::SessionChange::TokensRefreshed) => {
                    platform::build_and_persist_session(&core.sdk, &store_dir).await;
                }
                Ok(matrix_sdk::SessionChange::UnknownToken(info)) => {
                    if !info.soft_logout {
                        let current_refresh =
                            core.sdk.session_tokens().and_then(|t| t.refresh_token);
                        let stored_refresh =
                            platform::load_session_sync(&store_dir).and_then(|i| i.refresh_token);
                        let stale = match (&stored_refresh, &current_refresh) {
                            (Some(stored), Some(current)) => stored == current,
                            (None, None) => true,
                            (Some(_), None) => false,
                            (None, Some(_)) => true,
                        };
                        if stale {
                            warn!(
                                "hard token invalidation for {}; removing session file",
                                core.sdk
                                    .user_id()
                                    .map(|u| u.to_string())
                                    .unwrap_or_default()
                            );
                            platform::remove_session_file(&store_dir);
                        } else {
                            warn!(
                                "hard token invalidation but stored tokens were rotated by another tab; keeping session file"
                            );
                        }
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                    warn!(
                        skipped,
                        "session-change updates lagged; re-persisting current session"
                    );
                    platform::build_and_persist_session(&core.sdk, &store_dir).await;
                }
                Err(e) => {
                    warn!("session-change subscription ended: {e:?}");
                    break;
                }
            }
        }
    });
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PasswordLoginKind {
    Username,
    Email,
    Phone,
}

/// Sign in with username/email/phone + password. Returns the login error from
/// the server on failure (already includes the SDK's message).
pub async fn password_login(
    core: &CoreClient,
    kind: PasswordLoginKind,
    identifier: &str,
    country: Option<&str>,
    password: &str,
    device_display_name: Option<&str>,
) -> Result<(), FfiError> {
    use matrix_sdk::ruma::api::client::uiaa::{
        EmailUserIdentifier, MatrixUserIdentifier, PhoneNumberUserIdentifier, UserIdentifier,
    };

    let trimmed = identifier.trim();
    if trimmed.is_empty() {
        return Err(FfiError::Msg("enter your user id".to_string()));
    }
    let device_name = device_display_name
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(default_device_display_name);
    let builder = match kind {
        PasswordLoginKind::Username => core
            .sdk
            .matrix_auth()
            .login_username(trimmed, password)
            .initial_device_display_name(&device_name),
        PasswordLoginKind::Email => core
            .sdk
            .matrix_auth()
            .login_identifier(
                UserIdentifier::Email(EmailUserIdentifier::new(trimmed.to_string())),
                password,
            )
            .initial_device_display_name(&device_name),
        PasswordLoginKind::Phone => {
            let country = country
                .map(str::trim)
                .map(str::to_uppercase)
                .filter(|c| c.len() == 2 && c.chars().all(|ch| ch.is_ascii_alphabetic()))
                .ok_or_else(|| FfiError::Msg("enter a 2-letter country code".to_string()))?;
            core.sdk
                .matrix_auth()
                .login_identifier(
                    UserIdentifier::PhoneNumber(PhoneNumberUserIdentifier::new(
                        country,
                        trimmed.to_string(),
                    )),
                    password,
                )
                .initial_device_display_name(&device_name)
        }
    };
    let _ = MatrixUserIdentifier::new; // keep import honest
    builder.send().await.ffi()?;
    Ok(())
}

/// Probe a homeserver for supported login methods without creating a session.
///
/// Opens a throwaway probe account (wiped on the next `open_account`), asks
/// the server for its login flows and OAuth metadata, and reports what it
/// found. Mirrors the old `RustMatrixPort(isProbe = true)` probe the login
/// screen used.
#[cfg(target_family = "wasm")]
pub async fn probe_homeserver(
    homeserver_url: &str,
    _base_store_dir: &str,
    _proxy: Option<&str>,
) -> Result<HomeserverLoginDetails, FfiError> {
    let raw = homeserver_url.trim();
    let entered = if let Ok(url) = Url::parse(raw) {
        strip_matrix_path(url).to_string()
    } else {
        raw.to_owned()
    };
    let entered = entered.trim_end_matches('/');
    let base = if entered.starts_with("http://") || entered.starts_with("https://") {
        entered.to_owned()
    } else {
        format!("https://{entered}")
    };
    let client = reqwest::Client::new();
    let mut homeserver = base.clone();
    if let Ok(well_known) =
        probe_get_json(&client, &format!("{base}/.well-known/matrix/client")).await
        && let Some(delegated) = well_known
            .get(".m.homeserver")
            .and_then(|v| v.get("base_url"))
            .and_then(|v| v.as_str())
    {
        homeserver = delegated.trim_end_matches('/').to_owned();
    }
    let login = probe_get_json(&client, &format!("{homeserver}/_matrix/client/v3/login")).await?;
    let flows = login
        .get("flows")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let has = |t: &str| {
        flows
            .iter()
            .any(|f| f.get("type").and_then(|v| v.as_str()) == Some(t))
    };
    let supports_oauth =
        has("m.login.oauth") || probe_supports_oauth(&client, &homeserver, &base).await;
    let supports_qr_login = probe_supports_qr_login(&client, &homeserver).await;
    Ok(HomeserverLoginDetails {
        homeserver_url: homeserver,
        supports_oauth,
        supports_sso: has("m.login.sso"),
        supports_password: has("m.login.password"),
        supports_qr_login,
    })
}

#[cfg(target_family = "wasm")]
async fn probe_get_json(
    client: &reqwest::Client,
    url: &str,
) -> Result<serde_json::Value, FfiError> {
    let resp = tokio::select! {
        r = client.get(url).send() => r.map_err(|e| FfiError::Msg(e.to_string()))?,
        _ = matrix_sdk::sleep::sleep(Duration::from_secs(8)) => {
            return Err(FfiError::Msg("homeserver probe timed out".into()));
        }
    };
    if !resp.status().is_success() {
        return Err(FfiError::Msg(format!(
            "homeserver returned {}",
            resp.status()
        )));
    }
    resp.json().await.map_err(|e| FfiError::Msg(e.to_string()))
}

#[cfg(target_family = "wasm")]
async fn probe_supports_qr_login(client: &reqwest::Client, homeserver: &str) -> bool {
    probe_get_json(
        client,
        &format!("{homeserver}/_matrix/client/unstable/io.element.msc4388/rendezvous"),
    )
    .await
    .map(|v| {
        v.get("create_available")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    })
    .unwrap_or(false)
}

#[cfg(target_family = "wasm")]
async fn probe_supports_oauth(client: &reqwest::Client, homeserver: &str, entered: &str) -> bool {
    let mut urls = vec![
        format!("{homeserver}/_matrix/client/v1/auth_metadata"),
        format!("{homeserver}/_matrix/client/unstable/org.matrix.msc2965/auth_metadata"),
        format!("{homeserver}/.well-known/openid-configuration"),
    ];
    if entered != homeserver {
        urls.push(format!("{entered}/_matrix/client/v1/auth_metadata"));
        urls.push(format!("{entered}/.well-known/openid-configuration"));
    }
    for url in urls {
        if let Ok(metadata) = probe_get_json(client, &url).await
            && metadata.get("authorization_endpoint").is_some()
            && metadata.get("token_endpoint").is_some()
        {
            return true;
        }
    }
    false
}

#[cfg(not(target_family = "wasm"))]
pub async fn probe_homeserver(
    homeserver_url: &str,
    base_store_dir: &str,
    proxy: Option<&str>,
) -> Result<HomeserverLoginDetails, FfiError> {
    let probe_id = format!("{PROBE_ACCOUNT_PREFIX}{}", uuid::Uuid::new_v4().simple());
    let probe = open_account(homeserver_url, base_store_dir, Some(&probe_id), proxy, None).await?;
    let core = probe.core;

    let (supports_sso, supports_password) = match core.sdk.matrix_auth().get_login_types().await {
        Ok(resp) => {
            use matrix_sdk::ruma::api::client::session::get_login_types::v3::LoginType;
            (
                resp.flows.iter().any(|f| matches!(f, LoginType::Sso(_))),
                resp.flows
                    .iter()
                    .any(|f| matches!(f, LoginType::Password(_))),
            )
        }
        Err(e) => {
            warn!("get_login_types failed: {e:?}");
            (false, false)
        }
    };

    let supports_oauth = match core.sdk.oauth().server_metadata().await {
        Ok(_) => true,
        Err(e) => {
            if !e.is_not_supported() {
                warn!("OAuth discovery failed, treating as unsupported: {e:?}");
            }
            false
        }
    };

    let supports_qr_login = match core
        .sdk
        .oauth()
        .msc_4388_rendezvous_server_supported()
        .await
    {
        Ok(supported) => supported,
        Err(e) => {
            warn!("rendezvous discovery failed, treating as unsupported: {e:?}");
            false
        }
    };

    let homeserver = core.sdk.homeserver().to_string();
    Ok(HomeserverLoginDetails {
        homeserver_url: homeserver,
        supports_oauth,
        supports_sso,
        supports_password,
        supports_qr_login,
    })
}

/// Sign in with the homeserver's OAuth 2.0 flow via a loopback redirect.
///
/// Spawns a localhost HTTP server for the callback, opens the browser with
/// the authorization URL, and returns once the server receives the callback.
/// The caller must then run [`post_login_setup`].
#[cfg(not(target_family = "wasm"))]
pub async fn login_oauth_loopback(
    core: &CoreClient,
    device_name: Option<String>,
    open_url: impl FnOnce(String) -> std::io::Result<()> + Send + 'static,
) -> Result<(), FfiError> {
    use matrix_sdk::authentication::oauth::ClientRegistrationData;
    use matrix_sdk::utils::UrlOrQuery;
    use matrix_sdk::utils::local_server::{LocalServerBuilder, LocalServerIpAddress};

    let oauth = core.sdk.oauth();
    let (redirect_uri, server_handle) = LocalServerBuilder::new()
        .ip_address(LocalServerIpAddress::Localhostv4)
        .spawn()
        .await
        .ffi()?;
    let registration: ClientRegistrationData = sages_client_metadata(&redirect_uri).into();
    let auth_data = oauth
        .login(redirect_uri, None, Some(registration), None)
        .build()
        .await
        .ffi()?;
    open_url(auth_data.url.to_string())?;
    let callback_query = server_handle.await.or_ffi("No OAuth callback received")?;
    oauth
        .finish_login(UrlOrQuery::Query(callback_query.0))
        .await
        .ffi()?;
    update_device_name(core, device_name).await;
    Ok(())
}

/// Sign in with the homeserver's SSO flow.
///
/// Spawns a localhost HTTP server for the callback, opens `open_url` with the
/// authorization URL, and returns once the server receives the callback. The
/// caller must then run [`post_login_setup`] and persist the session.
#[cfg(target_family = "wasm")]
pub async fn login_sso_loopback(
    _core: &CoreClient,
    _open_url: impl FnOnce(String) -> std::io::Result<()> + 'static,
) -> Result<(), FfiError> {
    Err(FfiError::Msg(
        "SSO loopback sign-in is not available on the web".into(),
    ))
}

#[cfg(not(target_family = "wasm"))]
pub async fn login_sso_loopback(
    core: &CoreClient,
    open_url: impl FnOnce(String) -> std::io::Result<()> + Send + 'static,
) -> Result<(), FfiError> {
    use matrix_sdk::utils::local_server::{LocalServerBuilder, LocalServerIpAddress};

    core.sdk
        .matrix_auth()
        .login_sso(move |sso_url: String| async move {
            open_url(sso_url).map_err(matrix_sdk::Error::from)
        })
        .server_builder(LocalServerBuilder::new().ip_address(LocalServerIpAddress::Localhostv4))
        .initial_device_display_name(&default_device_display_name())
        .send()
        .await
        .ffi()?;
    Ok(())
}

pub async fn oauth_browser_url(
    core: &CoreClient,
    redirect: Url,
) -> Result<(String, String), FfiError> {
    let registration = sages_client_metadata(&redirect).into();
    let auth = core
        .sdk
        .oauth()
        .login(redirect, None, Some(registration), None)
        .build()
        .await
        .ffi()?;
    Ok((auth.url.to_string(), auth.state.secret().to_owned()))
}

pub async fn finish_oauth_callback(
    core: &CoreClient,
    callback: Url,
    device_name: Option<String>,
) -> Result<(), FfiError> {
    core.sdk
        .oauth()
        .finish_login(matrix_sdk::utils::UrlOrQuery::Url(callback))
        .await
        .ffi()?;
    update_device_name(core, device_name).await;
    Ok(())
}

#[cfg(target_os = "android")]
pub async fn finish_oauth_browser(core: &CoreClient, callback: Url) -> Result<(), FfiError> {
    finish_oauth_callback(core, callback, Some(default_device_display_name())).await
}

#[cfg(target_os = "android")]
pub async fn sso_browser_url(
    core: &CoreClient,
    redirect: &Url,
    idp_id: Option<&str>,
) -> Result<String, FfiError> {
    core.sdk
        .matrix_auth()
        .get_sso_login_url(redirect.as_str(), idp_id)
        .await
        .ffi()
}

#[cfg(target_os = "android")]
pub async fn finish_sso_browser(core: &CoreClient, callback: Url) -> Result<(), FfiError> {
    core.sdk
        .matrix_auth()
        .login_with_sso_callback(matrix_sdk::utils::UrlOrQuery::Url(callback))
        .ffi()?
        .initial_device_display_name(&default_device_display_name())
        .await
        .ffi()?;
    Ok(())
}

#[cfg(test)]
mod delayed_event_tests {
    use super::delay_id_of;

    #[test]
    fn reads_the_msc4140_delay_id_from_unsigned() {
        let raw = r#"{"event_id":"$e","unsigned":{"org.matrix.msc4140.delay_id":"delay-1"}}"#;
        assert_eq!(delay_id_of(raw).as_deref(), Some("delay-1"));
        let unstable = r#"{"event_id":"$e","unsigned":{"delay_id":"delay-2"}}"#;
        assert_eq!(delay_id_of(unstable).as_deref(), Some("delay-2"));
        assert_eq!(delay_id_of(r#"{"event_id":"$e"}"#), None);
    }
}
