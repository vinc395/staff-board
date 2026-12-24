//! The second step when signing in: a six-digit code from an authenticator app on the person's
//! phone, after their password. The codes are the usual ones (TOTP, RFC 6238: HMAC-SHA1, a new one
//! every 30 seconds), so any such app will do. Recovery codes, each used once, are for when the
//! phone is lost. The pages are in web::account; what is kept is in the store
//! (people::set_second_step).

use rand::Rng;
use rand::RngCore;
use rand::rngs::OsRng;
use sha2::{Digest, Sha256};

/// How long each code lasts.
const STEP_SECS: i64 = 30;
/// Codes this many steps either way are taken: typing takes a while, and clocks differ a little.
const AROUND: i64 = 1;
/// How many steps to look either way for why a code isn't right: 20 minutes.
const LOOK: i64 = 40;
/// How many recovery codes someone gets.
pub const RECOVERY_CODES: usize = 10;
/// Letters and digits that can't be taken for one another.
const PLAIN: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";

/// What the phone's app is given: 160 bits, as RFC 4226 recommends.
pub type Secret = [u8; 20];

pub fn new_secret() -> Secret {
    let mut s = [0u8; 20];
    OsRng.fill_bytes(&mut s);
    s
}

/// The time step of a moment (seconds since 1970).
fn step_of(unix: i64) -> i64 {
    unix.div_euclid(STEP_SECS)
}

/// The code of one time step (RFC 4226's truncation).
fn code(secret: &[u8], step: i64) -> String {
    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, secret);
    let tag = ring::hmac::sign(&key, &step.to_be_bytes());
    let mac = tag.as_ref();
    let at = usize::from(mac[mac.len() - 1] & 0x0f);
    let n = u32::from_be_bytes([mac[at] & 0x7f, mac[at + 1], mac[at + 2], mac[at + 3]]);
    format!("{:06}", n % 1_000_000)
}

/// Compared in the same time wherever they differ.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

/// The time step the code `typed` belongs to at `now`, if it is one of the codes taken now.
pub fn step_for(secret: &[u8], typed: &str, now: i64) -> Option<i64> {
    let s = step_of(now);
    (s - AROUND..=s + AROUND).rev().find(|&s| same(&code(secret, s), typed))
}

/// For a code that isn't taken: how many minutes the phone's clock is ahead of this computer's
/// (behind, if negative), when the code is one from a little while ago or ahead.
pub fn minutes_apart(secret: &[u8], typed: &str, now: i64) -> Option<i64> {
    let s = step_of(now);
    (AROUND + 1..=LOOK).flat_map(|n| [n, -n]).find(|n| same(&code(secret, s + n), typed)).map(|n| {
        let minutes = (n.abs() * STEP_SECS + 59) / 60;
        if n < 0 { -minutes } else { minutes }
    })
}

/// Base32 (RFC 4648), as authenticator apps take a key: a whole number of letters for a [`Secret`].
fn base32(bytes: &[u8]) -> String {
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut out = String::new();
    let (mut kept, mut bits) = (0u32, 0);
    for b in bytes {
        kept = (kept << 8) | u32::from(*b);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(LETTERS[(kept >> bits & 31) as usize] as char);
        }
    }
    if bits > 0 {
        out.push(LETTERS[(kept << (5 - bits) & 31) as usize] as char);
    }
    out
}

/// The key to type into the app instead of scanning it, in fours.
pub fn typed_key(secret: &Secret) -> String {
    in_fours(&base32(secret))
}

fn in_fours(s: &str) -> String {
    s.as_bytes().chunks(4).map(|c| String::from_utf8_lossy(c).to_string()).collect::<Vec<_>>().join(" ")
}

/// What the QR code says to the app: whose codes these are, and the key.
pub fn setup_uri(secret: &Secret, username: &str, office: &str) -> String {
    let account = if office.is_empty() { username.to_string() } else { format!("{username} ({office})") };
    format!("otpauth://totp/Staff%20Board:{}?secret={}&issuer=Staff%20Board&algorithm=SHA1&digits=6&period={STEP_SECS}", percent(&account), base32(secret))
}

fn percent(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// New recovery codes, such as `K7QM-42XD-WR9H`.
pub fn new_recovery_codes() -> Vec<String> {
    (0..RECOVERY_CODES)
        .map(|_| {
            let letters: String = (0..12).map(|_| PLAIN[OsRng.gen_range(0..PLAIN.len())] as char).collect();
            format!("{}-{}-{}", &letters[..4], &letters[4..8], &letters[8..])
        })
        .collect()
}

/// What is kept of a person's recovery code. (59 random bits: nothing to gain from a slow hash.)
pub fn recovery_hash(person: i64, code: &str) -> String {
    let plain: String = code.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_uppercase();
    hex::encode(Sha256::digest(format!("staff-board recovery code|{person}|{plain}")))
}

/// What someone typed for the second step.
#[derive(Debug, PartialEq, Eq)]
pub enum Typed {
    /// Six digits.
    Code(String),
    /// A recovery code, as it is written or not.
    Recovery(String),
    Neither,
}

pub fn typed(text: &str) -> Typed {
    let plain: String = text.chars().filter(|c| !c.is_whitespace() && *c != '-').collect::<String>().to_ascii_uppercase();
    if plain.len() == 6 && plain.bytes().all(|b| b.is_ascii_digit()) {
        Typed::Code(plain)
    } else if plain.len() == 12 && plain.bytes().all(|b| PLAIN.contains(&b)) {
        Typed::Recovery(plain)
    } else {
        Typed::Neither
    }
}

/// The code an app would show at `now`, for tests.
#[cfg(any(test, debug_assertions))]
pub fn code_at(secret: &[u8], now: i64) -> String {
    code(secret, step_of(now))
}

/// The key in a QR code's text or typed by hand, for tests: what an app does with it.
#[cfg(any(test, debug_assertions))]
pub fn from_base32(s: &str) -> Vec<u8> {
    let (mut out, mut kept, mut bits) = (Vec::new(), 0u32, 0);
    for c in s.bytes().filter(|c| *c != b' ') {
        let v = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567".iter().position(|x| *x == c).expect("a base32 letter") as u32;
        kept = (kept << 5) | v;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((kept >> bits & 255) as u8);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 6238's own test values (appendix B), whose eight digits end in the six used here.
    #[test]
    fn codes_are_the_standards_own() {
        let secret = b"12345678901234567890";
        for (at, code8) in [
            (59, "94287082"),
            (1111111109, "07081804"),
            (1111111111, "14050471"),
            (1234567890, "89005924"),
            (2000000000, "69279037"),
            (20000000000, "65353130"),
        ] {
            assert_eq!(code_at(secret, at), code8[2..], "at {at}");
        }
        // RFC 4226, appendix D: the first codes of the same secret.
        for (step, c) in ["755224", "287082", "359152", "969429", "338314"].iter().enumerate() {
            assert_eq!(code(secret, step as i64), *c);
        }
    }

    #[test]
    fn keys_are_written_as_apps_read_them() {
        // RFC 4648's test values, without the padding.
        for (plain, coded) in [("", ""), ("f", "MY"), ("fo", "MZXQ"), ("foo", "MZXW6"), ("foob", "MZXW6YQ"), ("fooba", "MZXW6YTB"), ("foobar", "MZXW6YTBOI")] {
            assert_eq!(base32(plain.as_bytes()), coded);
        }
        let s = new_secret();
        assert_eq!(from_base32(&typed_key(&s)), s);
        assert_eq!((typed_key(&s).len(), typed_key(&s).split(' ').count()), (39, 8));
        let uri = setup_uri(b"12345678901234567890", "owner", "Contoh & Anak Sdn Bhd");
        assert_eq!(
            uri,
            "otpauth://totp/Staff%20Board:owner%20%28Contoh%20%26%20Anak%20Sdn%20Bhd%29?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&issuer=Staff%20Board&algorithm=SHA1&digits=6&period=30"
        );
    }

    #[test]
    fn a_code_is_taken_for_a_short_while_and_a_wrong_clock_is_noticed() {
        let (s, now) = (new_secret(), 1_800_000_000);
        let step = step_of(now);
        for off in [-30, 0, 30] {
            assert_eq!(step_for(&s, &code_at(&s, now + off), now), Some(step + off / 30));
            assert_eq!(minutes_apart(&s, &code_at(&s, now + off), now), None);
        }
        for (off, minutes) in [(90, 2), (-90, -2), (600, 10), (-1200, -20)] {
            let c = code_at(&s, now + off);
            assert_eq!((step_for(&s, &c, now), minutes_apart(&s, &c, now)), (None, Some(minutes)), "{off}");
        }
        assert_eq!(minutes_apart(&s, &code_at(&s, now + 3600), now), None);
    }

    #[test]
    fn recovery_codes_are_plain_to_read_and_forgiving_to_type() {
        let codes = new_recovery_codes();
        assert_eq!(codes.len(), RECOVERY_CODES);
        assert_eq!(codes.iter().collect::<std::collections::HashSet<_>>().len(), RECOVERY_CODES);
        for c in &codes {
            assert_eq!(c.len(), 14);
            let loose = c.to_lowercase().replace('-', " ");
            assert_eq!(typed(&loose), Typed::Recovery(c.replace('-', "")));
            assert_eq!(recovery_hash(7, &loose), recovery_hash(7, c));
        }
        assert_ne!(recovery_hash(7, &codes[0]), recovery_hash(8, &codes[0]), "each person's own");
        assert_eq!(typed(" 123 456 "), Typed::Code("123456".into()));
        for no in ["", "12345", "1234567", "12345a", "K7QM-42XD-WR9", "K7QM-42XD-WR90", "000000000000"] {
            assert_eq!(typed(no), Typed::Neither, "{no}");
        }
    }
}
