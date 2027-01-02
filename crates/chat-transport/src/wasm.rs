use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use wasm_bindgen::{JsCast, closure::Closure};
use wasm_bindgen_futures::JsFuture;
use web_sys::{CloseEvent, ErrorEvent, MessageEvent, WebSocket};

use crate::{Error, FramedTransport};

pub struct WsTransport {
    ws: WebSocket,
    frames: Arc<Mutex<VecDeque<String>>>,
    incoming: Arc<tokio::sync::Notify>,
    closed: Arc<AtomicBool>,
    _onopen: Closure<dyn FnMut()>,
    _onmessage: Closure<dyn FnMut(MessageEvent)>,
    _onerror: Closure<dyn FnMut(ErrorEvent)>,
    _onclose: Closure<dyn FnMut(CloseEvent)>,
}

impl WsTransport {
    pub async fn connect(url: &str, protocol: &str) -> Result<Self, Error> {
        let ws = WebSocket::new_with_str(url, protocol)
            .map_err(|_| Error::Transport("could not open WebSocket".to_owned()))?;
        let frames: Arc<Mutex<VecDeque<String>>> = Arc::new(Mutex::new(VecDeque::new()));
        let incoming = Arc::new(tokio::sync::Notify::new());
        let opened = Arc::new(tokio::sync::Notify::new());
        let closed = Arc::new(AtomicBool::new(false));

        let open_signal = opened.clone();
        let onopen = Closure::<dyn FnMut()>::wrap(Box::new(move || open_signal.notify_one()));
        let message_frames = frames.clone();
        let message_incoming = incoming.clone();
        let onmessage =
            Closure::<dyn FnMut(MessageEvent)>::wrap(Box::new(move |event: MessageEvent| {
                if let Some(text) = event.data().as_string() {
                    message_frames
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .push_back(text);
                    message_incoming.notify_one();
                }
            }));
        let error_signal = opened.clone();
        let onerror =
            Closure::<dyn FnMut(ErrorEvent)>::wrap(Box::new(move |_| error_signal.notify_one()));
        let close_signal = opened.clone();
        let close_frames = frames.clone();
        let close_incoming = incoming.clone();
        let close_flag = closed.clone();
        let onclose = Closure::<dyn FnMut(CloseEvent)>::wrap(Box::new(move |_| {
            close_flag.store(true, Ordering::SeqCst);
            close_frames
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .clear();
            close_incoming.notify_one();
            close_signal.notify_one();
        }));

        ws.set_onopen(Some(onopen.as_ref().unchecked_ref()));
        ws.set_onmessage(Some(onmessage.as_ref().unchecked_ref()));
        ws.set_onerror(Some(onerror.as_ref().unchecked_ref()));
        ws.set_onclose(Some(onclose.as_ref().unchecked_ref()));

        loop {
            match ws.ready_state() {
                WebSocket::OPEN => break,
                WebSocket::CLOSED | WebSocket::CLOSING => {
                    return Err(Error::Transport("WebSocket failed to open".to_owned()));
                }
                _ => opened.notified().await,
            }
        }
        Ok(Self {
            ws,
            frames,
            incoming,
            closed,
            _onopen: onopen,
            _onmessage: onmessage,
            _onerror: onerror,
            _onclose: onclose,
        })
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    pub fn close(&self) {
        self.ws.close();
    }
}

#[cfg_attr(target_family = "wasm", async_trait::async_trait(?Send))]
impl FramedTransport for WsTransport {
    async fn send_frame(&mut self, frame: &str) -> Result<(), Error> {
        self.ws
            .send_with_str(frame)
            .map_err(|_| Error::Transport("WebSocket send failed".to_owned()))
    }

    async fn recv_frame(&mut self) -> Result<String, Error> {
        loop {
            if let Some(frame) = self
                .frames
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .pop_front()
            {
                return Ok(frame);
            }
            if self.is_closed() {
                return Err(Error::Closed);
            }
            self.incoming.notified().await;
        }
    }
}

pub async fn fetch_text(url: &str) -> Result<String, Error> {
    let window = web_sys::window().ok_or_else(|| Error::Transport("no window".to_owned()))?;
    let response = JsFuture::from(window.fetch_with_str(url))
        .await
        .map_err(|_| Error::Transport(format!("fetch failed: {url}")))?;
    let response: web_sys::Response = response
        .dyn_into()
        .map_err(|_| Error::Transport("invalid fetch response".to_owned()))?;
    let text = JsFuture::from(
        response
            .text()
            .map_err(|_| Error::Transport("invalid response body".to_owned()))?,
    )
    .await
    .map_err(|_| Error::Transport("could not read response body".to_owned()))?
    .as_string()
    .ok_or_else(|| Error::Invalid("response was not UTF-8 text".to_owned()))?;
    Ok(text)
}
