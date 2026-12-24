//! Secrets kept with Windows' own encryption (DPAPI): the key of the main copy's certificate
//! authority, the backup folder's password, the key encrypted copies are locked with, what
//! authenticator apps were given, and this computer's key for the AI assistant. A copy of the
//! data folder taken to another computer can't read them.
//!
//! Each kind of data has its own `purpose`, mixed into the encryption, so one can't be passed off
//! as another (or another program's DPAPI data as this one's). Elsewhere than on Windows
//! (development) the data is kept as it is.
//!
//! The Windows service (crate::winservice) seals for this computer: its account never signs in,
//! and its data folder is open only to it and administrators.

use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::Result;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;

static FOR_THIS_COMPUTER: AtomicBool = AtomicBool::new(false);

/// From now on, seal for this computer rather than this Windows user (the Windows service).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn seal_for_this_computer() {
    FOR_THIS_COMPUTER.store(true, Ordering::SeqCst);
}

#[cfg_attr(not(windows), allow(dead_code))]
fn for_this_computer() -> bool {
    FOR_THIS_COMPUTER.load(Ordering::SeqCst)
}

/// This computer's key for the AI assistant (crate::mcp).
pub const AI_KEY: &[u8] = b"sb-ai-key";
/// What someone's authenticator app was given for the second sign-in step: see crate::second_step.
/// Always sealed for this computer ([`seal_text_here`]).
pub const SECOND_STEP: &[u8] = b"staff-board-second-step";
/// The key encrypted copies are locked with: see crate::locked. Always sealed for this computer.
pub const BACKUP_LOCK: &[u8] = b"staff-board-backup-lock";
/// The key of the main copy's certificate authority: see crate::tls.
pub const AUTHORITY: &[u8] = b"staff-board-authority";
/// The password of the shared folder the backups go to: see crate::backup.
pub const SHARE: &[u8] = b"staff-board-share";
/// This server's own key for the push services, and Apple's: see crate::push.
pub const PUSH_KEY: &[u8] = b"staff-board-push-key";
/// The token of the team's Cloudflare Tunnel: see crate::tunnel.
pub const TUNNEL: &[u8] = b"staff-board-tunnel";

#[cfg(windows)]
mod dpapi {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_LOCAL_MACHINE, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };

    fn blob(data: &[u8]) -> CRYPT_INTEGER_BLOB {
        CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 }
    }

    fn take(out: CRYPT_INTEGER_BLOB) -> Vec<u8> {
        // SAFETY: Windows filled `out` with a buffer of `cbData` bytes, freed with LocalFree.
        unsafe {
            let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
            LocalFree(out.pbData as _);
            v
        }
    }

    /// Encrypt for this Windows user, or for this computer (`here`).
    pub fn protect(purpose: &[u8], data: &[u8], here: bool) -> anyhow::Result<Vec<u8>> {
        let (input, entropy) = (blob(data), blob(purpose));
        let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
        let flags = CRYPTPROTECT_UI_FORBIDDEN | if here { CRYPTPROTECT_LOCAL_MACHINE } else { 0 };
        // SAFETY: all pointers are valid for the call; `out` is filled by Windows.
        let ok = unsafe { CryptProtectData(&input, std::ptr::null(), &entropy, std::ptr::null(), std::ptr::null(), flags, &mut out) };
        if ok == 0 {
            anyhow::bail!("Windows couldn't encrypt the data");
        }
        Ok(take(out))
    }

    /// Decrypt what [`protect`] made for this Windows user or this computer.
    pub fn unprotect(purpose: &[u8], data: &[u8]) -> anyhow::Result<Vec<u8>> {
        let (input, entropy) = (blob(data), blob(purpose));
        let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
        // SAFETY: as above.
        let ok = unsafe {
            CryptUnprotectData(&input, std::ptr::null_mut(), &entropy, std::ptr::null(), std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        };
        if ok == 0 {
            anyhow::bail!("Windows couldn't decrypt the data (it was saved by another Windows user or on another computer)");
        }
        Ok(take(out))
    }
}

#[cfg(not(windows))]
mod dpapi {
    pub fn protect(_purpose: &[u8], data: &[u8], _here: bool) -> anyhow::Result<Vec<u8>> {
        Ok(data.to_vec())
    }
    pub fn unprotect(_purpose: &[u8], data: &[u8]) -> anyhow::Result<Vec<u8>> {
        Ok(data.to_vec())
    }
}

/// `data` encrypted for this Windows user (for this computer, in the Windows service).
pub fn seal(purpose: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    dpapi::protect(purpose, data, for_this_computer())
}

/// What [`seal`] made, back as it was.
pub fn unseal(purpose: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    dpapi::unprotect(purpose, data)
}

/// `text` encrypted for this Windows user, as base64 (to keep in a setting or a column).
pub fn seal_text(purpose: &[u8], text: &str) -> Result<String> {
    Ok(STANDARD.encode(seal(purpose, text.as_bytes())?))
}

/// [`seal_text`], always for this computer: for what must still work when the records are opened
/// by the Windows service instead of the app, or by another Windows user here.
pub fn seal_text_here(purpose: &[u8], text: &str) -> Result<String> {
    Ok(STANDARD.encode(dpapi::protect(purpose, text.as_bytes(), true)?))
}

/// What [`seal_text`] or [`seal_text_here`] made, back as text.
pub fn unseal_text(purpose: &[u8], text: &str) -> Result<String> {
    Ok(String::from_utf8(unseal(purpose, &STANDARD.decode(text)?)?)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sealed_text_comes_back_only_for_its_own_purpose() {
        let sealed = seal_text(AI_KEY, "[0.1,0.2]").unwrap();
        assert!(!sealed.contains("0.1"));
        assert_eq!(unseal_text(AI_KEY, &sealed).unwrap(), "[0.1,0.2]");
        if cfg!(windows) {
            assert!(unseal_text(SHARE, &sealed).is_err(), "another purpose can't open it");
        }
        let here = seal_text_here(SECOND_STEP, "0102").unwrap();
        assert_eq!(unseal_text(SECOND_STEP, &here).unwrap(), "0102");
    }
}
