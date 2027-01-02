use base64::Engine as Base64Engine;
use sages_protocol::ProtocolError;

pub fn sanitize_file_name(raw: Option<&str>) -> String {
    let base = raw
        .unwrap_or("")
        .rsplit(['/', '\\', ':'])
        .next()
        .unwrap_or("");
    let cleaned: String = base
        .chars()
        .map(|ch| {
            let code = ch as u32;
            if ch == '"' || ch == '\\' || code < 0x20 || code == 0x7f || code > 0x7e {
                '_'
            } else {
                ch
            }
        })
        .collect();
    let cleaned = cleaned.trim();
    if cleaned.is_empty() {
        "file".to_owned()
    } else {
        cleaned.to_owned()
    }
}

pub async fn upload(
    upload_url: &str,
    username: Option<&str>,
    password: Option<&str>,
    file_name: Option<&str>,
    mime: Option<&str>,
    bytes: Vec<u8>,
    connection_uses_tls: bool,
) -> Result<String, ProtocolError> {
    let base = reqwest::Url::parse(upload_url)
        .map_err(|error| ProtocolError::Invalid(format!("invalid filehost URL: {error}")))?;
    match base.scheme() {
        "https" => {}
        "http" if connection_uses_tls => {
            return Err(ProtocolError::Invalid(
                "refusing plaintext http:// filehost on a TLS connection".to_owned(),
            ));
        }
        "http" => {}
        other => {
            return Err(ProtocolError::Invalid(format!(
                "unsupported filehost URL scheme: {other}"
            )));
        }
    }
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|error| ProtocolError::Transport(error.to_string()))?;
    let mut request = client
        .post(base.clone())
        .header(
            reqwest::header::CONTENT_TYPE,
            mime.filter(|mime| !mime.trim().is_empty())
                .unwrap_or("application/octet-stream"),
        )
        .header(
            reqwest::header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{}\"", sanitize_file_name(file_name)),
        )
        .body(bytes);
    if let (Some(user), Some(pass)) = (username, password)
        && !user.is_empty()
    {
        let cred = base64::engine::general_purpose::STANDARD.encode(format!("{user}:{pass}"));
        request = request.header(reqwest::header::AUTHORIZATION, format!("Basic {cred}"));
    }
    let response = request
        .send()
        .await
        .map_err(|error| ProtocolError::Transport(error.to_string()))?;
    let status = response.status();
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        return Err(ProtocolError::Auth(
            if username.is_none() || password.is_none() {
                "upload rejected: authentication required".to_owned()
            } else {
                "upload rejected: authentication failed".to_owned()
            },
        ));
    }
    if status == reqwest::StatusCode::PAYLOAD_TOO_LARGE {
        return Err(ProtocolError::Invalid(
            "upload rejected: file too large for this server".to_owned(),
        ));
    }
    if status.is_redirection() {
        let target = response
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("");
        return Err(ProtocolError::Invalid(format!(
            "upload failed: server redirected to {target} (HTTP {}); set the filehost URL to that address",
            status.as_u16()
        )));
    }
    if !status.is_success() {
        return Err(ProtocolError::Transport(format!(
            "upload failed: HTTP {}",
            status.as_u16()
        )));
    }
    let location = response
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|value| value.to_str().ok())
        .ok_or_else(|| {
            ProtocolError::Invalid(
                "upload succeeded but the server sent no Location header".to_owned(),
            )
        })?;
    let resolved = base
        .join(location)
        .map_err(|error| ProtocolError::Invalid(format!("unparsable Location header: {error}")))?;
    if !matches!(resolved.scheme(), "http" | "https") {
        return Err(ProtocolError::Invalid(format!(
            "server returned a file URL with unsupported scheme {}",
            resolved.scheme()
        )));
    }
    if connection_uses_tls && resolved.scheme() == "http" {
        return Err(ProtocolError::Invalid(
            "server returned a plaintext http:// file URL on a TLS connection".to_owned(),
        ));
    }
    Ok(resolved.to_string())
}

pub async fn download(url: &str, path: &str) -> Result<(), ProtocolError> {
    let parsed = reqwest::Url::parse(url)
        .map_err(|error| ProtocolError::Invalid(format!("invalid media URL: {error}")))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(ProtocolError::Invalid(format!(
            "unsupported media URL scheme: {}",
            parsed.scheme()
        )));
    }
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|error| ProtocolError::Transport(error.to_string()))?;
    let response = client
        .get(parsed)
        .send()
        .await
        .map_err(|error| ProtocolError::Transport(error.to_string()))?;
    if !response.status().is_success() {
        return Err(ProtocolError::Transport(format!(
            "download failed: HTTP {}",
            response.status().as_u16()
        )));
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|error| ProtocolError::Transport(error.to_string()))?;
    std::fs::write(path, bytes.as_ref())
        .map_err(|error| ProtocolError::Transport(error.to_string()))
}
