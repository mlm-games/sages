use base64::{Engine as Base64Engine, engine::general_purpose::STANDARD as BASE64};
use hmac::{Hmac, Mac};
use pbkdf2::pbkdf2_hmac;
use sha2::{Digest, Sha256};

pub fn plain(authcid: &str, password: &str) -> String {
    BASE64.encode(format!("\0{authcid}\0{password}"))
}

#[derive(Clone, Debug)]
pub struct ScramClient {
    client_first_bare: String,
    nonce: String,
    password: String,
    expected_signature: Option<String>,
}

impl ScramClient {
    pub fn new(authcid: &str, password: &str) -> (Self, String) {
        let mut random = [0u8; 18];
        let _ = getrandom::fill(&mut random);
        let nonce = BASE64.encode(random);
        let escaped = authcid.replace('=', "=3D").replace(',', "=2C");
        let client_first_bare = format!("n={escaped},r={nonce}");
        let client = Self {
            client_first_bare,
            nonce,
            password: password.to_owned(),
            expected_signature: None,
        };
        let first = BASE64.encode(format!("n,,{}", client.client_first_bare));
        (client, first)
    }

    pub fn server_first(&mut self, payload: &str) -> Result<String, String> {
        let decoded = decode(payload)?;
        let mut nonce = None;
        let mut salt = None;
        let mut iterations = None;
        for field in decoded.split(',') {
            let (key, value) = field.split_once('=').unwrap_or((field, ""));
            match key {
                "r" => nonce = Some(value.to_owned()),
                "s" => salt = Some(BASE64.decode(value).map_err(|e| format!("bad salt: {e}"))?),
                "i" => iterations = Some(value.parse().map_err(|_| "bad iteration count")?),
                "m" => return Err("unsupported SCRAM mandatory extension".to_owned()),
                _ => {}
            }
        }
        let nonce = nonce.ok_or_else(|| "server-first has no nonce".to_owned())?;
        if !nonce.starts_with(&self.nonce) || nonce.len() == self.nonce.len() {
            return Err("server nonce does not extend the client nonce".to_owned());
        }
        let iterations = iterations.ok_or_else(|| "server-first has no iteration count".to_owned())?;
        if iterations < 4096 || iterations > 1_000_000 {
            return Err("invalid SCRAM iteration count".to_owned());
        }
        let salt = salt.ok_or_else(|| "server-first has no salt".to_owned())?;
        let mut salted = [0u8; 32];
        pbkdf2_hmac::<Sha256>(self.password.as_bytes(), &salt, iterations, &mut salted);
        let client_key = hmac_sha256(&salted, b"Client Key");
        let stored_key = sha256(&client_key);
        let without_proof = format!("c=biws,r={nonce}");
        let auth_message = format!("{},{},{}", self.client_first_bare, decoded, without_proof);
        let signature = hmac_sha256(&stored_key, auth_message.as_bytes());
        let mut proof = client_key;
        for (byte, key) in proof.iter_mut().zip(signature.iter()) {
            *byte ^= key;
        }
        let server_key = hmac_sha256(&salted, b"Server Key");
        self.expected_signature = Some(BASE64.encode(hmac_sha256(&server_key, auth_message.as_bytes())));
        Ok(BASE64.encode(format!(
            "{without_proof},p={}",
            BASE64.encode(proof)
        )))
    }

    pub fn verify_server_final(&self, payload: &str) -> Result<(), String> {
        let decoded = decode(payload)?;
        if let Some(error) = decoded
            .split(',')
            .find_map(|field| field.strip_prefix("e="))
        {
            return Err(format!("server rejected SCRAM: {error}"));
        }
        let received = decoded
            .split(',')
            .find_map(|field| field.strip_prefix("v="))
            .ok_or_else(|| "server-final has no signature".to_owned())?;
        let expected = self
            .expected_signature
            .as_deref()
            .ok_or_else(|| "server-final before server-first".to_owned())?;
        if received != expected {
            return Err("server signature mismatch".to_owned());
        }
        Ok(())
    }
}

fn decode(payload: &str) -> Result<String, String> {
    let bytes = BASE64
        .decode(payload.trim())
        .map_err(|error| format!("invalid SASL base64: {error}"))?;
    String::from_utf8(bytes).map_err(|error| format!("invalid SASL utf8: {error}"))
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
