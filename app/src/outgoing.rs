//! What this program itself asks of the internet: only the push services of browsers and of Apple,
//! over https, with the certificates the web trusts. Small on purpose.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, Request, Uri, header::HOST};
use hyper::client::conn::{http1, http2};
use hyper_util::rt::{TokioExecutor, TokioIo};
use rustls::pki_types::ServerName;
use tokio::net::TcpStream;
use tokio::sync::Mutex;
use tokio_rustls::TlsConnector;

const CONNECT: Duration = Duration::from_secs(10);
const ANSWER: Duration = Duration::from_secs(20);

pub struct Said {
    pub status: u16,
    pub headers: HeaderMap,
    pub body: Bytes,
}

fn connector() -> &'static TlsConnector {
    static C: OnceLock<TlsConnector> = OnceLock::new();
    C.get_or_init(|| {
        let mut roots = rustls::RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let mut config = rustls::ClientConfig::builder_with_provider(provider).with_safe_default_protocol_versions().expect("ring knows the usual versions").with_root_certificates(roots).with_no_client_auth();
        config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
        TlsConnector::from(Arc::new(config))
    })
}

/// Lines that stay open. (Apple asks for one line that is used again and again.)
#[derive(Default)]
pub struct Client {
    open: Mutex<HashMap<String, http2::SendRequest<Body>>>,
}

impl Client {
    /// Send `body` to `to`. An error means nothing certain is known about its arrival.
    pub async fn post(&self, to: &str, headers: &[(&str, String)], body: Vec<u8>) -> Result<Said, String> {
        let uri: Uri = to.parse().map_err(|_| "the address can't be read".to_string())?;
        let host = uri.host().ok_or("the address has no name")?.to_string();
        let plain = uri.scheme_str() == Some("http");
        // (Without https only when trying the program out, to this computer itself.)
        if plain && !(cfg!(debug_assertions) && host == "127.0.0.1") {
            return Err("only https is used".into());
        }
        let port = uri.port_u16().unwrap_or(443);
        let make = |uri: &str, named: bool| {
            let mut r = Request::post(uri);
            if named {
                r = r.header(HOST, uri_authority(to));
            }
            for (k, v) in headers {
                r = r.header(*k, v.as_str());
            }
            r.body(Body::from(body.clone())).map_err(|e| e.to_string())
        };
        let key = format!("{host}:{port}");
        let kept = self.open.lock().await.get(&key).filter(|s| !s.is_closed()).cloned();
        if let Some(mut line) = kept {
            return finish(line.send_request(make(to, false)?)).await;
        }
        let path = uri.path_and_query().map_or("/", |p| p.as_str()).to_string();
        let tcp = tokio::time::timeout(CONNECT, TcpStream::connect((host.as_str(), port))).await.map_err(|_| "no answer".to_string())?.map_err(|e| e.to_string())?;
        let _ = tcp.set_nodelay(true);
        if plain {
            let (mut line, going) = http1::handshake(TokioIo::new(tcp)).await.map_err(|e| e.to_string())?;
            tokio::spawn(going);
            return finish(line.send_request(make(&path, true)?)).await;
        }
        let name = ServerName::try_from(host.clone()).map_err(|e| e.to_string())?;
        let tls = tokio::time::timeout(CONNECT, connector().connect(name, tcp)).await.map_err(|_| "no answer".to_string())?.map_err(|e| e.to_string())?;
        if tls.get_ref().1.alpn_protocol() == Some(b"h2") {
            let (mut line, going) = http2::handshake(TokioExecutor::new(), TokioIo::new(tls)).await.map_err(|e| e.to_string())?;
            tokio::spawn(going);
            self.open.lock().await.insert(key, line.clone());
            return finish(line.send_request(make(to, false)?)).await;
        }
        let (mut line, going) = http1::handshake(TokioIo::new(tls)).await.map_err(|e| e.to_string())?;
        tokio::spawn(going);
        finish(line.send_request(make(&path, true)?)).await
    }
}

fn uri_authority(to: &str) -> String {
    to.parse::<Uri>().ok().and_then(|u| u.authority().map(|a| a.to_string())).unwrap_or_default()
}

async fn finish(sent: impl Future<Output = hyper::Result<hyper::Response<hyper::body::Incoming>>>) -> Result<Said, String> {
    let all = async {
        let r = sent.await.map_err(|e| e.to_string())?;
        let (parts, body) = r.into_parts();
        let body = axum::body::to_bytes(Body::new(body), 64 << 10).await.map_err(|e| e.to_string())?;
        Ok(Said { status: parts.status.as_u16(), headers: parts.headers, body })
    };
    tokio::time::timeout(ANSWER, all).await.unwrap_or_else(|_| Err("no answer in time".into()))
}
