//! https between the main copy and the other computers.
//!
//! The main copy makes its own small certificate authority once and keeps it in the data folder
//! (`https`, its key sealed for this computer). It may only vouch for private office addresses and
//! this server's own name (name constraints), so even a stolen key couldn't pass for a website.
//! Each start, and once a month, it signs a fresh certificate for the server's addresses.
//!
//! Another computer is told the server's address and a connection code: twelve letters worked out
//! from the authority's certificate. It reads the certificate from the server, works the code out
//! itself, and only when the two agree does it keep the certificate. From then on it trusts that
//! authority and nothing else, whatever address the server has ([`Office`]).

use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use axum::Router;
use axum::extract::ConnectInfo;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use hyper_util::server::graceful::GracefulShutdown;
use hyper_util::service::TowerToHyperService;
use rcgen::{
    BasicConstraints, CertificateParams, CidrSubnet, DistinguishedName, DnType, ExtendedKeyUsagePurpose, GeneralSubtree, IsCa, Issuer, KeyPair, KeyUsagePurpose,
    NameConstraints, SanType,
};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::server::{ClientHello, ParsedCertificate, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use rustls::{DigitallySignedStruct, SignatureScheme};
use serde::{Deserialize, Serialize};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::{TlsAcceptor, TlsConnector};
use tower::ServiceExt;

use crate::sealed;

/// Letters and digits that can't be taken for one another: 32 of them, five bits each.
const PLAIN: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

// ----- the main copy's authority ----------------------------------------------------------------

/// The authority as it is kept: its certificate, its key, and the names it may vouch for.
#[derive(Clone, Serialize, Deserialize)]
pub struct Authority {
    certificate: String,
    /// The key (PEM). Sealed in the file, plain only in memory and inside a locked backup.
    key: String,
    names: Vec<String>,
}

const FOLDER: &str = "https";
const KEPT: &str = "authority.json";

/// A computer's name as a certificate can hold it.
fn tidy_name(name: &str) -> Option<String> {
    let n = name.trim().to_ascii_lowercase();
    (!n.is_empty() && n.len() <= 63 && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')).then_some(n)
}

/// This computer's own name on the network.
pub fn computer_name() -> String {
    std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_else(|_| "this-computer".into())
}

/// The authority's details: always the same for the same names, so a certificate made later is
/// signed by the same authority the other computers trust.
fn authority_params(names: &[String]) -> Result<CertificateParams> {
    let mut p = CertificateParams::new(Vec::<String>::new())?;
    let mut dn = DistinguishedName::new();
    dn.push(DnType::CommonName, "Staff Board (this office's server)");
    dn.push(DnType::OrganizationName, "Staff Board");
    p.distinguished_name = dn;
    p.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    p.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign, KeyUsagePurpose::DigitalSignature];
    let v4 = |a: [u8; 4], m: [u8; 4]| GeneralSubtree::IpAddress(CidrSubnet::V4(a, m));
    let mut permitted = vec![
        v4([10, 0, 0, 0], [255, 0, 0, 0]),
        v4([172, 16, 0, 0], [255, 240, 0, 0]),
        v4([192, 168, 0, 0], [255, 255, 0, 0]),
        v4([169, 254, 0, 0], [255, 255, 0, 0]),
        v4([127, 0, 0, 0], [255, 0, 0, 0]),
    ];
    // Names are only limited when the authority lists some: a name that can't exist comes first.
    permitted.push(GeneralSubtree::DnsName("invalid".into()));
    permitted.extend(names.iter().map(|n| GeneralSubtree::DnsName(n.clone())));
    p.name_constraints = Some(NameConstraints { permitted_subtrees: permitted, excluded_subtrees: Vec::new() });
    p.not_before = rcgen::date_time_ymd(2026, 1, 1);
    p.not_after = rcgen::date_time_ymd(2056, 1, 1);
    Ok(p)
}

impl Authority {
    fn make() -> Result<Self> {
        let names: Vec<String> = tidy_name(&computer_name()).into_iter().collect();
        let key = KeyPair::generate()?;
        let certificate = authority_params(&names)?.self_signed(&key)?.pem();
        Ok(Self { certificate, key: key.serialize_pem(), names })
    }

    fn issuer(&self) -> Result<Issuer<'static, KeyPair>> {
        Ok(Issuer::new(authority_params(&self.names)?, KeyPair::from_pem(&self.key)?))
    }

    /// The authority kept in the data folder, made the first time. A file that can't be opened
    /// here is an error, not a reason to make another: every other computer would have to be
    /// connected again.
    pub fn of(data_dir: &Path) -> Result<Self> {
        let file = data_dir.join(FOLDER).join(KEPT);
        match std::fs::read_to_string(&file) {
            Ok(text) => {
                let plain = sealed::unseal_text(sealed::AUTHORITY, text.trim()).context(
                    "the server's certificate was made on another computer. Restore a backup with its password to bring it along, or delete the folder “https” in the data folder to make a new one (every other computer then connects again with the new code)",
                )?;
                Ok(serde_json::from_str(&plain)?)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let a = Self::make()?;
                a.keep(data_dir)?;
                tracing::info!("made the certificate authority for the other computers");
                Ok(a)
            }
            Err(e) => Err(e).with_context(|| format!("reading {}", file.display())),
        }
    }

    pub fn keep(&self, data_dir: &Path) -> Result<()> {
        let dir = data_dir.join(FOLDER);
        std::fs::create_dir_all(&dir)?;
        crate::write_whole(&dir.join(KEPT), sealed::seal_text_here(sealed::AUTHORITY, &serde_json::to_string(self)?)?.as_bytes())
    }

    fn der(&self) -> Result<CertificateDer<'static>> {
        CertificateDer::from_pem_slice(self.certificate.as_bytes()).map_err(|e| anyhow!("reading the authority's certificate: {e}"))
    }

    /// What people type on another computer to connect it.
    pub fn code(&self) -> Result<String> {
        Ok(connection_code(&self.der()?))
    }

    /// The certificate alone, for a phone or tablet that is told to trust it.
    pub fn certificate(&self) -> &str {
        &self.certificate
    }

    /// A certificate for this server, for its addresses and the names the authority may vouch for.
    fn sign_for(&self, addresses: &[Ipv4Addr]) -> Result<CertifiedKey> {
        let mut p = CertificateParams::new(Vec::<String>::new())?;
        p.subject_alt_names = addresses.iter().map(|ip| SanType::IpAddress(IpAddr::V4(*ip))).collect();
        for n in &self.names {
            p.subject_alt_names.push(SanType::DnsName(n.as_str().try_into()?));
        }
        // No subject name: nothing could read a name in it as a website.
        p.distinguished_name = DistinguishedName::new();
        p.key_usages = vec![KeyUsagePurpose::DigitalSignature, KeyUsagePurpose::KeyEncipherment];
        p.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        let now = time::OffsetDateTime::now_utc();
        // Apple's devices accept at most 825 days.
        p.not_before = now - time::Duration::days(1);
        p.not_after = now + time::Duration::days(397);
        let key = KeyPair::generate()?;
        let cert = p.signed_by(&key, &self.issuer()?)?;
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der()));
        certified(vec![cert.der().clone(), self.der()?], &key)
    }
}

fn certified(chain: Vec<CertificateDer<'static>>, key: &PrivateKeyDer<'static>) -> Result<CertifiedKey> {
    let signer = rustls::crypto::ring::sign::any_supported_type(key).map_err(|e| anyhow!("this kind of key can't be used: {e}"))?;
    let c = CertifiedKey::new(chain, signer);
    c.keys_match().or_else(|e| if matches!(e, rustls::Error::InconsistentKeys(rustls::InconsistentKeys::Unknown)) { Ok(()) } else { Err(e) }).map_err(|_| anyhow!("the key doesn't belong to the certificate"))?;
    Ok(c)
}

/// Twelve letters in threes of four, from the authority's certificate. Working one out takes a
/// moment on purpose, so nobody can make another certificate with the same code.
pub fn connection_code(authority: &CertificateDer) -> String {
    let mut out = [0u8; 8];
    let rounds = std::num::NonZeroU32::new(100_000).expect("not zero");
    ring::pbkdf2::derive(ring::pbkdf2::PBKDF2_HMAC_SHA256, rounds, b"staff-board connection code", authority.as_ref(), &mut out);
    let bits = u64::from_be_bytes(out);
    let letters: String = (0..12).map(|i| PLAIN[(bits >> (59 - 5 * i) & 31) as usize] as char).collect();
    format!("{}-{}-{}", &letters[..4], &letters[4..8], &letters[8..])
}

/// A code as someone typed it, tidied: None if it can't be one.
pub fn typed_code(typed: &str) -> Option<String> {
    let l: String = typed.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_uppercase();
    (l.len() == 12 && l.bytes().all(|b| PLAIN.contains(&b))).then(|| format!("{}-{}-{}", &l[..4], &l[4..8], &l[8..]))
}

/// This computer's private addresses on the network, the one used for the way out first.
pub fn office_addresses() -> Vec<Ipv4Addr> {
    let private = |ip: IpAddr| match ip {
        IpAddr::V4(v4) if v4.is_private() || v4.is_link_local() => Some(v4),
        _ => None,
    };
    let mut out: Vec<Ipv4Addr> = Vec::new();
    // Connecting a UDP socket sends nothing: it only picks the network it would go through.
    for to in ["8.8.8.8:80", "192.168.0.1:80", "192.168.1.1:80", "10.0.0.1:80", "172.16.0.1:80"] {
        let ip = std::net::UdpSocket::bind("0.0.0.0:0").ok().and_then(|s| s.connect(to).ok().and_then(|()| s.local_addr().ok())).map(|a| a.ip());
        if let Some(v4) = ip.and_then(private)
            && !out.contains(&v4)
        {
            out.push(v4);
        }
    }
    use std::net::ToSocketAddrs;
    for a in (computer_name().as_str(), 0u16).to_socket_addrs().into_iter().flatten() {
        if let Some(v4) = private(a.ip())
            && !out.contains(&v4)
        {
            out.push(v4);
        }
    }
    out
}

// ----- serving -------------------------------------------------------------------------------------

/// The certificate the server shows, remade once a month.
pub struct Certificates {
    data_dir: PathBuf,
    own: RwLock<Arc<CertifiedKey>>,
    made: Mutex<(std::time::Instant, Vec<Ipv4Addr>)>,
}

impl std::fmt::Debug for Certificates {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Certificates")
    }
}

impl Certificates {
    pub fn new(data_dir: &Path) -> Result<Arc<Self>> {
        let addresses = office_addresses();
        let own = Authority::of(data_dir)?.sign_for(&addresses)?;
        Ok(Arc::new(Self {
            data_dir: data_dir.to_path_buf(),
            own: RwLock::new(Arc::new(own)),
            made: Mutex::new((std::time::Instant::now(), addresses)),
        }))
    }

    /// A fresh certificate when this one is a month old, or the server's address changed.
    pub fn renew(&self) {
        let addresses = office_addresses();
        let mut made = self.made.lock().unwrap_or_else(|e| e.into_inner());
        if made.0.elapsed() < Duration::from_secs(30 * 86_400) && made.1 == addresses {
            return;
        }
        match Authority::of(&self.data_dir).and_then(|a| a.sign_for(&addresses)) {
            Ok(c) => {
                *self.own.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(c);
                *made = (std::time::Instant::now(), addresses);
            }
            Err(e) => tracing::warn!("no new certificate for the other computers: {e:#}"),
        }
    }

    /// After a backup brought another authority along: go on with that one.
    pub fn reload(&self) -> Result<()> {
        let addresses = office_addresses();
        let own = Authority::of(&self.data_dir)?.sign_for(&addresses)?;
        *self.own.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(own);
        *self.made.lock().unwrap_or_else(|e| e.into_inner()) = (std::time::Instant::now(), addresses);
        Ok(())
    }

    pub fn config(self: &Arc<Self>) -> Result<rustls::ServerConfig> {
        let mut config = rustls::ServerConfig::builder_with_provider(provider())
            .with_safe_default_protocol_versions()?
            .with_no_client_auth()
            .with_cert_resolver(self.clone());
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        Ok(config)
    }
}

impl ResolvesServerCert for Certificates {
    fn resolve(&self, _: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        Some(self.own.read().unwrap_or_else(|e| e.into_inner()).clone())
    }
}

/// How long what is under way may still take when the program closes.
const CLOSING: Duration = Duration::from_secs(5);

/// Serve `router` over https on `listener` until `until` is there; what is under way then is
/// finished first. Each connection carries the peer's address, as the usual server's do: who may
/// sign in depends on it.
pub async fn serve(router: Router, listener: TcpListener, config: rustls::ServerConfig, until: impl Future<Output = ()>) {
    let acceptor = TlsAcceptor::from(Arc::new(config));
    let closing = GracefulShutdown::new();
    // (Whatever is left in it ends with it.)
    let mut open = tokio::task::JoinSet::new();
    tokio::pin!(until);
    loop {
        let accepted = tokio::select! {
            a = listener.accept() => a,
            () = &mut until => break,
        };
        let (tcp, peer) = match accepted {
            Ok(c) => c,
            Err(e) => {
                // Say out of file handles: wait a moment rather than spin.
                tracing::warn!("https: {e}");
                tokio::time::sleep(Duration::from_millis(250)).await;
                continue;
            }
        };
        while open.try_join_next().is_some() {}
        let (acceptor, router, watcher) = (acceptor.clone(), router.clone(), closing.watcher());
        open.spawn(async move {
            let Ok(Ok(tls)) = tokio::time::timeout(Duration::from_secs(15), acceptor.accept(tcp)).await else { return };
            let service = router.map_request(move |mut req: axum::http::Request<hyper::body::Incoming>| {
                req.extensions_mut().insert(ConnectInfo(peer));
                req.extensions_mut().insert(crate::web::network::Https);
                req
            });
            let mut builder = hyper_util::server::conn::auto::Builder::new(TokioExecutor::new());
            // A connection that sends nothing doesn't stay open for ever.
            builder.http1().timer(TokioTimer::new()).header_read_timeout(Duration::from_secs(30));
            let connection = builder.serve_connection_with_upgrades(TokioIo::new(tls), TowerToHyperService::new(service)).into_owned();
            let _ = watcher.watch(connection).await;
        });
    }
    drop(listener);
    let _ = tokio::time::timeout(CLOSING, closing.shutdown()).await;
}

// ----- the other computers' side --------------------------------------------------------------------

/// The office's main copy, as another computer keeps it: its address, and the certificate of
/// the only authority trusted there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Office {
    /// `192.168.1.20` or the server's name, and its port.
    pub host: String,
    pub port: u16,
    /// The authority's certificate, as base64 of its DER.
    pub authority: String,
}

/// An address someone typed: `192.168.1.20`, `SERVER`, `https://192.168.1.20:8773/`.
pub fn typed_address(typed: &str, usual_port: u16) -> Option<(String, u16)> {
    let t = typed.trim().trim_start_matches("https://").trim_start_matches("http://");
    let t = t.split('/').next().unwrap_or("").trim();
    let (host, port) = match t.rsplit_once(':') {
        Some((h, p)) => (h, p.parse().ok().filter(|p| *p > 0)?),
        None => (t, usual_port),
    };
    let sound = !host.is_empty() && host.len() <= 253 && host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.')) && !host.starts_with(['-', '.']);
    sound.then(|| (host.to_ascii_lowercase(), port))
}

/// Trusts one authority: a certificate it signed is good whatever address the server has now, so a
/// server that moves needs nothing done on the other computers.
#[derive(Debug)]
struct OnlyThisAuthority {
    roots: rustls::RootCertStore,
    provider: Arc<rustls::crypto::CryptoProvider>,
}

impl OnlyThisAuthority {
    fn new(authority: &CertificateDer<'static>) -> Result<Self> {
        let mut roots = rustls::RootCertStore::empty();
        roots.add(authority.clone())?;
        Ok(Self { roots, provider: provider() })
    }

    fn signed(&self, cert: &CertificateDer<'_>, others: &[CertificateDer<'_>], now: UnixTime) -> Result<(), rustls::Error> {
        let parsed = ParsedCertificate::try_from(cert)?;
        let algs = self.provider.signature_verification_algorithms.all;
        rustls::client::verify_server_cert_signed_by_trust_anchor(&parsed, &self.roots, others, now, algs)
    }
}

impl ServerCertVerifier for OnlyThisAuthority {
    fn verify_server_cert(&self, cert: &CertificateDer<'_>, others: &[CertificateDer<'_>], _: &ServerName<'_>, _: &[u8], now: UnixTime) -> Result<ServerCertVerified, rustls::Error> {
        self.signed(cert, others, now).map(|()| ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }
    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

/// For the first contact: takes note of the certificates the server shows and stops there. Nothing
/// is sent to a server that isn't trusted yet.
#[derive(Debug)]
struct OnlyLooking {
    seen: Mutex<Vec<CertificateDer<'static>>>,
}

impl ServerCertVerifier for OnlyLooking {
    fn verify_server_cert(&self, cert: &CertificateDer<'_>, others: &[CertificateDer<'_>], _: &ServerName<'_>, _: &[u8], _: UnixTime) -> Result<ServerCertVerified, rustls::Error> {
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        seen.push(cert.clone().into_owned());
        seen.extend(others.iter().map(|c| c.clone().into_owned()));
        Err(rustls::Error::General("only looking".into()))
    }
    fn verify_tls12_signature(&self, _: &[u8], _: &CertificateDer<'_>, _: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General("only looking".into()))
    }
    fn verify_tls13_signature(&self, _: &[u8], _: &CertificateDer<'_>, _: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General("only looking".into()))
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        provider().signature_verification_algorithms.supported_schemes()
    }
}

/// How long the main copy may take to accept a connection.
const CONNECT_WAIT: Duration = Duration::from_secs(6);
/// The largest answer taken.
const LARGEST_ANSWER: usize = 64 << 20;

fn client_config(verifier: Arc<dyn ServerCertVerifier>) -> Result<rustls::ClientConfig> {
    Ok(rustls::ClientConfig::builder_with_provider(provider()).with_safe_default_protocol_versions()?.dangerous().with_custom_certificate_verifier(verifier).with_no_client_auth())
}

fn server_name(host: &str) -> Result<ServerName<'static>> {
    ServerName::try_from(host.to_string()).map_err(|_| anyhow!("“{host}” isn't an address"))
}

/// Read the main copy's authority from the server at `host`, and keep it only if its code is the one
/// that was typed.
pub async fn first_contact(host: &str, port: u16, code: &str) -> Result<Office> {
    let looking = Arc::new(OnlyLooking { seen: Mutex::new(Vec::new()) });
    let config = client_config(looking.clone())?;
    let name = server_name(host)?;
    let reached = async {
        let tcp = TcpStream::connect((host, port)).await?;
        // Ends in the error of `OnlyLooking`, once the certificates were seen.
        let _ = TlsConnector::from(Arc::new(config)).connect(name, tcp).await;
        std::io::Result::Ok(())
    };
    match tokio::time::timeout(CONNECT_WAIT, reached).await {
        Ok(Ok(())) => {}
        Ok(Err(e)) => bail!("Nothing answers at {host}, port {port}. Check the address, and that the server is on and Staff Board is running there. ({e})"),
        Err(_) => bail!("Nothing answers at {host}, port {port}. Check the address, that the server is on, and that its firewall lets this port through."),
    }
    let seen = std::mem::take(&mut *looking.seen.lock().unwrap_or_else(|e| e.into_inner()));
    let Some((server, others)) = seen.split_first() else {
        bail!("Something answers at {host}, port {port}, but it isn't Staff Board's main copy.")
    };
    let code = typed_code(code).context("The connection code has 12 letters and digits, for example ABCD-EFGH-JK23.")?;
    let Some(authority) = others.iter().find(|c| connection_code(c) == code) else {
        bail!("The connection code doesn't fit the server at {host}. Read the code again on the server, under Settings › Other computers. If it is right, someone else may be answering at this address: don't connect.")
    };
    OnlyThisAuthority::new(authority)?.signed(server, others, UnixTime::now()).map_err(|e| anyhow!("The server's certificate isn't sound ({e}). Check that the date and time are right on both computers."))?;
    Ok(Office { host: host.to_string(), port, authority: STANDARD.encode(authority.as_ref()) })
}

/// Why a request has no answer.
#[derive(Debug)]
pub enum Trouble {
    /// Nothing was sent: the address doesn't answer, or not with a certificate of that authority.
    NotReached(String),
    /// It may have arrived, so it isn't sent a second time.
    NoAnswer(String),
    TooSlow,
}

impl std::fmt::Display for Trouble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Trouble::NotReached(why) => write!(f, "it can't be reached ({why})"),
            Trouble::NoAnswer(why) => write!(f, "it gave no answer ({why})"),
            Trouble::TooSlow => f.write_str("it took too long to answer"),
        }
    }
}

/// An answer: its status, its headers and its body.
pub struct Answer {
    pub status: u16,
    pub headers: axum::http::HeaderMap,
    pub body: Vec<u8>,
}

impl Office {
    /// `https://192.168.1.20:8773`
    pub fn origin(&self) -> String {
        format!("https://{}:{}", self.host, self.port)
    }

    fn authority_der(&self) -> Result<CertificateDer<'static>> {
        Ok(CertificateDer::from(STANDARD.decode(self.authority.trim())?))
    }

    /// Whether `cert` (with what it was signed by) was signed by this main copy's authority. For the
    /// window, which asks about a certificate Windows doesn't know.
    pub fn vouches_for(&self, cert_pem: &str, others_pem: &[String]) -> bool {
        let read = |pem: &str| CertificateDer::from_pem_slice(pem.as_bytes()).ok();
        let Some(cert) = read(cert_pem) else { return false };
        let others: Vec<CertificateDer> = others_pem.iter().filter_map(|p| read(p)).collect();
        self.authority_der().and_then(|a| OnlyThisAuthority::new(&a)).is_ok_and(|v| v.signed(&cert, &others, UnixTime::now()).is_ok())
    }

    /// Ask the main copy: over https, trusting only its own authority.
    pub async fn ask(&self, method: &str, path: &str, headers: &[(&'static str, &str)], body: Vec<u8>, wait: Duration) -> Result<Answer, Trouble> {
        let not_reached = |why: &dyn std::fmt::Display| Trouble::NotReached(why.to_string());
        let verifier = self.authority_der().and_then(|a| OnlyThisAuthority::new(&a)).map_err(|e| not_reached(&e))?;
        let config = client_config(Arc::new(verifier)).map_err(|e| not_reached(&e))?;
        let name = server_name(&self.host).map_err(|e| not_reached(&e))?;
        let mut request = axum::http::Request::builder().method(method).uri(path).header(axum::http::header::HOST, format!("{}:{}", self.host, self.port));
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let request = request.body(axum::body::Body::from(body)).map_err(|e| not_reached(&e))?;
        let connected = async {
            let tcp = TcpStream::connect((self.host.as_str(), self.port)).await?;
            let _ = tcp.set_nodelay(true);
            let tls = TlsConnector::from(Arc::new(config)).connect(name, tcp).await?;
            hyper::client::conn::http1::handshake(TokioIo::new(tls)).await.map_err(std::io::Error::other)
        };
        let (sender, connection) = match tokio::time::timeout(CONNECT_WAIT, connected).await {
            Ok(Ok(c)) => c,
            Ok(Err(e)) => return Err(not_reached(&e)),
            Err(_) => return Err(not_reached(&"no answer")),
        };
        let connection = tokio::spawn(async move {
            let _ = connection.await;
        });
        let answer = answered(sender, request, wait).await;
        connection.abort();
        answer
    }
}

async fn answered(mut sender: hyper::client::conn::http1::SendRequest<axum::body::Body>, request: axum::http::Request<axum::body::Body>, wait: Duration) -> Result<Answer, Trouble> {
    let go = async {
        let answer = sender.send_request(request).await.map_err(|e| Trouble::NoAnswer(e.to_string()))?;
        let (status, headers) = (answer.status().as_u16(), answer.headers().clone());
        let body = axum::body::to_bytes(axum::body::Body::new(answer.into_body()), LARGEST_ANSWER).await.map_err(|e| Trouble::NoAnswer(e.to_string()))?;
        Ok(Answer { status, headers, body: body.to_vec() })
    };
    tokio::time::timeout(wait, go).await.unwrap_or(Err(Trouble::TooSlow))
}

/// Ask the main copy on this very computer, over its plain address that only this computer reaches.
pub async fn ask_here(port: u16, method: &str, path: &str, headers: &[(&'static str, &str)], body: Vec<u8>, wait: Duration) -> Result<Answer, Trouble> {
    let not_reached = |why: &dyn std::fmt::Display| Trouble::NotReached(why.to_string());
    let mut request = axum::http::Request::builder().method(method).uri(path).header(axum::http::header::HOST, format!("127.0.0.1:{port}"));
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let request = request.body(axum::body::Body::from(body)).map_err(|e| not_reached(&e))?;
    let connected = async {
        let tcp = TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], port))).await?;
        hyper::client::conn::http1::handshake(TokioIo::new(tcp)).await.map_err(std::io::Error::other)
    };
    let (sender, connection) = match tokio::time::timeout(CONNECT_WAIT, connected).await {
        Ok(Ok(c)) => c,
        Ok(Err(e)) => return Err(not_reached(&e)),
        Err(_) => return Err(not_reached(&"no answer")),
    };
    let connection = tokio::spawn(async move {
        let _ = connection.await;
    });
    let answer = answered(sender, request, wait).await;
    connection.abort();
    answer
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn a_server(dir: &Path) -> u16 {
        let router = Router::new().route(
            "/mcp",
            axum::routing::post(|headers: axum::http::HeaderMap, body: String| async move {
                format!("{} {body}", headers.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or(""))
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let config = Certificates::new(dir).unwrap().config().unwrap();
        tokio::spawn(serve(router, listener, config, std::future::pending()));
        port
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn another_computer_connects_with_the_code_and_trusts_only_that_server() {
        let (dir, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let port = a_server(dir.path()).await;
        let code = Authority::of(dir.path()).unwrap().code().unwrap();
        assert_eq!(code.len(), 14);

        // As it is read out: lower case, spaces for hyphens.
        let office = first_contact("127.0.0.1", port, &code.to_lowercase().replace('-', " ")).await.unwrap();
        let wait = Duration::from_secs(10);
        let a = office.ask("POST", "/mcp", &[("authorization", "Bearer key")], b"{}".to_vec(), wait).await.unwrap();
        assert_eq!((a.status, String::from_utf8(a.body).unwrap()), (200, "Bearer key {}".to_string()));

        // Another server at the same address, with another code: refused before anything is sent.
        let stranger = a_server(other.path()).await;
        let e = first_contact("127.0.0.1", stranger, &code).await.unwrap_err().to_string();
        assert!(e.contains("doesn't fit"), "{e}");
        let moved = Office { port: stranger, ..office.clone() };
        assert!(matches!(moved.ask("POST", "/mcp", &[], Vec::new(), wait).await, Err(Trouble::NotReached(_))));
        // The same server under another name or address is still the same server.
        let renamed = Office { host: "localhost".into(), ..office.clone() };
        assert_eq!(renamed.ask("POST", "/mcp", &[], Vec::new(), wait).await.unwrap().status, 200);

        for wrong in ["", "ABCD", "ABCD-EFGH-JKL0"] {
            assert!(first_contact("127.0.0.1", port, wrong).await.unwrap_err().to_string().contains("12 letters"), "{wrong}");
        }
    }

    #[test]
    fn the_authority_is_made_once_and_its_key_is_sealed() {
        let dir = tempfile::tempdir().unwrap();
        let first = Authority::of(dir.path()).unwrap();
        assert_eq!(Authority::of(dir.path()).unwrap().certificate(), first.certificate());
        let kept = std::fs::read_to_string(dir.path().join(FOLDER).join(KEPT)).unwrap();
        assert!(!kept.contains("PRIVATE KEY") && !kept.contains("certificate"));
        if cfg!(windows) {
            // Someone else's file is an error: never quietly another authority.
            std::fs::write(dir.path().join(FOLDER).join(KEPT), "c29tZXRoaW5n").unwrap();
            assert!(Authority::of(dir.path()).is_err());
        }
    }

    #[test]
    fn the_authority_cannot_vouch_for_a_website() {
        let dir = tempfile::tempdir().unwrap();
        let a = Authority::of(dir.path()).unwrap();
        let verifier = OnlyThisAuthority::new(&a.der().unwrap()).unwrap();
        let sign = |name: SanType| {
            let mut p = CertificateParams::new(Vec::<String>::new()).unwrap();
            p.subject_alt_names = vec![name];
            p.distinguished_name = DistinguishedName::new();
            p.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
            let key = KeyPair::generate().unwrap();
            p.signed_by(&key, &a.issuer().unwrap()).unwrap().der().clone()
        };
        let good = |c: &CertificateDer<'static>| verifier.signed(c, &[], UnixTime::now()).is_ok();
        assert!(good(&sign(SanType::IpAddress("192.168.1.20".parse().unwrap()))));
        assert!(!good(&sign(SanType::IpAddress("8.8.8.8".parse().unwrap()))));
        assert!(!good(&sign(SanType::DnsName("www.example.com".try_into().unwrap()))));
    }

    #[test]
    fn typed_addresses_and_codes() {
        assert_eq!(typed_address(" https://192.168.1.20:8773/ ", 8773), Some(("192.168.1.20".into(), 8773)));
        assert_eq!(typed_address("SERVER01", 8773), Some(("server01".into(), 8773)));
        for no in ["", "http://", "a b", "192.168.1.20:0", "user@host", "-x", "host:port"] {
            assert_eq!(typed_address(no, 8773), None, "{no}");
        }
        assert_eq!(typed_code("abcd efgh-jk23").as_deref(), Some("ABCD-EFGH-JK23"));
        assert_eq!(typed_code("ABCD-EFGH-JK10"), None, "0 and 1 are never in a code");
    }

}
