use std::{
    path::Path,
    sync::{Arc, atomic::AtomicU64},
};

use sages_core::{PushTarget, driver::SessionGuard};

use crate::notifications::{Notifications, Push};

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

fn owner<'a>(
    push: &Push,
    primary: Option<&'a (
        String,
        Arc<sages_core::CoreClient>,
        SessionGuard,
        Arc<Notifications>,
    )>,
    others: &'a [AccountSession],
) -> Option<(
    &'a str,
    Arc<sages_core::CoreClient>,
    SessionGuard,
    Arc<Notifications>,
)> {
    let room = match push {
        Push::Event(room, _)
        | Push::Counts {
            room: Some(room), ..
        } => Some(room.as_str()),
        _ => None,
    };
    if let Some(room) = room {
        if let Some((id, core, guard, notifications)) = primary
            && core.has_joined_room(room)
        {
            return Some((
                id.clone(),
                core.clone(),
                guard.clone(),
                notifications.clone(),
            ));
        }
        if let Some(session) = others.iter().find(|s| s.core.has_joined_room(room)) {
            return Some((
                session.id.clone(),
                session.core.clone(),
                session.guard.clone(),
                session.notifications.clone(),
            ));
        }
    }
    if let Some((id, core, guard, notifications)) = primary {
        return Some((
            id.clone(),
            core.clone(),
            guard.clone(),
            notifications.clone(),
        ));
    }
    others.first().map(|session| {
        (
            session.id.clone(),
            session.core.clone(),
            session.guard.clone(),
            session.notifications.clone(),
        )
    })
}

pub(crate) fn dispatch(
    raw: &str,
    primary: Option<&(
        String,
        Arc<sages_core::CoreClient>,
        SessionGuard,
        Arc<Notifications>,
    )>,
    others: &[AccountSession],
) {
    for push in crate::notifications::parse(raw) {
        let Some((id, core, guard, notifications)) = owner(&push, primary, others) else {
            continue;
        };
        let session = (id, core);
        notifications.receive_background(&session, &guard, push);
    }
}

pub(crate) fn dispatch_others(raw: &str, others: &[AccountSession]) {
    for push in crate::notifications::parse(raw) {
        let room = match &push {
            Push::Event(room, _)
            | Push::Counts {
                room: Some(room), ..
            } => room.as_str(),
            _ => continue,
        };
        if let Some(session) = others.iter().find(|s| s.core.has_joined_room(room)) {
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
    for session in sessions {
        let core = session.core.clone();
        let account = session.id.clone();
        let (language, device) = (language.clone(), device.clone());
        crate::store::spawn_detached(async move {
            if let Err(error) = core
                .register_pusher(
                    PushTarget::UnifiedPush(endpoint.to_owned()),
                    account,
                    device,
                    language,
                )
                .await
            {
                log::warn!("background push endpoint registration failed: {error}");
            }
        });
    }
}
