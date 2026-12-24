//! Pairing primitives (specification §8): the QR payload, the HMAC proof of the pairing secret
//! and the short authentication string (SAS). The pairing state machines live in `engine` (PC)
//! and [`client`] (Rust test and CLI client).

pub mod client;

use std::fmt::Write as _;
use std::net::SocketAddr;

use aws_lc_rs::{digest, hmac, rand::SecureRandom};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use zeroize::Zeroizing;

use crate::identity::Fingerprint;

/// Length of the pairing secret `S`.
pub const SECRET_LEN: usize = 16;
/// Length of the challenge nonce.
pub const NONCE_LEN: usize = 16;
/// Maximum number of addresses in a QR payload.
pub const MAX_QR_ADDRESSES: usize = 8;

const PROOF_LABEL: &[u8] = b"openlink-pair-v1";
const SAS_LABEL: &[u8] = b"openlink-sas-v1";

/// A pairing secret. Wiped from memory when dropped.
pub struct PairingSecret(Zeroizing<[u8; SECRET_LEN]>);

impl PairingSecret {
    /// 16 bytes from the OS CSPRNG.
    pub fn generate() -> Result<Self, aws_lc_rs::error::Unspecified> {
        let mut bytes = Zeroizing::new([0u8; SECRET_LEN]);
        aws_lc_rs::rand::SystemRandom::new().fill(bytes.as_mut())?;
        Ok(Self(bytes))
    }

    /// Wraps known bytes (tests and the phone side after scanning).
    pub fn from_bytes(bytes: [u8; SECRET_LEN]) -> Self {
        Self(Zeroizing::new(bytes))
    }

    /// The raw secret.
    pub fn as_bytes(&self) -> &[u8; SECRET_LEN] {
        &self.0
    }
}

impl std::fmt::Debug for PairingSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PairingSecret(..)")
    }
}

fn proof_input(pc: &Fingerprint, phone: &Fingerprint) -> Vec<u8> {
    let mut data = Vec::with_capacity(PROOF_LABEL.len() + 64);
    data.extend_from_slice(PROOF_LABEL);
    data.extend_from_slice(&pc.0);
    data.extend_from_slice(&phone.0);
    data
}

/// `HMAC-SHA256(S, "openlink-pair-v1" || fp_pc || fp_phone)`.
pub fn proof(secret: &PairingSecret, pc: &Fingerprint, phone: &Fingerprint) -> [u8; 32] {
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
    let tag = hmac::sign(&key, &proof_input(pc, phone));
    let mut out = [0u8; 32];
    out.copy_from_slice(tag.as_ref());
    out
}

/// Verifies a proof in constant time.
pub fn verify_proof(
    secret: &PairingSecret,
    pc: &Fingerprint,
    phone: &Fingerprint,
    proof: &[u8; 32],
) -> bool {
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
    hmac::verify(&key, &proof_input(pc, phone), proof).is_ok()
}

/// A fresh challenge nonce from the OS CSPRNG.
pub fn nonce() -> Result<[u8; NONCE_LEN], aws_lc_rs::error::Unspecified> {
    let mut out = [0u8; NONCE_LEN];
    aws_lc_rs::rand::SystemRandom::new().fill(&mut out)?;
    Ok(out)
}

/// The SAS as a number below 1,000,000:
/// `u32_be(SHA-256("openlink-sas-v1" || fp_pc || fp_phone || nonce)[0..4]) mod 1_000_000`.
pub fn sas(pc: &Fingerprint, phone: &Fingerprint, nonce: &[u8; NONCE_LEN]) -> u32 {
    let mut ctx = digest::Context::new(&digest::SHA256);
    ctx.update(SAS_LABEL);
    ctx.update(&pc.0);
    ctx.update(&phone.0);
    ctx.update(nonce);
    let hash = ctx.finish();
    let bytes = hash.as_ref();
    u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) % 1_000_000
}

/// The SAS as shown to users: six digits with a space, e.g. `042 917`.
pub fn format_sas(value: u32) -> String {
    let digits = format!("{value:06}");
    format!("{} {}", &digits[..3], &digits[3..])
}

/// The content of a pairing QR code (specification §8.1).
#[derive(Debug)]
pub struct QrPayload {
    /// The PC's fingerprint.
    pub pc: Fingerprint,
    /// The pairing secret.
    pub secret: PairingSecret,
    /// Addresses the phone tries, in order.
    pub addresses: Vec<SocketAddr>,
    /// The PC's display name.
    pub name: String,
}

/// A QR payload could not be parsed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum QrError {
    /// Not an `openlink:pair?` URI.
    #[error("not an OpenLink pairing code")]
    NotOpenLink,
    /// Unknown `v`.
    #[error("pairing code from a newer OpenLink version")]
    UnsupportedVersion,
    /// A required field is missing or malformed.
    #[error("damaged pairing code")]
    Malformed,
}

fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = text.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

impl QrPayload {
    /// Encodes the payload. `name` is cut to 63 bytes on a character boundary.
    pub fn encode(&self) -> Zeroizing<String> {
        let mut end = self.name.len().min(63);
        while !self.name.is_char_boundary(end) {
            end -= 1;
        }
        let addresses = self
            .addresses
            .iter()
            .take(MAX_QR_ADDRESSES)
            .map(SocketAddr::to_string)
            .collect::<Vec<_>>()
            .join(",");
        Zeroizing::new(format!(
            "openlink:pair?v=1&fp={}&s={}&a={}&n={}",
            URL_SAFE_NO_PAD.encode(self.pc.0),
            URL_SAFE_NO_PAD.encode(self.secret.as_bytes()),
            addresses,
            percent_encode(&self.name[..end]),
        ))
    }

    /// Parses a scanned payload, rejecting unknown versions and wrong lengths.
    pub fn parse(text: &str) -> Result<Self, QrError> {
        let query = text
            .strip_prefix("openlink:pair?")
            .ok_or(QrError::NotOpenLink)?;
        let (mut v, mut fp, mut s, mut a, mut n) = (None, None, None, None, None);
        for pair in query.split('&') {
            let (key, value) = pair.split_once('=').ok_or(QrError::Malformed)?;
            match key {
                "v" => v = Some(value),
                "fp" => fp = Some(value),
                "s" => s = Some(value),
                "a" => a = Some(value),
                "n" => n = Some(value),
                _ => {}
            }
        }
        if v.ok_or(QrError::Malformed)? != "1" {
            return Err(QrError::UnsupportedVersion);
        }
        let decode = |value: Option<&str>| -> Result<Vec<u8>, QrError> {
            URL_SAFE_NO_PAD
                .decode(value.ok_or(QrError::Malformed)?)
                .map_err(|_| QrError::Malformed)
        };
        let pc = <[u8; 32]>::try_from(decode(fp)?.as_slice()).map_err(|_| QrError::Malformed)?;
        let secret = Zeroizing::new(decode(s)?);
        let secret =
            <[u8; SECRET_LEN]>::try_from(secret.as_slice()).map_err(|_| QrError::Malformed)?;
        let addresses = a
            .unwrap_or("")
            .split(',')
            .filter(|entry| !entry.is_empty())
            .take(MAX_QR_ADDRESSES)
            .map(|entry| entry.parse::<SocketAddr>().map_err(|_| QrError::Malformed))
            .collect::<Result<Vec<_>, _>>()?;
        let name = percent_decode(n.unwrap_or("")).ok_or(QrError::Malformed)?;
        Ok(Self {
            pc: Fingerprint(pc),
            secret: PairingSecret::from_bytes(secret),
            addresses,
            name,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proof_verifies_and_binds_both_identities() {
        let secret = PairingSecret::from_bytes([7; 16]);
        let pc = Fingerprint([1; 32]);
        let phone = Fingerprint([2; 32]);
        let tag = proof(&secret, &pc, &phone);
        assert!(verify_proof(&secret, &pc, &phone, &tag));
        assert!(!verify_proof(&secret, &pc, &Fingerprint([3; 32]), &tag));
        assert!(!verify_proof(
            &PairingSecret::from_bytes([8; 16]),
            &pc,
            &phone,
            &tag
        ));
        let mut bad = tag;
        bad[0] ^= 1;
        assert!(!verify_proof(&secret, &pc, &phone, &bad));
    }

    #[test]
    fn shared_pairing_vector() -> Result<(), Box<dyn std::error::Error>> {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../protocol/fixtures/v1/pairing/vector_basic.json"
        );
        let vector: serde_json::Value = serde_json::from_slice(&std::fs::read(path)?)?;
        let bytes = |key: &str| -> Result<Vec<u8>, Box<dyn std::error::Error>> {
            Ok(URL_SAFE_NO_PAD.decode(vector[key].as_str().ok_or("missing")?)?)
        };
        let pc = Fingerprint(<[u8; 32]>::try_from(bytes("fp_pc")?.as_slice())?);
        let phone = Fingerprint(<[u8; 32]>::try_from(bytes("fp_phone")?.as_slice())?);
        let secret = PairingSecret::from_bytes(<[u8; 16]>::try_from(bytes("secret")?.as_slice())?);
        let nonce = <[u8; 16]>::try_from(bytes("nonce")?.as_slice())?;
        assert_eq!(proof(&secret, &pc, &phone).to_vec(), bytes("proof")?);
        let value = sas(&pc, &phone, &nonce);
        assert_eq!(u64::from(value), vector["sas"].as_u64().ok_or("sas")?);
        assert_eq!(
            format_sas(value),
            vector["sas_display"].as_str().ok_or("display")?
        );
        Ok(())
    }

    #[test]
    fn sas_format() {
        assert_eq!(format_sas(42_917), "042 917");
        assert_eq!(format_sas(0), "000 000");
        let value = sas(&Fingerprint([1; 32]), &Fingerprint([2; 32]), &[3; 16]);
        assert!(value < 1_000_000);
    }

    #[test]
    fn qr_round_trip() -> Result<(), QrError> {
        let payload = QrPayload {
            pc: Fingerprint([9; 32]),
            secret: PairingSecret::from_bytes([5; 16]),
            addresses: vec![
                "192.168.1.20:4716"
                    .parse()
                    .map_err(|_| QrError::Malformed)?,
                "[fd00::1]:4716".parse().map_err(|_| QrError::Malformed)?,
            ],
            name: "Büro PC & more".into(),
        };
        let text = payload.encode();
        let parsed = QrPayload::parse(&text)?;
        assert_eq!(parsed.pc, payload.pc);
        assert_eq!(parsed.secret.as_bytes(), payload.secret.as_bytes());
        assert_eq!(parsed.addresses, payload.addresses);
        assert_eq!(parsed.name, payload.name);
        Ok(())
    }

    #[test]
    fn qr_rejects_bad_payloads() {
        assert_eq!(
            QrPayload::parse("https://x").err(),
            Some(QrError::NotOpenLink)
        );
        let fp = URL_SAFE_NO_PAD.encode([1u8; 32]);
        let s = URL_SAFE_NO_PAD.encode([1u8; 16]);
        assert_eq!(
            QrPayload::parse(&format!("openlink:pair?v=2&fp={fp}&s={s}")).err(),
            Some(QrError::UnsupportedVersion)
        );
        let short = URL_SAFE_NO_PAD.encode([1u8; 15]);
        assert_eq!(
            QrPayload::parse(&format!("openlink:pair?v=1&fp={fp}&s={short}")).err(),
            Some(QrError::Malformed)
        );
        let short_fp = URL_SAFE_NO_PAD.encode([1u8; 31]);
        assert_eq!(
            QrPayload::parse(&format!("openlink:pair?v=1&fp={short_fp}&s={s}")).err(),
            Some(QrError::Malformed)
        );
    }
}
