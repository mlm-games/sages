use std::sync::Mutex;
use web_time::Duration;

use jni::{
    EnvUnowned,
    objects::{JClass, JString},
    sys::jboolean,
};
use sages_core::{CoreClient, FfiError};
use tokio::sync::oneshot;
use url::Url;

use crate::store::BrowserLogin;

const REDIRECT_SCHEME: &str = "com.github.mlm-games.sages";

struct CallbackAddress {
    redirect: Url,
    state: Option<String>,
}

struct BrowserReturn {
    attempt: uuid::Uuid,
    address: CallbackAddress,
    sender: oneshot::Sender<Url>,
}

static PENDING: Mutex<Option<BrowserReturn>> = Mutex::new(None);

impl CallbackAddress {
    fn matches_redirect(&self, callback: &Url) -> bool {
        let mut address = callback.clone();
        address.set_query(None);
        address.set_fragment(None);
        address == self.redirect
    }

    fn matches_attempt(&self, callback: &Url) -> bool {
        match &self.state {
            Some(state) => callback
                .query_pairs()
                .any(|(key, value)| key == "state" && value == *state),
            None => callback
                .query_pairs()
                .any(|(key, value)| key == "loginToken" && !value.is_empty()),
        }
    }
}

struct PendingCallback(uuid::Uuid);

impl Drop for PendingCallback {
    fn drop(&mut self) {
        let mut pending = PENDING.lock().unwrap_or_else(|error| error.into_inner());
        if pending
            .as_ref()
            .is_some_and(|request| request.attempt == self.0)
        {
            pending.take();
        }
    }
}

pub async fn sign_in(core: &CoreClient, method: BrowserLogin) -> Result<(), FfiError> {
    let attempt = uuid::Uuid::new_v4();
    let path = match method {
        BrowserLogin::OAuth => "oauth".to_owned(),
        BrowserLogin::Sso => format!("sso/{attempt}"),
    };
    let redirect =
        Url::parse(&format!("{REDIRECT_SCHEME}:/{path}")).expect("valid Android browser redirect");
    let (authorization, state) = match method {
        BrowserLogin::OAuth => {
            let (url, state) = sages_core::oauth_browser_url(core, redirect.clone()).await?;
            (url, Some(state))
        }
        BrowserLogin::Sso => (
            sages_core::sso_browser_url(core, &redirect, None).await?,
            None,
        ),
    };
    let address = CallbackAddress { redirect, state };
    let (sender, receiver) = oneshot::channel();
    PENDING
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .replace(BrowserReturn {
            attempt,
            address,
            sender,
        });
    let _pending = PendingCallback(attempt);
    super::open_url(&authorization)?;
    let callback = {
        use futures_util::FutureExt as _;
        let receiver_fut = receiver.fuse();
        futures_util::pin_mut!(receiver_fut);
        match futures_util::future::select(
            receiver_fut,
            Box::pin(matrix_sdk::sleep::sleep(Duration::from_secs(180))),
        )
        .await
        {
            futures_util::future::Either::Left((result, _)) => result,
            futures_util::future::Either::Right(((), _)) => {
                return Err(FfiError::Msg(
                    "The browser did not complete sign-in. Please try again.".into(),
                ));
            }
        }
    }
    .map_err(|_| FfiError::Msg("Browser sign-in was cancelled".into()))?;
    let result = match method {
        BrowserLogin::OAuth => sages_core::finish_oauth_browser(core, callback).await,
        BrowserLogin::Sso => sages_core::finish_sso_browser(core, callback).await,
    };
    if result.is_ok() {
        log::info!("browser sign-in authenticated");
    }
    result
}

#[unsafe(no_mangle)]
extern "system" fn Java_org_mlm_sages_AuthCallbackActivity_deliverCallback(
    mut env: EnvUnowned<'_>,
    _class: JClass<'_>,
    raw: JString<'_>,
) -> jboolean {
    env.with_env(|env| {
        let callback = raw
            .try_to_string(env)
            .ok()
            .and_then(|raw| Url::parse(&raw).ok());
        let accepted = callback.is_some_and(|mut callback| {
            callback.set_fragment(None);
            let mut pending = PENDING.lock().unwrap_or_else(|error| error.into_inner());
            let Some(request) = pending.as_ref() else {
                log::info!("ignored browser callback with no active attempt");
                return false;
            };
            if !request.address.matches_redirect(&callback) {
                log::warn!("ignored browser callback with an unexpected redirect address");
                return false;
            }
            if !request.address.matches_attempt(&callback) {
                log::warn!(
                    "ignored browser callback that did not match the active attempt; query present={}",
                    callback.query().is_some()
                );
                return false;
            }
            pending
                .take()
                .is_some_and(|request| request.sender.send(callback).is_ok())
        });
        if accepted {
            log::info!("accepted browser sign-in callback");
        }
        jni::errors::Result::Ok(accepted.into())
    })
    .resolve::<jni::errors::LogErrorAndDefault>()
}
