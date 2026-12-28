//! The reports route: a desktop posts a problem report to the server, signed
//! by its device key.

use std::time::Duration;

use serde::{Deserialize, Serialize};

pub const PATH: &str = "/v1/reports";

/// The sender's endpoint id, as `EndpointId` displays it.
pub const KEY_HEADER: &str = "thingy-key";
/// When it was signed, Unix milliseconds.
pub const TIME_HEADER: &str = "thingy-time";
/// Hex of the 64 signature bytes over `signed_message`.
pub const SIGNATURE_HEADER: &str = "thingy-signature";
pub const MAX_BODY: usize = 5 * 1024 * 1024;
/// How far the signing time may be from the server's clock.
pub const MAX_AGE: Duration = Duration::from_secs(5 * 60);

const DOMAIN: &[u8] = b"thingy-report/1\0";
const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";

/// What the key signs: the domain, the body's hash and the time.
pub fn signed_message(body: &[u8], at_ms: u64) -> Vec<u8> {
    let mut message = Vec::with_capacity(DOMAIN.len() + 32 + 8);
    message.extend_from_slice(DOMAIN);
    message.extend_from_slice(blake3::hash(body).as_bytes());
    message.extend_from_slice(&at_ms.to_be_bytes());
    message
}

/// The report's name: 16 base32 characters of its hash. The same body gives
/// the same id, so a replay inside `MAX_AGE` overwrites itself.
pub fn report_id(body: &[u8]) -> String {
    base32(&blake3::hash(body).as_bytes()[..10], ALPHABET)
}

/// `bytes` five bits at a time, as characters of `alphabet`. Bits left over
/// at the end are dropped.
pub(crate) fn base32(bytes: &[u8], alphabet: &[u8; 32]) -> String {
    let mut bits = 0u32;
    let mut held = 0u32;
    let mut out = String::with_capacity(bytes.len() * 8 / 5);

    for byte in bytes {
        bits = (bits << 8) | u32::from(*byte);
        held += 8;

        while held >= 5 {
            held -= 5;
            out.push(char::from(alphabet[((bits >> held) & 31) as usize]));
        }
        bits &= (1 << held) - 1;
    }

    out
}

/// The server's answer to an accepted report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    pub reference: String,
}
