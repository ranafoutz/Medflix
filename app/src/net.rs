//! Téléchargements vérifiés du logiciel (VLC, OneDrive).

use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// `https_only` : refuse aussi toute redirection vers une adresse non chiffrée.
pub fn client(https_only: bool) -> Result<reqwest::Client, String> {
    let _ = rustls::crypto::ring::default_provider().install_default(); // déjà fait : sans effet
    reqwest::Client::builder()
        .https_only(https_only)
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())
}

pub async fn get(client: &reqwest::Client, url: &str) -> Result<reqwest::Response, String> {
    client
        .get(url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| e.to_string())
}

pub async fn text(client: &reqwest::Client, url: &str) -> Result<String, String> {
    get(client, url).await?.text().await.map_err(|e| e.to_string())
}

/// Enregistre `url` dans `file` (refusé au-delà de `max` octets) ; rend son empreinte SHA-256.
pub async fn download(
    client: &reqwest::Client,
    url: &str,
    file: &Path,
    max: u64,
    bytes: &AtomicU64,
    total: &AtomicU64,
) -> Result<String, String> {
    let mut answer = get(client, url).await?;
    total.store(answer.content_length().unwrap_or(0), Ordering::Relaxed);
    let mut out = std::fs::File::create(file).map_err(|e| e.to_string())?;
    let mut hash = Sha256::new();
    let mut size = 0u64;
    while let Some(chunk) = answer.chunk().await.map_err(|e| e.to_string())? {
        size += chunk.len() as u64;
        if size > max {
            return Err("fichier trop gros".into());
        }
        hash.update(&chunk);
        out.write_all(&chunk).map_err(|e| e.to_string())?;
        bytes.store(size, Ordering::Relaxed);
    }
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}
