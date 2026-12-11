//HS256 tokens, compatible with firebase/php-jwt as RA's Jwt service used it.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::{Hmac, KeyInit, Mac};
use serde_json::Value;
use sha2::Sha256;

use crate::config;

const HEADER: &str = r#"{"typ":"JWT","alg":"HS256"}"#;

fn mac(secret: &str) -> laravel::Result<Hmac<Sha256>> {
    Hmac::<Sha256>::new_from_slice(secret.as_bytes()).map_err(|error| laravel::Error::msg(error.to_string()))
}

pub fn generate(payload: &Value) -> laravel::Result<String> {
    let secret = config().jwt_secret;
    if secret.is_empty() {
        return Err(laravel::Error::msg("JWT Secret cannot be null."));
    }

    let header = URL_SAFE_NO_PAD.encode(HEADER);
    let body = URL_SAFE_NO_PAD.encode(serde_json::to_string(payload)?);
    let signing_input = format!("{header}.{body}");

    let mut mac = mac(&secret)?;
    mac.update(signing_input.as_bytes());
    let signature = URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes());

    Ok(format!("{signing_input}.{signature}"))
}

//the payload of a valid token, or None
pub fn validate(token: &str) -> Option<Value> {
    let secret = config().jwt_secret;
    if secret.is_empty() {
        return None;
    }

    let mut parts = token.split('.');
    let (header, body, signature) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }

    let header: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(header).ok()?).ok()?;
    if header.get("alg").and_then(Value::as_str) != Some("HS256") {
        return None;
    }

    let mut mac = mac(&secret).ok()?;
    mac.update(format!("{}.{body}", token.split('.').next()?).as_bytes());
    mac.verify_slice(&URL_SAFE_NO_PAD.decode(signature).ok()?).ok()?;

    let payload: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(body).ok()?).ok()?;

    //an expiry, when the token has one
    let now = laravel::now().timestamp().as_second();
    if let Some(exp) = payload.get("exp").and_then(Value::as_i64)
        && exp <= now {
            return None;
        }

    Some(payload)
}
