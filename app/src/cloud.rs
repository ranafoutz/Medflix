//! Fichiers OneDrive « en ligne uniquement » : détection, puis téléchargement par lecture.

use std::io::Read;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[cfg(windows)]
const OFFLINE: u32 = 0x1000;
#[cfg(windows)]
const RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;

/// Lire les attributs ne déclenche aucun téléchargement.
pub fn is_online_only(file: &str) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // En cas de doute, on tente la lecture directe.
        std::fs::symlink_metadata(file)
            .map(|m| m.file_attributes() & (OFFLINE | RECALL_ON_DATA_ACCESS) != 0)
            .unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        let _ = file;
        false
    }
}

/// Lire tout le fichier oblige Windows à demander son contenu à OneDrive.
pub fn download(file: &str, done: &AtomicU64, cancel: &AtomicBool) -> std::io::Result<bool> {
    let mut f = std::fs::File::open(file)?;
    let mut buffer = vec![0u8; 1024 * 1024];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(false);
        }
        let n = f.read(&mut buffer)?;
        if n == 0 {
            return Ok(true);
        }
        done.fetch_add(n as u64, Ordering::Relaxed);
    }
}

/// Place réellement occupée sur le disque, mesurée chaque seconde, jusqu'à `stop`.
pub fn watch_disk_size(file: String, on_disk: Arc<AtomicU64>, stop: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        while !stop.load(Ordering::Relaxed) {
            if let Some(n) = disk_size(&file) {
                on_disk.store(n, Ordering::Relaxed);
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    });
}

#[cfg(windows)]
fn disk_size(file: &str) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{GetCompressedFileSizeW, INVALID_FILE_SIZE};
    let wide: Vec<u16> = std::ffi::OsStr::new(file)
        .encode_wide()
        .chain(Some(0))
        .collect();
    let mut high: u32 = 0;
    // SAFETY : chaîne terminée par zéro et pointeur valide pendant l'appel.
    let low = unsafe { GetCompressedFileSizeW(wide.as_ptr(), &mut high) };
    if low == INVALID_FILE_SIZE {
        return None;
    }
    Some(((high as u64) << 32) | low as u64)
}

#[cfg(not(windows))]
fn disk_size(_file: &str) -> Option<u64> {
    None
}
