use chat_transport::{Error, TransportBounds};

use crate::config::XmppConfig;

const NS_TLS: &str = "urn:ietf:params:xml:ns:xmpp-tls";

#[cfg_attr(not(target_family = "wasm"), async_trait::async_trait)]
#[cfg_attr(target_family = "wasm", async_trait::async_trait(?Send))]
pub trait XmppTransport: TransportBounds {
    async fn send(&mut self, xml: &str) -> Result<(), Error>;
    async fn recv(&mut self) -> Result<String, Error>;
    async fn restart(&mut self, domain: &str) -> Result<(), Error>;
}

#[cfg(not(target_family = "wasm"))]
pub async fn connect(config: &XmppConfig) -> Result<Box<dyn XmppTransport>, Error> {
    native::connect(config).await
}

#[cfg(target_arch = "wasm32")]
pub async fn connect(config: &XmppConfig) -> Result<Box<dyn XmppTransport>, Error> {
    wasm::connect(config).await
}

#[cfg(not(target_family = "wasm"))]
mod native {
    use chat_transport::{FramedTransport as _, connect_tcp, native::TcpTransport};

    use super::{Error, NS_TLS, XmppConfig, XmppTransport};
    use crate::xml;

    struct NativeXmpp {
        inner: TcpTransport,
    }

    #[async_trait::async_trait]
    impl XmppTransport for NativeXmpp {
        async fn send(&mut self, xml: &str) -> Result<(), Error> {
            self.inner.send_frame(xml).await
        }

        async fn recv(&mut self) -> Result<String, Error> {
            self.inner.recv_element().await
        }

        async fn restart(&mut self, domain: &str) -> Result<(), Error> {
            self.inner.clear_buffers();
            open_stream(&mut self.inner, domain).await
        }
    }

    pub async fn connect(config: &XmppConfig) -> Result<Box<dyn XmppTransport>, Error> {
        let domain = config.domain();
        let host = config.host.clone().unwrap_or_else(|| domain.clone());
        let port = config.port.unwrap_or(5222);
        let mut inner = connect_tcp(&host, port).await?;
        open_stream(&mut inner, &domain).await?;
        let features = inner.recv_element().await?;
        if has_tag(&features, "starttls") {
            inner
                .send_frame(&format!("<starttls xmlns='{NS_TLS}'/>"))
                .await?;
            let proceed = inner.recv_element().await?;
            if !has_tag(&proceed, "proceed") {
                return Err(Error::Transport("server refused STARTTLS".to_owned()));
            }
            inner = inner.upgrade_tls(&host).await?;
            inner.clear_buffers();
            open_stream(&mut inner, &domain).await?;
            let _ = inner.recv_element().await?;
        }
        Ok(Box::new(NativeXmpp { inner }))
    }

    async fn open_stream(inner: &mut TcpTransport, domain: &str) -> Result<(), Error> {
        inner
            .send_frame(&format!(
                "<stream:stream xmlns='jabber:client' xmlns:stream='http://etherx.jabber.org/streams' to='{}' version='1.0'>",
                xml::escape(domain)
            ))
            .await
    }

    fn has_tag(frame: &str, name: &str) -> bool {
        let Some(wrapped) = crate::xml::wrap_frame(frame) else {
            return false;
        };
        roxmltree::Document::parse(&wrapped)
            .is_ok_and(|doc| doc.descendants().any(|node| node.tag_name().name() == name))
    }
}

#[cfg(target_arch = "wasm32")]
mod wasm {
    use chat_transport::wasm::{WsTransport, fetch_text};
    use chat_transport::{FramedTransport as _, connect_ws};

    use super::{Error, XmppConfig, XmppTransport};
    use crate::xml;

    struct WasmXmpp {
        inner: WsTransport,
        domain: String,
    }

    #[async_trait::async_trait(?Send)]
    impl XmppTransport for WasmXmpp {
        async fn send(&mut self, xml: &str) -> Result<(), Error> {
            self.inner.send_frame(xml).await
        }

        async fn recv(&mut self) -> Result<String, Error> {
            self.inner.recv_frame().await
        }

        async fn restart(&mut self, _domain: &str) -> Result<(), Error> {
            self.inner.send_frame(&open_xml(&self.domain)).await?;
            loop {
                let frame = self.inner.recv_frame().await?;
                if frame.trim_start().starts_with("<open") {
                    return Ok(());
                }
                if frame.trim_start().starts_with("<close") {
                    return Err(Error::Transport("server closed XMPP stream".to_owned()));
                }
            }
        }
    }

    pub async fn connect(config: &XmppConfig) -> Result<Box<dyn XmppTransport>, Error> {
        let domain = config.domain();
        let url = match config.websocket.clone() {
            Some(url) => url,
            None => discover_websocket(&domain)
                .await
                .unwrap_or_else(|| format!("wss://{domain}:5281/xmpp-websocket")),
        };
        let mut inner = connect_ws(&url, "xmpp").await?;
        inner.send_frame(&open_xml(&domain)).await?;
        loop {
            let frame = inner.recv_frame().await?;
            if frame.trim_start().starts_with("<open") {
                break;
            }
            if frame.trim_start().starts_with("<close") {
                return Err(Error::Transport("server closed XMPP stream".to_owned()));
            }
        }
        Ok(Box::new(WasmXmpp { inner, domain }))
    }

    fn open_xml(domain: &str) -> String {
        format!(
            "<open xmlns='urn:ietf:params:xml:ns:xmpp-framing' to='{}' version='1.0'/>",
            xml::escape(domain)
        )
    }

    async fn discover_websocket(domain: &str) -> Option<String> {
        let text = fetch_text(&format!("https://{domain}/.well-known/host-meta"))
            .await
            .ok()?;
        let wrapped = format!(
            "<xrd:root xmlns:xrd='http://docs.oasis-open.org/ns/xri/xrd-1.0'>{text}</xrd:root>"
        );
        let doc = roxmltree::Document::parse(&wrapped).ok()?;
        let link = doc.descendants().find(|node| {
            node.tag_name().name() == "Link"
                && node.attribute("rel") == Some("urn:xmpp:alt-connections:websocket")
        })?;
        let href = link.attribute("href")?;
        href.starts_with("wss://").then(|| href.to_owned())
    }
}
