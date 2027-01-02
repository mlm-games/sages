use std::{cell::RefCell, future::Future, rc::Rc, sync::Arc};

use crossbeam_channel::{Receiver, TryRecvError};
use sages_core::{CoreClient, FfiError};

use crate::store::{Command, Store};

#[cfg(not(target_family = "wasm"))]
pub type SessionJob = Box<dyn FnOnce(Option<Arc<CoreClient>>) + Send>;
#[cfg(target_family = "wasm")]
pub type SessionJob = Box<dyn FnOnce(Option<Arc<CoreClient>>) + Send>;

pub struct Request<T> {
    pending: RefCell<Option<Receiver<Result<T, String>>>>,
    result: RefCell<Option<Result<Rc<T>, String>>>,
}

#[derive(Default)]
pub struct HistoryRequest {
    page: Request<sages_core::HistoryPage>,
    deadline: std::cell::Cell<Option<web_time::Instant>>,
}

impl HistoryRequest {
    pub fn start(&self, store: &Store, room: String, thread: Option<String>, count: u16) {
        if self.pending() {
            return;
        }
        if thread.is_none() && store.protocol_capabilities().is_some() {
            self.page.start(store, move |_core| async move {
                Ok(sages_core::HistoryPage {
                    has_more: false,
                    oldest_event_id: None,
                })
            });
            return;
        }
        self.page.start(store, move |client| async move {
            match thread {
                Some(root) => client.thread_history_page(room, root, count).await,
                None => client.room_history_page(room, count).await,
            }
        });
    }

    pub fn pending(&self) -> bool {
        self.page.pending() || self.deadline.get().is_some()
    }

    pub fn clear(&self) {
        self.page.clear();
        self.deadline.set(None);
    }

    pub fn take(&self, events: &[sages_core::MessageEvent]) -> Option<Result<bool, String>> {
        let result = self.page.value()?;
        if let Ok(page) = &result
            && let Some(id) = &page.oldest_event_id
            && !events.iter().any(|event| &event.event_id == id)
        {
            let now = web_time::Instant::now();
            let until = self
                .deadline
                .get()
                .unwrap_or_else(|| now + web_time::Duration::from_secs(10));
            if now < until {
                self.deadline.set(Some(until));
                repose_core::timer::scoped_delay_with_key(
                    until,
                    until - now,
                    repose_core::request_frame,
                );
                return None;
            }
        }
        self.clear();
        Some(result.map(|page| page.has_more))
    }
}

impl<T: Send + 'static> Default for Request<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Send + 'static> Request<T> {
    pub fn new() -> Self {
        Self {
            pending: RefCell::new(None),
            result: RefCell::new(None),
        }
    }

    #[cfg(not(target_family = "wasm"))]
    pub fn start<F, Fut>(&self, store: &Store, task: F)
    where
        F: FnOnce(Arc<CoreClient>) -> Fut + Send + 'static,
        Fut: Future<Output = Result<T, FfiError>> + Send + 'static,
    {
        self.start_impl(store, task);
    }

    #[cfg(target_family = "wasm")]
    pub fn start<F, Fut>(&self, store: &Store, task: F)
    where
        F: FnOnce(Arc<CoreClient>) -> Fut + Send + 'static,
        Fut: Future<Output = Result<T, FfiError>> + 'static,
    {
        self.start_impl(store, task);
    }

    #[cfg(not(target_family = "wasm"))]
    fn start_impl<F, Fut>(&self, store: &Store, task: F)
    where
        F: FnOnce(Arc<CoreClient>) -> Fut + Send + 'static,
        Fut: Future<Output = Result<T, FfiError>> + Send + 'static,
    {
        self.start_spawn_body(store, task);
    }

    #[cfg(target_family = "wasm")]
    fn start_impl<F, Fut>(&self, store: &Store, task: F)
    where
        F: FnOnce(Arc<CoreClient>) -> Fut + Send + 'static,
        Fut: Future<Output = Result<T, FfiError>> + 'static,
    {
        self.start_spawn_body(store, task);
    }

    #[cfg(not(target_family = "wasm"))]
    fn start_spawn_body<F, Fut>(&self, store: &Store, task: F)
    where
        F: FnOnce(Arc<CoreClient>) -> Fut + Send + 'static,
        Fut: Future<Output = Result<T, FfiError>> + Send + 'static,
    {
        let (tx, rx) = crossbeam_channel::bounded(1);
        *self.pending.borrow_mut() = Some(rx);
        self.result.borrow_mut().take();
        let _ = store
            .commands
            .send(Command::SessionJob(Box::new(move |client| {
                let task = task;
                crate::store::spawn_detached(async move {
                    let result = match client {
                        Some(client) => task(client).await.map_err(|e| e.to_string()),
                        None => Err(crate::l10n::text("no_connection")),
                    };
                    if tx.send(result).is_ok() {
                        crate::platform::wake_event_loop();
                    }
                });
            })));
        repose_core::request_frame();
    }

    #[cfg(target_family = "wasm")]
    fn start_spawn_body<F, Fut>(&self, store: &Store, task: F)
    where
        F: FnOnce(Arc<CoreClient>) -> Fut + Send + 'static,
        Fut: Future<Output = Result<T, FfiError>> + 'static,
    {
        let (tx, rx) = crossbeam_channel::bounded(1);
        *self.pending.borrow_mut() = Some(rx);
        self.result.borrow_mut().take();
        let task = task;
        let _ = store
            .commands
            .send(Command::SessionJob(Box::new(move |client| {
                crate::store::spawn_detached(async move {
                    let result = match client {
                        Some(client) => task(client).await.map_err(|e| e.to_string()),
                        None => Err(crate::l10n::text("no_connection")),
                    };
                    if tx.send(result).is_ok() {
                        crate::platform::wake_event_loop();
                    }
                });
            })));
        repose_core::request_frame();
    }

    #[cfg(target_family = "wasm")]
    pub fn start_local(&self, task: impl Future<Output = Result<T, FfiError>> + 'static) {
        let (tx, rx) = crossbeam_channel::bounded(1);
        self.pending.replace(Some(rx));
        self.result.take();
        wasm_bindgen_futures::spawn_local(async move {
            if tx
                .send(task.await.map_err(|error| error.to_string()))
                .is_ok()
            {
                crate::platform::wake_event_loop();
            }
        });
        repose_core::request_frame();
    }

    pub fn value(&self) -> Option<Result<Rc<T>, String>> {
        let received = self.pending.borrow().as_ref().map(Receiver::try_recv);
        let result = match received {
            Some(Ok(value)) => Some(value.map(Rc::new)),
            Some(Err(TryRecvError::Disconnected)) => Some(Err(crate::l10n::text("no_connection"))),
            _ => None,
        };
        if let Some(result) = result {
            self.pending.borrow_mut().take();
            *self.result.borrow_mut() = Some(result);
        }
        self.result.borrow().clone()
    }

    pub fn take(&self) -> Option<Result<Rc<T>, String>> {
        let _ = self.value()?;
        self.result.borrow_mut().take()
    }

    pub fn clear(&self) {
        self.pending.borrow_mut().take();
        self.result.borrow_mut().take();
    }

    pub fn pending(&self) -> bool {
        self.pending.borrow().is_some()
    }
}
