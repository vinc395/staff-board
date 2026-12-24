//! Files on cards. Each is kept once, under the fingerprint of what is in it, and given back as a
//! download; only pictures are shown in the page. What kind it is, is read from the file itself.

use std::path::Path as FilePath;

use axum::Json;
use axum::body::Body;
use axum::extract::{Multipart, Path};
use axum::http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_TYPE};
use axum::http::{HeaderName, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use board_store::cards;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use super::{Answer, App, Ctx, Given, No, no, ok};

/// The largest file on a card.
pub const LARGEST: usize = 50 << 20;

/// What a file really is, for the few kinds a page may show.
pub fn kind_of(start: &[u8]) -> &'static str {
    match start {
        [0x89, b'P', b'N', b'G', ..] => "image/png",
        [0xff, 0xd8, 0xff, ..] => "image/jpeg",
        [b'G', b'I', b'F', b'8', ..] => "image/gif",
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => "image/webp",
        [b'%', b'P', b'D', b'F', ..] => "application/pdf",
        _ => "application/octet-stream",
    }
}

/// Put a finished file in its place: its fingerprint. The same content is kept once; when it is there
/// already, this one takes its place all the same, in case that one was damaged. (Inside the change that
/// puts it on a card, so that nobody takes it away in between.)
pub fn keep(app: &App, from: &FilePath, hash: &str) -> std::io::Result<()> {
    let to = app.store.file(hash);
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let size = std::fs::metadata(from)?.len();
    match std::fs::rename(from, &to) {
        // (Someone is reading it just now.)
        Err(_) if std::fs::metadata(&to).is_ok_and(|m| m.len() == size) => std::fs::remove_file(from),
        done => done,
    }
}

/// Take away the content that no card has any more.
pub fn sweep(app: &App, hashes: Vec<String>) {
    if hashes.is_empty() {
        return;
    }
    let done = app.store.change(|tx| {
        for h in cards::unused(tx, hashes)? {
            let _ = std::fs::remove_file(app.store.file(&h));
        }
        Ok(())
    });
    if let Err(e) = done {
        tracing::warn!("a file that no card has any more is still kept: {e}");
    }
}

/// A file that is coming in, on the same drive as its place; gone again if it doesn't get there.
pub struct Coming(pub std::path::PathBuf);

impl Coming {
    pub fn new(app: &App) -> anyhow::Result<Self> {
        let dir = app.data_dir.join("coming-in");
        std::fs::create_dir_all(&dir)?;
        Ok(Self(dir.join(crate::random_name())))
    }
}

impl Drop for Coming {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub async fn upload(ctx: Ctx, Path(card): Path<i64>, mut form: Multipart) -> Answer {
    let cut_off = |_| No(StatusCode::BAD_REQUEST, "The file didn't arrive whole. It can be 50 MB at most.".into());
    // (Before 50 MB are read from someone who may not change this card.)
    ctx.app.store.read(|c| board_store::boards::may(c, &ctx.me, cards::board_of(c, card)?, board_store::boards::Role::Member))?;
    // All of them arrive first: when one doesn't, none is put on the card.
    let mut all = Vec::new();
    while let Some(mut field) = form.next_field().await.map_err(cut_off)? {
        let Some(name) = field.file_name().map(|n| n.rsplit(['/', '\\']).next().unwrap_or("").to_string()).filter(|n| !n.trim().is_empty()) else { continue };
        let coming = Coming::new(&ctx.app)?;
        let mut file = tokio::fs::File::create(&coming.0).await.map_err(No::ours)?;
        let (mut hash, mut size, mut start) = (Sha256::new(), 0usize, Vec::new());
        while let Some(bytes) = field.chunk().await.map_err(cut_off)? {
            size += bytes.len();
            if size > LARGEST {
                return no("That file is too large: 50 MB at most.");
            }
            if start.len() < 16 {
                start.extend_from_slice(&bytes[..bytes.len().min(16)]);
            }
            hash.update(&bytes);
            file.write_all(&bytes).await.map_err(No::ours)?;
        }
        file.sync_all().await.map_err(No::ours)?;
        drop(file);
        if size == 0 {
            return no(format!("{name} is empty."));
        }
        all.push((coming, name, kind_of(&start), size as i64, hex::encode(hash.finalize())));
    }
    if all.is_empty() {
        return no("Choose a file.");
    }
    let done = ctx.app.store.change(|tx| {
        for (coming, name, kind, size, hash) in &all {
            keep(&ctx.app, &coming.0, hash).map_err(|e| {
                tracing::error!("keeping a file: {e}");
                board_store::Error::No("The file can't be kept on the server. Its disk may be full: tell an owner.".into())
            })?;
            cards::attach(tx, &ctx.me, card, name, kind, *size, Some(hash), None)?;
        }
        Ok(())
    });
    if let Err(e) = done {
        sweep(&ctx.app, all.into_iter().map(|f| f.4).collect());
        return Err(e.into());
    }
    Ok(Json(ctx.app.store.read(|c| cards::full(c, &ctx.me, card))?))
}

pub async fn link(ctx: Ctx, Path(card): Path<i64>, f: Given) -> Answer {
    let url = f.text("link").trim();
    if !(url.starts_with("https://") || url.starts_with("http://")) || url.len() > 2000 || url.contains(char::is_whitespace) {
        return no("Paste a web address that starts with https://");
    }
    let name = if f.text("name").trim().is_empty() { url } else { f.text("name") };
    let name: String = name.chars().take(200).collect();
    ctx.app.store.change(|tx| cards::attach(tx, &ctx.me, card, &name, "link", 0, None, Some(url)))?;
    Ok(Json(ctx.app.store.read(|c| cards::full(c, &ctx.me, card))?))
}

pub async fn remove(ctx: Ctx, Path(id): Path<i64>) -> Answer {
    let gone = ctx.app.store.change(|tx| cards::detach(tx, &ctx.me, id))?;
    sweep(&ctx.app, gone.into_iter().collect());
    ok()
}

/// A file's name for a header: plain letters, and the real name beside it.
pub fn disposition(shown: bool, name: &str) -> String {
    let plain: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ') { c } else { '_' }).collect();
    let real: String = name.bytes().map(|b| if b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_') { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    format!("{}; filename=\"{plain}\"; filename*=UTF-8''{real}", if shown { "inline" } else { "attachment" })
}

pub async fn download(ctx: Ctx, Path(id): Path<i64>) -> Result<Response, No> {
    let a = ctx.app.store.read(|c| cards::attached(c, &ctx.me, id))?;
    let file = match tokio::fs::File::open(ctx.app.store.file(&a.hash)).await {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(No(StatusCode::NOT_FOUND, "This file is missing on the server. Bring it back from a backup.".into())),
        Err(e) => return Err(No::ours(e)),
    };
    let size = file.metadata().await.map_err(No::ours)?.len();
    let header = |v: String| HeaderValue::from_str(&v).unwrap_or(HeaderValue::from_static("attachment"));
    let headers = [
        (CONTENT_TYPE, header(a.kind.clone())),
        (CONTENT_LENGTH, header(size.to_string())),
        (CONTENT_DISPOSITION, header(disposition(a.kind.starts_with("image/"), &a.name))),
        (CACHE_CONTROL, HeaderValue::from_static("private, max-age=3600")),
        // Whatever is in it, it runs nothing.
        (HeaderName::from_static("content-security-policy"), HeaderValue::from_static("default-src 'none'; sandbox")),
    ];
    Ok((headers, Body::from_stream(tokio_util::io::ReaderStream::new(file))).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_come_from_the_file_and_names_cannot_break_out_of_the_header() {
        assert_eq!(kind_of(b"\x89PNG\r\n"), "image/png");
        assert_eq!(kind_of(b"<svg onload=alert(1)>"), "application/octet-stream");
        assert_eq!(kind_of(b""), "application/octet-stream");
        let d = disposition(false, "Año \"1\"\r\nX: y.pdf");
        assert!(!d.contains(['\r', '\n']) && d.matches('"').count() == 2 && d.starts_with("attachment"), "{d}");
    }
}
