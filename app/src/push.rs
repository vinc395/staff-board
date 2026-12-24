//! Push notifications, built in: what [`board_store::notices`] wrote down is brought to each device.
//!
//! - Browsers, and iPhones and iPads with Staff Board on the Home Screen: Web Push. The message is
//!   locked for that one browser (RFC 8291) and signed with this server's own key (VAPID, RFC 8292);
//!   the push service of Google, Mozilla, Microsoft or Apple only carries it and can't read it.
//! - The Android app keeps a line open to this server itself (web::live): nobody is in between.
//! - The iOS app: Apple's push service, with the owner's own Apple key.
//!
//! A message stays with the server until the service took it, or the phone said it has it; what
//! doesn't get through is tried again, a little later each time. A device whose browser says it has
//! gone is forgotten.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use axum::http::Uri;
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD as B64};
use board_store::notices::{self, Delivery};
use board_store::{Store, reminders, set, setting};
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};
use ring::{aead, agreement, hmac};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::watch;

use crate::web::App;
use crate::{outgoing, sealed};

const VAPID: &str = "vapid";
pub const APPLE: &str = "apple";

/// Where browsers' push addresses may be. Nothing else is ever asked: an address is given by a page,
/// and this server must not be sent to other computers with it.
const SERVICES: &[&str] = &["fcm.googleapis.com", "updates.push.services.mozilla.com", "web.push.apple.com"];
const SERVICE_ENDINGS: &[&str] = &[".push.apple.com", ".notify.windows.com", ".push.services.mozilla.com"];

pub fn allowed_address(address: &str) -> bool {
    let Ok(u) = address.parse::<Uri>() else { return false };
    let (host, port) = (u.host().unwrap_or("").to_ascii_lowercase(), u.port_u16());
    if cfg!(debug_assertions) && u.scheme_str() == Some("http") && host == "127.0.0.1" {
        return true;
    }
    let plain = u.authority().is_some_and(|a| !a.as_str().contains('@'));
    u.scheme_str() == Some("https") && plain && port.is_none_or(|p| p == 443) && (SERVICES.contains(&host.as_str()) || SERVICE_ENDINGS.iter().any(|e| host.ends_with(e)))
}

/// Base64 as browsers give it, with or without its padding.
fn bytes(text: &str) -> Option<Vec<u8>> {
    B64.decode(text.trim_end_matches('=').replace('+', "-").replace('/', "_")).ok()
}

pub fn check_browser(address: &str, p256dh: &str, auth: &str) -> Result<(), String> {
    if !allowed_address(address) {
        return Err("This browser uses a push service Staff Board doesn't know. Try Chrome, Edge, Firefox or Safari.".into());
    }
    let key = bytes(p256dh).is_some_and(|k| k.len() == 65 && k[0] == 4);
    if key && bytes(auth).is_some_and(|a| a.len() == 16) { Ok(()) } else { Err("The browser's push address isn't complete. Reload the page and try again.".into()) }
}

/// Apple's key, as the owner put it in.
#[derive(Clone, Serialize, Deserialize)]
pub struct Apple {
    pub key: String,
    pub key_id: String,
    pub team_id: String,
    pub bundle_id: String,
    pub sandbox: bool,
}

struct AppleReady {
    how: Apple,
    pair: EcdsaKeyPair,
    /// Apple wants the same proof used for a while: at least 20 minutes, at most an hour.
    proof: Mutex<Option<(Instant, String)>>,
}

/// Lock and key for the push services, and the worker's bell.
pub struct Post {
    pair: EcdsaKeyPair,
    public: String,
    apple: Mutex<Option<Arc<AppleReady>>>,
    client: outgoing::Client,
    bell: tokio::sync::Notify,
    closing: watch::Sender<bool>,
}

fn pair(der: &[u8]) -> Result<EcdsaKeyPair> {
    EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, der, &SystemRandom::new()).map_err(|e| anyhow!("the key can't be used: {e}"))
}

impl Apple {
    fn ready(self) -> Result<AppleReady> {
        let inside: String = self.key.lines().filter(|l| !l.contains("-----")).collect::<String>().split_whitespace().collect();
        if !self.key.contains("BEGIN PRIVATE KEY") {
            bail!("That isn't Apple's key file: it is called AuthKey_….p8 and starts with BEGIN PRIVATE KEY");
        }
        let pair = pair(&STANDARD.decode(inside).context("the key file isn't whole")?)?;
        Ok(AppleReady { how: self, pair, proof: Mutex::default() })
    }
    pub fn check(&self) -> Result<()> {
        self.clone().ready().map(|_| ())
    }
}

impl Post {
    /// This server's own key: made the first time. One that was sealed on another computer can't be
    /// opened here: then there is a new one, and browsers register again by themselves.
    pub fn new(store: &Store) -> Result<Self> {
        let kept = store.read(|c| setting(c, VAPID))?;
        let had = kept.as_deref().and_then(|k| sealed::unseal_text(sealed::PUSH_KEY, k).ok()).and_then(|t| STANDARD.decode(t).ok());
        let der = match had {
            Some(d) => d,
            None => {
                let made = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new()).map_err(|e| anyhow!("making a key: {e}"))?;
                let sealed = sealed::seal_text_here(sealed::PUSH_KEY, &STANDARD.encode(made.as_ref()))?;
                store.change(|tx| {
                    tx.execute("DELETE FROM devices WHERE kind = 'browser'", [])?;
                    set(tx, VAPID, Some(&sealed))
                })?;
                made.as_ref().to_vec()
            }
        };
        let pair = pair(&der)?;
        let public = B64.encode(pair.public_key().as_ref());
        let post = Self { pair, public, apple: Mutex::default(), client: Default::default(), bell: Default::default(), closing: watch::channel(false).0 };
        post.look_at_apple(store);
        Ok(post)
    }

    pub fn public_key(&self) -> &str {
        &self.public
    }

    pub fn ring(&self) {
        self.bell.notify_one();
    }

    pub fn closing(&self) -> watch::Receiver<bool> {
        self.closing.subscribe()
    }

    pub fn close(&self) {
        let _ = self.closing.send(true);
    }

    pub fn apple_ready(&self) -> bool {
        self.apple.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }

    /// Read Apple's key again, after the owner changed it.
    pub fn look_at_apple(&self, store: &Store) {
        let how = apple_kept(store).and_then(|a| a.ready().inspect_err(|e| tracing::warn!("Apple's key: {e:#}")).ok());
        *self.apple.lock().unwrap_or_else(|e| e.into_inner()) = how.map(Arc::new);
    }

    /// Prove to a push service who sends: a signed note for that service, good for half a day.
    fn proof(&self, address: &str, contact: &str) -> Result<String> {
        let u: Uri = address.parse()?;
        let origin = format!("{}://{}", u.scheme_str().unwrap_or("https"), u.authority().context("an address without a name")?);
        let until = chrono::Utc::now().timestamp() + 12 * 3600;
        let jwt = signed(&self.pair, &json!({"typ": "JWT", "alg": "ES256"}), &json!({"aud": origin, "exp": until, "sub": contact}))?;
        Ok(format!("vapid t={jwt}, k={}", self.public))
    }
}

pub fn apple_kept(store: &Store) -> Option<Apple> {
    let kept = store.read(|c| setting(c, APPLE)).ok()??;
    serde_json::from_str(&sealed::unseal_text(sealed::PUSH_KEY, &kept).ok()?).ok()
}

fn signed(pair: &EcdsaKeyPair, head: &serde_json::Value, claims: &serde_json::Value) -> Result<String> {
    let text = format!("{}.{}", B64.encode(head.to_string()), B64.encode(claims.to_string()));
    let sig = pair.sign(&SystemRandom::new(), text.as_bytes()).map_err(|_| anyhow!("signing"))?;
    Ok(format!("{text}.{}", B64.encode(sig.as_ref())))
}

/// Lock a message for one browser (RFC 8291, with the one record of RFC 8188's aes128gcm).
pub fn lock(message: &[u8], p256dh: &str, auth: &str) -> Result<Vec<u8>> {
    let (theirs, auth) = (bytes(p256dh).context("the browser's key")?, bytes(auth).context("the browser's secret")?);
    // One record of 4096 bytes at most, of which 103 aren't the message.
    if message.len() > 3990 {
        bail!("the message is too long");
    }
    let rng = SystemRandom::new();
    let fail = |_| anyhow!("locking a message");
    let own = agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &rng).map_err(fail)?;
    let public = own.compute_public_key().map_err(fail)?;
    let salt: [u8; 16] = ring::rand::generate(&rng).map_err(fail)?.expose();
    let (key, nonce) = agreement::agree_ephemeral(own, &agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, &theirs), |shared| keys(shared, &auth, &theirs, public.as_ref(), &salt)).map_err(fail)?;
    let mut inside = message.to_vec();
    inside.push(2); // the last record
    let lock = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM, &key).map_err(fail)?);
    lock.seal_in_place_append_tag(aead::Nonce::assume_unique_for_key(nonce), aead::Aad::empty(), &mut inside).map_err(fail)?;
    let mut out = salt.to_vec();
    out.extend_from_slice(&4096u32.to_be_bytes());
    out.push(public.as_ref().len() as u8);
    out.extend_from_slice(public.as_ref());
    out.extend_from_slice(&inside);
    Ok(out)
}

fn keys(shared: &[u8], auth: &[u8], theirs: &[u8], ours: &[u8], salt: &[u8]) -> ([u8; 16], [u8; 12]) {
    let mac = |key: &[u8], parts: &[&[u8]]| {
        let mut c = hmac::Context::with_key(&hmac::Key::new(hmac::HMAC_SHA256, key));
        parts.iter().for_each(|p| c.update(p));
        c.sign()
    };
    let first = mac(auth, &[shared]);
    let ikm = mac(first.as_ref(), &[b"WebPush: info\0", theirs, ours, &[1]]);
    let prk = mac(salt, &[ikm.as_ref()]);
    let (k, n) = (mac(prk.as_ref(), &[b"Content-Encoding: aes128gcm\0", &[1]]), mac(prk.as_ref(), &[b"Content-Encoding: nonce\0", &[1]]));
    let (mut key, mut nonce) = ([0; 16], [0; 12]);
    key.copy_from_slice(&k.as_ref()[..16]);
    nonce.copy_from_slice(&n.as_ref()[..12]);
    (key, nonce)
}

// ----- sending ------------------------------------------------------------------------------------------------

enum Went {
    Taken,
    /// The device has gone for good.
    Gone,
    Later(String),
}

/// What can't wait for the phone to be picked up.
fn pressing(kind: &str) -> bool {
    !matches!(kind, "moved" | "digest" | "board")
}

async fn to_browser(app: &App, d: &Delivery, contact: &str) -> Went {
    let (Some(p), Some(a)) = (&d.device.p256dh, &d.device.auth) else { return Went::Gone };
    if !allowed_address(&d.device.address) {
        return Went::Gone;
    }
    let made = lock(d.message.to_string().as_bytes(), p, a).and_then(|b| Ok((b, app.push.proof(&d.device.address, contact)?)));
    let (body, proof) = match made {
        Ok(m) => m,
        Err(e) => return Went::Later(format!("{e:#}")),
    };
    let kind = d.message["kind"].as_str().unwrap_or("");
    let headers = [
        ("authorization", proof),
        ("content-encoding", "aes128gcm".into()),
        ("content-type", "application/octet-stream".into()),
        ("ttl", (2 * 86_400).to_string()),
        ("urgency", if pressing(kind) { "high" } else { "normal" }.into()),
    ];
    match app.push.client.post(&d.device.address, &headers, body).await {
        Ok(s) if (200..300).contains(&s.status) => Went::Taken,
        Ok(s) if matches!(s.status, 404 | 410) => Went::Gone,
        Ok(s) => Went::Later(format!("the browser's push service answered {}: {}", s.status, short(&s.body))),
        Err(e) => Went::Later(format!("the browser's push service can't be reached: {e}")),
    }
}

fn short(body: &[u8]) -> String {
    String::from_utf8_lossy(body).split_whitespace().collect::<Vec<_>>().join(" ").chars().take(120).collect()
}

async fn to_iphone(app: &App, d: &Delivery) -> Went {
    let Some(apple) = app.push.apple.lock().unwrap_or_else(|e| e.into_inner()).clone() else {
        return Went::Later("Apple's push key isn't set up yet (Settings, iPhone app)".into());
    };
    let proof = {
        let mut kept = apple.proof.lock().unwrap_or_else(|e| e.into_inner());
        match &*kept {
            Some((at, p)) if at.elapsed() < Duration::from_secs(40 * 60) => p.clone(),
            _ => match signed(&apple.pair, &json!({"alg": "ES256", "kid": apple.how.key_id}), &json!({"iss": apple.how.team_id, "iat": chrono::Utc::now().timestamp()})) {
                Ok(p) => {
                    *kept = Some((Instant::now(), p.clone()));
                    p
                }
                Err(e) => return Went::Later(format!("{e:#}")),
            },
        }
    };
    let m = &d.message;
    let body = json!({"aps": {"alert": {"title": m["title"], "body": m["body"]}, "badge": m["unread"], "sound": "default", "thread-id": m["link"]}, "link": m["link"], "id": m["id"], "kind": m["kind"]});
    let headers = [
        ("authorization", format!("bearer {proof}")),
        ("apns-topic", apple.how.bundle_id.clone()),
        ("apns-push-type", "alert".into()),
        ("apns-priority", if pressing(m["kind"].as_str().unwrap_or("")) { "10" } else { "5" }.into()),
        ("apns-expiration", (chrono::Utc::now().timestamp() + 2 * 86_400).to_string()),
        ("content-type", "application/json".into()),
    ];
    let service = if apple.how.sandbox { "https://api.sandbox.push.apple.com" } else { "https://api.push.apple.com" };
    // (A debug build can be tried with a stand-in on this computer: tools/try-push.js.)
    let stand_in = std::env::var("STAFF_BOARD_APPLE").ok().filter(|a| cfg!(debug_assertions) && a.starts_with("http://127.0.0.1:"));
    match app.push.client.post(&format!("{}/3/device/{}", stand_in.as_deref().unwrap_or(service), d.device.address), &headers, body.to_string().into_bytes()).await {
        Ok(s) if s.status == 200 => Went::Taken,
        Ok(s) if s.status == 410 => Went::Gone,
        // (Most often the wrong one of Apple's two services: the device is fine, so it isn't forgotten.)
        Ok(s) if short(&s.body).contains("BadDeviceToken") => Went::Later("Apple doesn't know this device where it was asked. Under Settings, iPhone app, look at the tick “put on the phone with xtool or Xcode”: it must be on for such an app, and off for one from TestFlight or the App Store".into()),
        Ok(s) => {
            if short(&s.body).contains("ProviderToken") {
                *apple.proof.lock().unwrap_or_else(|e| e.into_inner()) = None;
            }
            Went::Later(format!("Apple answered {}: {}", s.status, short(&s.body)))
        }
        Err(e) => Went::Later(format!("Apple's push service can't be reached: {e}")),
    }
}

/// Send what is due, some at a time. How many were waiting.
async fn round(app: &App) -> Result<usize> {
    let due = app.store.read(|c| notices::to_send(c, 60))?;
    let many = due.len();
    // (Push services want to know whom to write to when something is wrong with this server.)
    let contact = app.outside_names().first().map_or_else(|| "mailto:admin@example.com".to_string(), |h| format!("https://{h}"));
    let (mut going, few) = (tokio::task::JoinSet::new(), Arc::new(tokio::sync::Semaphore::new(8)));
    for d in due {
        let (app, contact, few) = (app.clone(), contact.clone(), few.clone());
        going.spawn(async move {
            let _turn = few.acquire_owned().await;
            let went = if d.device.kind == "ios" { to_iphone(&app, &d).await } else { to_browser(&app, &d, &contact).await };
            let kept = app.store.change(|tx| match &went {
                Went::Taken => notices::delivered(tx, d.device.id, &[d.notice]),
                Went::Gone => notices::device_gone(tx, d.device.id),
                Went::Later(why) => notices::try_later(tx, d.device.id, d.notice, d.tries, why),
            });
            if let Err(e) = kept {
                tracing::error!("noting a delivery: {e}");
            }
            if let Went::Later(why) = went {
                tracing::info!("a notification is tried again later: {why}");
            }
        });
    }
    while going.join_next().await.is_some() {}
    Ok(many)
}

/// Send as soon as there is something, and look again every 15 seconds (quiet hours that end,
/// second tries).
pub async fn run(app: App) {
    loop {
        match round(&app).await {
            // (More than one round's worth: go straight on.)
            Ok(60) => continue,
            Ok(_) => {}
            Err(e) => tracing::error!("sending notifications: {e:#}"),
        }
        tokio::select! {
            _ = app.push.bell.notified() => {}
            _ = tokio::time::sleep(Duration::from_secs(15)) => {}
        }
    }
}

/// Reminders and daily summaries, looked at every half minute.
pub async fn clock(app: App) {
    let mut n = 0u32;
    loop {
        let done = app.store.change(|tx| {
            if n % 240 == 0 {
                notices::tidy(tx)?;
            }
            reminders::run(tx, chrono::Local::now().naive_local())
        });
        if let Err(e) = done {
            tracing::error!("reminders: {e}");
        }
        app.imports.tidy();
        n = n.wrapping_add(1);
        tokio::time::sleep(Duration::from_secs(30)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_push_services_of_browsers_are_ever_asked() {
        for ok in ["https://fcm.googleapis.com/fcm/send/x", "https://updates.push.services.mozilla.com/wpush/v2/x", "https://web.push.apple.com/x", "https://wns2-sg2p.notify.windows.com/w/?token=x"] {
            assert!(allowed_address(ok), "{ok}");
        }
        for not in [
            "http://fcm.googleapis.com/x",
            "https://192.168.1.1/x",
            "https://fcm.googleapis.com.evil.example/x",
            "https://fcm.googleapis.com@evil.example/x",
            "https://evilnotify.windows.com/",
            "https://fcm.googleapis.com:8443/x",
            "https://localhost/x",
            "file:///x",
            "",
        ] {
            assert!(!allowed_address(not), "{not}");
        }
    }

    #[test]
    fn a_locked_message_opens_with_the_browsers_key_only() {
        let rng = SystemRandom::new();
        let theirs = agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &rng).unwrap();
        let public = theirs.compute_public_key().unwrap().as_ref().to_vec();
        let auth = [7u8; 16];
        let body = lock("Order cones – 雙語".as_bytes(), &B64.encode(&public), &B64.encode(auth)).unwrap();
        let (salt, ours) = (body[..16].to_vec(), body[21..86].to_vec());
        assert_eq!((&body[16..20], body[20]), (&4096u32.to_be_bytes()[..], 65));
        let (key, nonce) = agreement::agree_ephemeral(theirs, &agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, &ours), |s| keys(s, &auth, &public, &ours, &salt)).unwrap();
        let mut inside = body[86..].to_vec();
        let open = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM, &key).unwrap());
        let text = open.open_in_place(aead::Nonce::assume_unique_for_key(nonce), aead::Aad::empty(), &mut inside).unwrap();
        assert_eq!(text.split_last(), Some((&2u8, "Order cones – 雙語".as_bytes())));
        assert!(lock(&[b'x'; 4000], &B64.encode(&public), &B64.encode(auth)).is_err());
    }

    /// The worked example of RFC 8291, section 5 and appendix A.
    #[test]
    fn the_keys_are_those_of_the_standards_example() {
        let b = |t: &str| B64.decode(t).unwrap();
        let shared = b("kyrL1jIIOHEzg3sM2ZWRHDRB62YACZhhSlknJ672kSs");
        let (auth, salt) = (b("BTBZMqHH6r4Tts7J_aSIgg"), b("DGv6ra1nlYgDCS1FRnbzlw"));
        let theirs = b("BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4");
        let ours = b("BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8");
        let (key, nonce) = keys(&shared, &auth, &theirs, &ours, &salt);
        assert_eq!((B64.encode(key), B64.encode(nonce)), ("oIhVW04MRdy2XN9CiKLxTg".into(), "4h_95klXJ5E_qnoN".into()));
    }
}
