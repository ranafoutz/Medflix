//! OneDrive : installé s'il manque, à la demande de l'installateur de Medflix, qui lance
//! `medflix.exe --prepare-onedrive` (sans fenêtre) après une installation, jamais après une mise à
//! jour : quelqu'un qui a retiré OneDrive exprès ne le verra pas revenir tout seul.

use crate::net;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::AtomicU64;

pub const PREPARE: &str = "--prepare-onedrive";
/// Dernière version, chez Microsoft (lien de sa documentation de déploiement).
const SETUP: &str = "https://go.microsoft.com/fwlink/?linkid=844652";
const MAX_SETUP: u64 = 400 * 1_048_576;

#[derive(Debug, PartialEq)]
pub enum Outcome {
    AlreadyThere,
    /// L'administrateur du PC interdit OneDrive : on respecte son choix.
    Forbidden,
    Installed,
}

fn under(variable: &str, path: &[&str]) -> Option<PathBuf> {
    let base = std::env::var_os(variable).filter(|v| !v.is_empty())?;
    Some(path.iter().fold(PathBuf::from(base), |p, s| p.join(s)))
}

/// Le programme OneDrive, installé pour cette personne ou pour tout le PC.
pub fn program() -> Option<PathBuf> {
    [
        under("LOCALAPPDATA", &["Microsoft", "OneDrive", "OneDrive.exe"]),
        under("ProgramFiles", &["Microsoft OneDrive", "OneDrive.exe"]),
        under("ProgramFiles(x86)", &["Microsoft OneDrive", "OneDrive.exe"]),
    ]
    .into_iter()
    .flatten()
    .find(|p| p.is_file())
}

#[cfg(windows)]
fn forbidden() -> bool {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD};
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let key = wide("SOFTWARE\\Policies\\Microsoft\\Windows\\OneDrive");
    let name = wide("DisableFileSyncNGSC");
    let (mut value, mut size) = (0u32, 4u32);
    let read = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&mut value as *mut u32).cast(),
            &mut size,
        )
    };
    read == 0 && value == 1
}

#[cfg(not(windows))]
fn forbidden() -> bool {
    false
}

/// Installe OneDrive s'il manque, sans rien afficher. La connexion au compte reste à faire.
pub fn prepare() -> Result<Outcome, String> {
    if program().is_some() {
        return Ok(Outcome::AlreadyThere);
    }
    if forbidden() {
        return Ok(Outcome::Forbidden);
    }
    let dir = std::env::temp_dir().join(format!("medflix-onedrive-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let fresh = dir.join("OneDriveSetup.exe");
    let got = tauri::async_runtime::block_on(async {
        let client = net::client(true)?;
        net::download(&client, SETUP, &fresh, MAX_SETUP, &AtomicU64::new(0), &AtomicU64::new(0)).await
    });
    // Hors connexion : l'exemplaire livré avec Windows, qui se mettra à jour ensuite.
    let setup = match got {
        Ok(_) => Some(fresh),
        Err(_) => [
            under("SystemRoot", &["System32", "OneDriveSetup.exe"]),
            under("SystemRoot", &["SysWOW64", "OneDriveSetup.exe"]),
        ]
        .into_iter()
        .flatten()
        .find(|p| p.is_file()),
    };
    let result = match setup {
        None => Err(got.err().unwrap_or_default()),
        Some(exe) => Command::new(exe).arg("/silent").status().map_err(|e| e.to_string()),
    };
    let _ = std::fs::remove_dir_all(&dir);
    let status = result?;
    match program() {
        Some(_) => Ok(Outcome::Installed),
        None => Err(format!("OneDrive absent après son installation ({status})")),
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// Vraie installation, sur la machine jetable de GitHub (`cargo test -- --ignored`).
    #[test]
    #[ignore = "installe OneDrive"]
    fn vraie_installation() {
        let before = program();
        let done = prepare();
        println!("::notice::OneDrive avant : {before:?} ; résultat : {done:?} ; après : {:?}", program());
        assert!(matches!(done, Ok(Outcome::AlreadyThere | Outcome::Installed)));
        assert_eq!(prepare(), Ok(Outcome::AlreadyThere), "rien à refaire");
        // Droits demandés par l'installateur de Microsoft : décide si Windows posera sa question.
        let file = std::env::temp_dir().join("onedrive-essai.exe");
        tauri::async_runtime::block_on(async {
            let client = net::client(true).unwrap();
            net::download(&client, SETUP, &file, MAX_SETUP, &AtomicU64::new(0), &AtomicU64::new(0)).await.unwrap()
        });
        let data = std::fs::read(&file).unwrap();
        let has = |word: &str| data.windows(word.len()).any(|w| w == word.as_bytes());
        println!(
            "::notice::OneDriveSetup {} Mo ; asInvoker={} highestAvailable={} requireAdministrator={}",
            data.len() / 1_048_576, has("asInvoker"), has("highestAvailable"), has("requireAdministrator")
        );
    }
}
