//! SASL PLAIN / EXTERNAL / SCRAM-SHA-256 payload helpers.
//!
//! SCRAM follows RFC 5802: client-first with a `n,,` GS2 header, server-first
//! salt/iteration parsing, and a client proof of `ClientKey XOR ClientSignature`.
//! Server signature verification is exposed so the pump can fail closed.

use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use hmac::{Hmac, Mac};
use pbkdf2::pbkdf2_hmac;
use sha2::{Digest, Sha256};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerFirst {
    pub nonce: String,
    pub salt: Vec<u8>,
    pub iterations: u32,
}

#[derive(Clone, PartialEq, Eq)]
pub struct ScramClient {
    pub authcid: String,
    password: String,
    nonce: String,
    client_first_bare: String,
}

impl ScramClient {
    pub fn new(
        authcid: impl Into<String>,
        password: impl Into<String>,
        nonce: impl Into<String>,
    ) -> Self {
        let authcid = authcid.into();
        let escaped = authcid.replace('=', "=3D").replace(',', "=2C");
        let nonce = nonce.into();
        let client_first_bare = format!("n={escaped},r={nonce}");
        Self {
            authcid,
            password: password.into(),
            nonce,
            client_first_bare,
        }
    }

    pub fn client_first(&self) -> String {
        BASE64.encode(format!("n,,{}", self.client_first_bare))
    }

    pub fn parse_server_first(&self, payload: &str) -> Result<ServerFirst, String> {
        let decoded = String::from_utf8(
            BASE64
                .decode(payload.trim())
                .map_err(|error| format!("invalid server-first base64: {error}"))?,
        )
        .map_err(|error| format!("invalid server-first utf8: {error}"))?;
        let mut nonce = None;
        let mut salt = None;
        let mut iterations = None;
        for field in decoded.split(',') {
            let (key, value) = field.split_once('=').unwrap_or((field, ""));
            match key {
                "r" => nonce = Some(value.to_owned()),
                "s" => {
                    salt = Some(
                        BASE64
                            .decode(value)
                            .map_err(|error| format!("invalid salt: {error}"))?,
                    )
                }
                "i" => iterations = Some(value.parse().map_err(|_| "invalid iteration count")?),
                "m" => return Err("server requested an unsupported mandatory extension".to_owned()),
                _ => {}
            }
        }
        let nonce = nonce.ok_or_else(|| "server-first has no nonce".to_owned())?;
        if !nonce.starts_with(&self.nonce) || nonce.len() == self.nonce.len() {
            return Err("server nonce does not extend the client nonce".to_owned());
        }
        if iterations.is_some_and(|iterations| iterations > 1_000_000) {
            return Err("iteration count is unreasonably large".to_owned());
        }
        Ok(ServerFirst {
            nonce,
            salt: salt.ok_or_else(|| "server-first has no salt".to_owned())?,
            iterations: iterations
                .ok_or_else(|| "server-first has no iteration count".to_owned())?,
        })
    }

    /// Build the client-final message from a canonically regenerated
    /// server-first string. Prefer `client_final_with_server_first` when the
    /// exact wire text is available, since the auth message must match it.
    pub fn client_final(&self, server: &ServerFirst) -> Result<(String, String), String> {
        let server_first = format!(
            "r={},s={},i={}",
            server.nonce,
            BASE64.encode(&server.salt),
            server.iterations
        );
        self.client_final_with_server_first(server, &server_first)
    }

    /// Same as `client_final` but uses the exact server-first string received.
    pub fn client_final_with_server_first(
        &self,
        server: &ServerFirst,
        server_first_raw: &str,
    ) -> Result<(String, String), String> {
        if server.iterations < 4096 {
            return Err("SCRAM iteration count below 4096".to_owned());
        }
        let mut salted = [0u8; 32];
        pbkdf2_hmac::<Sha256>(
            self.password.as_bytes(),
            &server.salt,
            server.iterations,
            &mut salted,
        );
        let client_key = hmac_sha256(&salted, b"Client Key");
        let stored_key = sha256(&client_key);
        let without_proof = format!("c=biws,r={}", server.nonce);
        let auth_message = format!(
            "{},{},{}",
            self.client_first_bare, server_first_raw, without_proof
        );
        let signature = hmac_sha256(&stored_key, auth_message.as_bytes());
        let mut proof = client_key;
        for (byte, key) in proof.iter_mut().zip(signature.iter()) {
            *byte ^= key;
        }
        let server_key = hmac_sha256(&salted, b"Server Key");
        let expected = BASE64.encode(hmac_sha256(&server_key, auth_message.as_bytes()));
        Ok((
            BASE64.encode(format!("{without_proof},p={}", BASE64.encode(proof))),
            expected,
        ))
    }
}

pub fn verify_server_signature(final_message: &str, expected: &str) -> Result<(), String> {
    if let Some(reason) = final_message
        .split(',')
        .find_map(|field| field.strip_prefix("e="))
    {
        return Err(format!("server rejected SCRAM: {reason}"));
    }
    let value = final_message
        .split(',')
        .find_map(|field| field.strip_prefix("v="))
        .ok_or_else(|| "server-final has no signature".to_owned())?;
    let received = BASE64
        .decode(value)
        .map_err(|error| format!("invalid server signature: {error}"))?;
    let expected = BASE64
        .decode(expected)
        .map_err(|error| format!("invalid expected signature: {error}"))?;
    if received.len() != expected.len() {
        return Err("server signature mismatch".to_owned());
    }
    let mut difference = 0u8;
    for (a, b) in received.iter().zip(expected.iter()) {
        difference |= a ^ b;
    }
    if difference == 0 {
        Ok(())
    } else {
        Err("server signature mismatch".to_owned())
    }
}

pub fn plain(authcid: &str, password: &str) -> String {
    BASE64.encode(format!("\0{authcid}\0{password}"))
}

fn sha256(data: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.finalize().into()
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(data);
    mac.finalize().into_bytes().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_payload_matches_rfc4616() {
        assert_eq!(plain("user", "pass"), "AHVzZXIAcGFzcw==");
    }

    #[test]
    fn client_first_uses_the_n_dash_dash_gs2_header() {
        let client = ScramClient::new("user", "pass", "nonce123");
        assert_eq!(client.client_first(), BASE64.encode("n,,n=user,r=nonce123"));
    }

    #[test]
    fn parses_server_first_and_rejects_a_foreign_nonce() {
        let client = ScramClient::new("user", "pass", "nonce123");
        let server_first = BASE64.encode("r=nonce123server,s=c2FsdA==,i=4096");
        let parsed = client.parse_server_first(&server_first).unwrap();
        assert_eq!(parsed.nonce, "nonce123server");
        assert_eq!(parsed.salt, b"salt");
        assert_eq!(parsed.iterations, 4096);
        let bad = BASE64.encode("r=other,s=c2FsdA==,i=4096");
        assert!(client.parse_server_first(&bad).is_err());
    }

    #[test]
    fn client_final_produces_a_verifiable_server_signature() {
        let client = ScramClient::new("user", "pass", "nonce123");
        let server_first = "r=nonce123server,s=c2FsdA==,i=4096";
        let parsed = client
            .parse_server_first(&BASE64.encode(server_first))
            .unwrap();
        let (final_message, expected) = client
            .client_final_with_server_first(&parsed, server_first)
            .unwrap();
        let decoded = String::from_utf8(BASE64.decode(&final_message).unwrap()).unwrap();
        assert!(decoded.contains("c=biws"));
        assert!(decoded.contains("p="));
        assert!(verify_server_signature(&format!("v={expected}"), &expected).is_ok());
        assert!(verify_server_signature("v=wrong", &expected).is_err());
    }

    #[test]
    fn rejects_weak_iteration_counts() {
        let client = ScramClient::new("user", "pass", "nonce123");
        let parsed = client
            .parse_server_first(&BASE64.encode("r=nonce123server,s=c2FsdA==,i=1"))
            .unwrap();
        assert!(client.client_final(&parsed).is_err());
    }
}
