use std::{
    path::Path,
    sync::{Arc, atomic::AtomicU64},
};

use sages_core::{PushTarget, driver::SessionGuard};

use crate::notifications::Notifications;

pub(crate) struct AccountSession {
    pub id: String,
    pub core: Arc<sages_core::CoreClient>,
    pub guard: SessionGuard,
    pub notifications: Arc<Notifications>,
}

pub(crate) async fn restore(
    base: &Path,
    skip: Option<&str>,
    generation: u64,
) -> Vec<AccountSession> {
    let accounts = crate::accounts::load_accounts(base);
    let base_str = base.to_string_lossy();
    let mut sessions = Vec::new();
    for stored in &accounts.accounts {
        if !stored.token_valid || Some(stored.id.as_str()) == skip {
            continue;
        }
        let Ok(open) = sages_core::open_account(
            &stored.homeserver,
            base_str.as_ref(),
            Some(&stored.id),
            None,
            Some(stored.share_history_on_invite),
        )
        .await
        else {
            continue;
        };
        if !matches!(
            sages_core::restore_session(&open.core, &open.store_dir).await,
            sages_core::RestoreOutcome::Restored { .. }
        ) {
            continue;
        }
        sessions.push(AccountSession {
            id: stored.id.clone(),
            core: open.core,
            guard: SessionGuard::new(Arc::new(AtomicU64::new(generation)), generation),
            notifications: Arc::new(Notifications::default()),
        });
    }
    sessions
}

pub(crate) fn dispatch(
    raw: &str,
    primary: Option<&AccountSession>,
    others: &[AccountSession],
) {
    for (owner, push) in crate::notifications::parse_with_owner(raw) {
        let Some(session) = owner.as_deref().and_then(|id| {
            if primary.is_some_and(|p| p.id == id) {
                primary
            } else {
                others.iter().find(|s| s.id == id)
            }
        }) else {
            log::warn!("background push without a known owning account");
            continue;
        };
        session.notifications.receive_background(
            &(session.id.clone(), session.core.clone()),
            &session.guard,
            push,
        );
    }
}

pub(crate) fn dispatch_others(raw: &str, others: &[AccountSession]) {
    for (owner, push) in crate::notifications::parse_with_owner(raw) {
        let Some(id) = owner.as_deref() else {
            continue;
        };
        if let Some(session) = others.iter().find(|s| s.id == id) {
            session.notifications.receive_background(
                &(session.id.clone(), session.core.clone()),
                &session.guard,
                push,
            );
        }
    }
}

pub(crate) async fn register_endpoint(
    endpoint: &str,
    sessions: &[AccountSession],
    language: String,
    device: String,
) {
    let endpoint = endpoint.to_owned();
    for session in sessions {
        let core = session.core.clone();
        let account = session.id.clone();
        let endpoint = endpoint.clone();
        let (language, device) = (language.clone(), device.clone());
        crate::store::spawn_detached(async move {
            if let Err(error) = core
                .register_pusher(PushTarget::UnifiedPush(endpoint), account, device, language)
                .await
            {
                log::warn!("background push endpoint registration failed: {error}");
            }
        });
    }
}
