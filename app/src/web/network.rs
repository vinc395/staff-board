//! Where a request comes from (the office network, or the internet through the Cloudflare Tunnel),
//! and the limit on wrong passwords.
//!
//! A Cloudflare Tunnel runs `cloudflared` on this computer, so its requests arrive from this computer
//! (127.0.0.1) carrying Cloudflare's headers. The office's computers, phones and tablets connect
//! straight from a private address. Anything else counts as outside.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::extract::FromRequestParts;
use axum::http::HeaderMap;
use axum::http::header::USER_AGENT;
use axum::http::request::Parts;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Via {
    /// This computer, or a device on the office network.
    Office,
    /// The internet, through the Cloudflare Tunnel (or any other forwarding).
    Outside,
}

/// Where the current request came from. The guard works it out for every request.
#[derive(Debug, Clone)]
pub struct Client {
    pub via: Via,
    /// The device's address, as far as it is known (Cloudflare's CF-Connecting-IP from outside).
    pub ip: Option<IpAddr>,
    /// Over https, so cookies can be marked Secure.
    pub https: bool,
}

impl Client {
    pub fn in_office(&self) -> bool {
        self.via == Via::Office
    }
    /// Where it is, for the security record.
    pub fn place(&self) -> String {
        let ip = self.ip.map(|ip| format!(", {}", ip.to_canonical())).unwrap_or_default();
        if self.this_computer() { "this computer".into() } else { format!("{}{ip}", if self.in_office() { "office" } else { "internet" }) }
    }
    /// The main copy's own computer, not something that came in through the tunnel.
    pub fn this_computer(&self) -> bool {
        self.in_office() && self.ip.is_some_and(|ip| ip.is_loopback())
    }
}

impl<S: Send + Sync> FromRequestParts<S> for Client {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        // The guard sets it for every request; without it, assume the least trusted.
        Ok(parts.extensions.get::<Client>().cloned().unwrap_or(Client { via: Via::Outside, ip: None, https: false }))
    }
}

/// Marks a request that came over the main copy's own https (crate::tls).
#[derive(Debug, Clone, Copy)]
pub struct Https;

/// Addresses that only exist inside a local network.
pub fn is_private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => is_private(IpAddr::V4(v4)),
            // fc00::/7 (unique local) and fe80::/10 (link-local)
            None => (v6.segments()[0] & 0xfe00) == 0xfc00 || (v6.segments()[0] & 0xffc0) == 0xfe80,
        },
    }
}

fn forwarded(headers: &HeaderMap) -> bool {
    ["cf-connecting-ip", "cf-ray", "x-forwarded-for", "x-forwarded-host", "forwarded"].iter().any(|h| headers.contains_key(*h))
}

pub fn classify(peer: SocketAddr, own_https: bool, headers: &HeaderMap) -> Client {
    let ip = peer.ip().to_canonical();
    if forwarded(headers) {
        // Cloudflare's note of the real address counts only when the request comes through cloudflared
        // on this computer; a device on the Wi-Fi could make it up.
        let real = headers.get("cf-connecting-ip").and_then(|v| v.to_str().ok()).and_then(|s| s.trim().parse().ok()).filter(|_| ip.is_loopback());
        let https = own_https || headers.get("x-forwarded-proto").and_then(|v| v.to_str().ok()).is_some_and(|p| p.eq_ignore_ascii_case("https"));
        return Client { via: Via::Outside, ip: Some(real.unwrap_or(ip)), https };
    }
    let via = if ip.is_loopback() || is_private(ip) { Via::Office } else { Via::Outside };
    Client { via, ip: Some(ip), https: own_https }
}

/// `board.example.com` from what someone typed, such as `https://board.example.com/`. None if it isn't
/// a domain name.
pub fn normalise_host(s: &str) -> Option<String> {
    let s = s.trim().to_ascii_lowercase();
    let s = s.trim_start_matches("https://").trim_start_matches("http://");
    let s = s.split('/').next().unwrap_or("").trim_end_matches('.');
    let ok = s.len() <= 253
        && s.contains('.')
        && s.split('.').all(|l| !l.is_empty() && l.len() <= 63 && !l.starts_with('-') && !l.ends_with('-') && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
        && s.parse::<IpAddr>().is_err();
    ok.then(|| s.to_string())
}

/// The name in a Host header, without its port.
pub fn host_name(host: &str) -> &str {
    if host.starts_with('[') {
        return host.split(']').next().unwrap_or("").trim_start_matches('[');
    }
    host.split(':').next().unwrap_or("")
}

/// Whether the main copy answers to this name inside the office: another one means a website that
/// points its own name here.
pub fn office_host(host: &str) -> bool {
    let name = host_name(host);
    name.eq_ignore_ascii_case("localhost")
        || name.eq_ignore_ascii_case(&crate::tls::computer_name())
        || name.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback() || is_private(ip))
}

/// What a device calls itself, for lists of devices: "Chrome on Windows", "Staff Board on Android".
pub fn device(headers: &HeaderMap) -> String {
    let ua = headers.get(USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or("");
    let has = |s: &str| ua.contains(s);
    let system = if has("iPad") {
        "iPad"
    } else if has("iPhone") {
        "iPhone"
    } else if has("Android") {
        if has("Mobile") { "Android phone" } else { "Android tablet" }
    } else if has("Windows") {
        "Windows"
    } else if has("Mac OS X") {
        "Mac"
    } else if has("Linux") {
        "Linux"
    } else {
        "a device"
    };
    let app = if has("StaffBoard") {
        crate::APP_NAME
    } else if has("Edg/") || has("EdgA/") || has("EdgiOS/") {
        "Edge"
    } else if has("Firefox/") || has("FxiOS/") {
        "Firefox"
    } else if has("Chrome/") || has("CriOS/") {
        "Chrome"
    } else if has("Safari/") {
        "Safari"
    } else {
        "A browser"
    };
    format!("{app} on {system}")
}

/// Failed sign-ins, so passwords can't be guessed by trying many. Each of these pauses for 15 minutes:
/// 5 wrong tries for one name from one address, 50 for one name from everywhere, 20 from one address.
/// So someone who types wrong passwords for a colleague's name locks out themselves, not the
/// colleague; and the office and the internet are counted apart. Codes of the second step have a count
/// of their own, 5 for a name wherever they come from: only who knows the password gets that far.
/// Wrong keys (AI assistants, phones, calendars) are counted apart from passwords.
#[derive(Default)]
pub struct Throttle {
    fails: Mutex<Counts>,
}

const WINDOW: Duration = Duration::from_secs(15 * 60);
/// The most names and addresses counted at once.
const MOST_COUNTED: usize = 10_000;
type Counts = HashMap<String, (u32, Instant)>;

impl Throttle {
    fn limit(key: &str) -> u32 {
        match key.split(':').next() {
            Some("user" | "code") => 5,
            Some("name") => 50,
            _ => 20,
        }
    }

    fn zone(client: &Client) -> &'static str {
        if client.in_office() { "office" } else { "outside" }
    }

    fn short(username: &str) -> String {
        username.trim().chars().take(100).collect::<String>().to_lowercase()
    }

    pub fn keys(username: &str, client: &Client) -> Vec<String> {
        let (name, zone, at) = (Self::short(username), Self::zone(client), Self::address(client));
        let mut keys = vec![format!("user:{zone}:{name}\n{}", at.as_deref().unwrap_or("")), format!("name:{zone}:{name}")];
        keys.extend(at);
        keys
    }

    /// For the codes of the second step.
    pub fn codes(username: &str, client: &Client) -> Vec<String> {
        let mut keys = vec![format!("code:{}:{}", Self::zone(client), Self::short(username))];
        keys.extend(Self::address(client));
        keys
    }

    /// For programs and phones that come with a key.
    pub fn for_a_key(client: &Client) -> Vec<String> {
        Self::address(client).map(|a| format!("key:{a}")).into_iter().collect()
    }

    fn address(client: &Client) -> Option<String> {
        // On the internet one connection has a whole block of IPv6 addresses to try from, so the block
        // counts as one address.
        Some(match client.ip? {
            IpAddr::V6(v6) if v6.to_ipv4_mapped().is_none() && !v6.is_loopback() && !is_private(IpAddr::V6(v6)) => {
                let s = v6.segments();
                format!("ip:{:x}:{:x}:{:x}:{:x}::/64", s[0], s[1], s[2], s[3])
            }
            ip => format!("ip:{}", ip.to_canonical()),
        })
    }

    fn counts(&self) -> std::sync::MutexGuard<'_, Counts> {
        self.fails.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Count a try before it is looked at, so tries sent at the same moment can't all slip in under
    /// the limit. False when paused: it isn't counted then, and mustn't be looked at.
    pub fn start(&self, keys: &[String]) -> bool {
        let mut map = self.counts();
        if keys.iter().any(|k| map.get(k).is_some_and(|(n, at)| at.elapsed() < WINDOW && *n >= Self::limit(k))) {
            return false;
        }
        for k in keys {
            if map.len() >= MOST_COUNTED && !map.contains_key(k) {
                map.retain(|_, (_, at)| at.elapsed() < WINDOW);
                // Still full: the least wrong goes, the oldest of those first, so made-up names don't
                // push out one that is paused.
                if map.len() >= MOST_COUNTED
                    && let Some(least) = map.iter().min_by_key(|(_, (n, at))| (*n, *at)).map(|(k, _)| k.clone())
                {
                    map.remove(&least);
                }
            }
            let entry = map.entry(k.clone()).or_insert((0, Instant::now()));
            if entry.1.elapsed() >= WINDOW {
                *entry = (0, Instant::now());
            }
            entry.0 += 1;
        }
        true
    }

    /// It was right after all: the count of this name here is cleared, and this try doesn't count for
    /// the others.
    pub fn right(&self, keys: &[String]) {
        let mut map = self.counts();
        for k in keys {
            if k.starts_with("user:") || k.starts_with("code:") {
                map.remove(k);
            } else if let Some(e) = map.get_mut(k) {
                e.0 = e.0.saturating_sub(1);
            }
        }
    }

    /// A new password from the owner lifts the pause on that name.
    pub fn forget(&self, username: &str) {
        let name = Self::short(username);
        self.counts().retain(|k, _| {
            let mut parts = k.splitn(3, ':');
            !matches!(parts.next(), Some("user" | "name" | "code")) || parts.nth(1).and_then(|n| n.split('\n').next()) != Some(name.as_str())
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(all: &[(&'static str, &str)]) -> HeaderMap {
        all.iter().map(|(k, v)| (axum::http::HeaderName::from_static(k), v.parse().unwrap())).collect()
    }

    #[test]
    fn what_comes_through_the_tunnel_is_outside_and_a_device_cannot_pretend() {
        let here: SocketAddr = "127.0.0.1:5".parse().unwrap();
        let c = classify(here, false, &headers(&[("cf-connecting-ip", "203.0.113.9"), ("cf-ray", "x"), ("x-forwarded-proto", "https")]));
        assert_eq!((c.via, c.ip.unwrap().to_string(), c.https, c.this_computer()), (Via::Outside, "203.0.113.9".into(), true, false));
        assert!(classify(here, false, &headers(&[])).this_computer());
        // On the Wi-Fi, saying 127.0.0.1 in a header helps nobody.
        let c = classify("192.168.1.7:5".parse().unwrap(), true, &headers(&[("cf-connecting-ip", "127.0.0.1")]));
        assert_eq!((c.via, c.ip.unwrap().to_string(), c.this_computer()), (Via::Outside, "192.168.1.7".into(), false));
        assert_eq!(classify("8.8.8.8:5".parse().unwrap(), false, &headers(&[])).via, Via::Outside);
        assert_eq!(classify("[::ffff:192.168.1.7]:5".parse().unwrap(), true, &headers(&[])).via, Via::Office);
    }

    #[test]
    fn names_the_main_copy_answers_to() {
        for ok in ["127.0.0.1:8770", "localhost:8770", "[::1]:8770", "192.168.1.20:8773", "10.0.0.4"] {
            assert!(office_host(ok), "{ok}");
        }
        for no in ["evil.example:8770", "8.8.8.8", "", "127.0.0.1.evil.example"] {
            assert!(!office_host(no), "{no}");
        }
        assert_eq!(normalise_host(" https://Board.Example.com/x ").as_deref(), Some("board.example.com"));
        for no in ["localhost", "192.168.1.20", "a b.com", "-x.com", ""] {
            assert_eq!(normalise_host(no), None, "{no}");
        }
    }

    #[test]
    fn five_wrong_tries_pause_a_name_and_nobody_locks_a_colleague_out() {
        let t = Throttle::default();
        let outside = Client { via: Via::Outside, ip: Some("203.0.113.9".parse().unwrap()), https: true };
        let office = Client { via: Via::Office, ip: Some("192.168.1.7".parse().unwrap()), https: true };
        let keys = Throttle::keys("Aina", &outside);
        assert!((0..5).all(|_| t.start(&keys)) && !t.start(&keys));
        assert!(t.start(&Throttle::keys("aina", &office)));
        t.forget("aina");
        assert!(t.start(&keys));
        t.right(&keys);
        assert!((0..5).all(|_| t.start(&keys)));
        // Someone else on the internet still gets in, until very many addresses tried this name.
        let from = |n: u32| Client { via: Via::Outside, ip: Some(std::net::Ipv4Addr::from(0xcb00_7200 + n).into()), https: true };
        assert!(t.start(&Throttle::keys("aina", &from(1))));
        assert!((2..200).filter(|n| t.start(&Throttle::keys("aina", &from(*n)))).count() < 50);
        assert!(!t.start(&Throttle::keys("aina", &from(201))));
        assert!(t.start(&Throttle::keys("aina", &office)));
        t.forget("Aina ");
        assert!(t.start(&Throttle::keys("aina", &from(201))));
        // Codes: five, from wherever. Wrong keys never pause passwords.
        assert!((0..5).all(|n| t.start(&Throttle::codes("ben", &from(300 + n)))) && !t.start(&Throttle::codes("ben", &from(310))));
        let there = from(400);
        assert_eq!((0..30).filter(|_| t.start(&Throttle::for_a_key(&there))).count(), 20);
        assert!(t.start(&Throttle::keys("ben", &there)));
    }
}
