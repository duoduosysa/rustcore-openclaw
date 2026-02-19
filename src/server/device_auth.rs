//! Device signature authentication for WebSocket Connect.
//! Matches TypeScript `src/gateway/device-auth.ts` + `src/infra/device-identity.ts`.
//!
//! Verifies Ed25519 signatures on connect payloads to authenticate devices.

use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use sha2::{Digest, Sha256};

/// Maximum clock skew allowed for device signatures (5 minutes).
const DEVICE_SIGNATURE_SKEW_MS: u64 = 5 * 60 * 1000;

/// Build the device auth payload string.
/// Matches TS `buildDeviceAuthPayload` in `src/gateway/device-auth.ts`.
pub fn build_device_auth_payload(
    device_id: &str,
    client_id: &str,
    client_mode: &str,
    role: &str,
    scopes: &[String],
    signed_at_ms: u64,
    token: Option<&str>,
    nonce: Option<&str>,
) -> String {
    let version = if nonce.is_some() { "v2" } else { "v1" };
    let scopes_str = scopes.join(",");
    let token_str = token.unwrap_or("");
    let mut parts = vec![
        version.to_string(),
        device_id.to_string(),
        client_id.to_string(),
        client_mode.to_string(),
        role.to_string(),
        scopes_str,
        signed_at_ms.to_string(),
        token_str.to_string(),
    ];
    if version == "v2" {
        parts.push(nonce.unwrap_or("").to_string());
    }
    parts.join("|")
}

/// Derive device ID from public key (SHA-256 hex digest of raw key bytes).
/// Matches TS `deriveDeviceIdFromPublicKey` in `src/infra/device-identity.ts`.
pub fn derive_device_id_from_public_key(public_key_b64url: &str) -> Option<String> {
    let raw = base64url_decode(public_key_b64url)?;
    let mut hasher = Sha256::new();
    hasher.update(&raw);
    let hash = hasher.finalize();
    Some(hex::encode(hash))
}

/// Verify an Ed25519 device signature.
/// Matches TS `verifyDeviceSignature` in `src/infra/device-identity.ts`.
pub fn verify_device_signature(
    public_key_b64url: &str,
    payload: &str,
    signature_b64url: &str,
) -> bool {
    let Some(key_bytes) = base64url_decode(public_key_b64url) else {
        return false;
    };
    if key_bytes.len() != 32 {
        return false;
    }
    let Ok(verifying_key) =
        VerifyingKey::from_bytes(key_bytes.as_slice().try_into().unwrap_or(&[0u8; 32]))
    else {
        return false;
    };
    let Some(sig_bytes) = base64url_decode(signature_b64url) else {
        return false;
    };
    if sig_bytes.len() != 64 {
        return false;
    }
    let sig_array: [u8; 64] = match sig_bytes.as_slice().try_into() {
        Ok(arr) => arr,
        Err(_) => return false,
    };
    let signature = Signature::from_bytes(&sig_array);
    verifying_key.verify(payload.as_bytes(), &signature).is_ok()
}

/// Validate device auth fields during Connect.
/// Returns Ok(device_id) on success, Err(reason) on failure.
pub fn validate_device_connect(
    device_id: &str,
    public_key: &str,
    signature: &str,
    signed_at: u64,
    nonce: Option<&str>,
    connect_nonce: Option<&str>,
    is_local: bool,
    payload: &str,
) -> Result<String, String> {
    // 1. Verify device ID matches public key
    let derived_id = derive_device_id_from_public_key(public_key)
        .ok_or_else(|| "device public key invalid".to_string())?;
    if derived_id != device_id {
        return Err("device identity mismatch".to_string());
    }

    // 2. Check signature timestamp freshness
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    if now_ms.abs_diff(signed_at) > DEVICE_SIGNATURE_SKEW_MS {
        return Err("device signature expired".to_string());
    }

    // 3. Nonce validation (required for non-local clients)
    let nonce_required = !is_local;
    let provided_nonce = nonce.unwrap_or("").trim();
    if nonce_required && provided_nonce.is_empty() {
        return Err("device nonce required".to_string());
    }
    if !provided_nonce.is_empty() {
        if let Some(cn) = connect_nonce {
            if provided_nonce != cn {
                return Err("device nonce mismatch".to_string());
            }
        }
    }

    // 4. Verify signature
    if !verify_device_signature(public_key, payload, signature) {
        return Err("device signature invalid".to_string());
    }

    Ok(derived_id)
}

/// Base64url decode (no padding).
fn base64url_decode(input: &str) -> Option<Vec<u8>> {
    let s = input.replace('-', "+").replace('_', "/");
    let padded = match s.len() % 4 {
        2 => format!("{s}=="),
        3 => format!("{s}="),
        _ => s,
    };
    // Use a simple base64 decoder
    base64_decode_standard(&padded)
}

fn base64_decode_standard(input: &str) -> Option<Vec<u8>> {
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut output = Vec::new();
    let mut buf: u32 = 0;
    let mut bits = 0;

    for &byte in input.as_bytes() {
        if byte == b'=' {
            break;
        }
        let val = alphabet.iter().position(|&c| c == byte)?;
        buf = (buf << 6) | val as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            output.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    Some(output)
}

/// Hex encode bytes.
fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

// Use sha2 crate's hex output
mod hex {
    pub fn encode(bytes: impl AsRef<[u8]>) -> String {
        bytes.as_ref().iter().map(|b| format!("{b:02x}")).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_payload_v1() {
        let payload = build_device_auth_payload(
            "device-1",
            "client-1",
            "backend",
            "operator",
            &["operator.admin".to_string()],
            1700000000000,
            Some("tok"),
            None,
        );
        assert_eq!(
            payload,
            "v1|device-1|client-1|backend|operator|operator.admin|1700000000000|tok"
        );
    }

    #[test]
    fn build_payload_v2_with_nonce() {
        let payload = build_device_auth_payload(
            "device-1",
            "client-1",
            "backend",
            "operator",
            &["operator.admin".to_string()],
            1700000000000,
            Some("tok"),
            Some("nonce-abc"),
        );
        assert!(payload.starts_with("v2|"));
        assert!(payload.ends_with("|nonce-abc"));
    }

    #[test]
    fn base64url_decode_basic() {
        // "hello" in base64url = "aGVsbG8"
        let decoded = base64url_decode("aGVsbG8").unwrap();
        assert_eq!(decoded, b"hello");
    }

    #[test]
    fn verify_invalid_signature_returns_false() {
        // Random invalid inputs should not panic
        assert!(!verify_device_signature("invalid", "payload", "signature"));
        assert!(!verify_device_signature("", "", ""));
    }

    #[test]
    fn verify_real_ed25519_signature() {
        use ed25519_dalek::{Signer, SigningKey};
        use rand::rngs::OsRng;

        // Generate a keypair
        let signing_key = SigningKey::generate(&mut OsRng);
        let verifying_key = signing_key.verifying_key();

        // Sign a payload
        let payload = "v1|device-1|client-1|backend|operator|operator.admin|1700000000000|tok";
        let signature = signing_key.sign(payload.as_bytes());

        // Encode to base64url
        let pub_b64url = base64url_encode(verifying_key.as_bytes());
        let sig_b64url = base64url_encode(&signature.to_bytes());

        assert!(verify_device_signature(&pub_b64url, payload, &sig_b64url));
        assert!(!verify_device_signature(
            &pub_b64url,
            "wrong payload",
            &sig_b64url
        ));
    }

    #[test]
    fn derive_device_id_deterministic() {
        use ed25519_dalek::SigningKey;
        use rand::rngs::OsRng;

        let signing_key = SigningKey::generate(&mut OsRng);
        let verifying_key = signing_key.verifying_key();
        let pub_b64url = base64url_encode(verifying_key.as_bytes());

        let id1 = derive_device_id_from_public_key(&pub_b64url).unwrap();
        let id2 = derive_device_id_from_public_key(&pub_b64url).unwrap();
        assert_eq!(id1, id2);
        assert_eq!(id1.len(), 64); // SHA-256 hex = 64 chars
    }

    fn base64url_encode(bytes: &[u8]) -> String {
        let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut result = String::new();
        let mut i = 0;
        while i < bytes.len() {
            let b0 = bytes[i] as u32;
            let b1 = if i + 1 < bytes.len() {
                bytes[i + 1] as u32
            } else {
                0
            };
            let b2 = if i + 2 < bytes.len() {
                bytes[i + 2] as u32
            } else {
                0
            };
            let triple = (b0 << 16) | (b1 << 8) | b2;
            let remaining = bytes.len() - i;
            result.push(alphabet[((triple >> 18) & 0x3F) as usize] as char);
            result.push(alphabet[((triple >> 12) & 0x3F) as usize] as char);
            if remaining > 1 {
                result.push(alphabet[((triple >> 6) & 0x3F) as usize] as char);
            }
            if remaining > 2 {
                result.push(alphabet[(triple & 0x3F) as usize] as char);
            }
            i += 3;
        }
        result.replace('+', "-").replace('/', "_")
    }
}
