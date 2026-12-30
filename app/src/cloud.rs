//! Fichiers OneDrive « en ligne uniquement » : détection, puis téléchargement par lecture.

use std::io::Read;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[cfg(windows)]
const OFFLINE: u32 = 0x1000;
#[cfg(windows)]
const RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
/// « Toujours conserver sur cet appareil ».
#[cfg(windows)]
const PINNED: u32 = 0x8_0000;
/// « Libérer de l'espace ».
#[cfg(windows)]
const UNPINNED: u32 = 0x10_0000;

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

/// Débloque une lecture en attente. Windows peut la retenir jusqu'à ce que OneDrive ait tout
/// livré : sans ça, « Annuler » n'aurait d'effet qu'une fois le film entièrement téléchargé.
/// Windows prévient alors OneDrive que plus personne n'attend le fichier.
pub fn interrupt<T>(reader: &std::thread::JoinHandle<T>) {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        // SAFETY : le fil existe tant que `reader` existe.
        unsafe { windows_sys::Win32::System::IO::CancelSynchronousIo(reader.as_raw_handle()) };
    }
    #[cfg(not(windows))]
    let _ = reader;
}

/// « Libérer de l'espace » : OneDrive retire du PC ce qui a déjà été téléchargé, le film reste
/// en ligne. Même geste que `attrib +U -P`, la commande prévue par Microsoft.
pub fn free_up(file: &str) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{
            GetFileAttributesW, SetFileAttributesW, INVALID_FILE_ATTRIBUTES,
        };
        let wide: Vec<u16> = std::ffi::OsStr::new(file)
            .encode_wide()
            .chain(Some(0))
            .collect();
        // SAFETY : chaîne terminée par zéro, valide pendant les appels.
        unsafe {
            let now = GetFileAttributesW(wide.as_ptr());
            if now == INVALID_FILE_ATTRIBUTES {
                return false;
            }
            let bare = now & !(PINNED | UNPINNED);
            // Déjà marqué : on retire puis on remet, pour que OneDrive voie le changement.
            if now & UNPINNED != 0 {
                SetFileAttributesW(wide.as_ptr(), bare);
            }
            SetFileAttributesW(wide.as_ptr(), bare | UNPINNED) != 0
        }
    }
    #[cfg(not(windows))]
    {
        let _ = file;
        false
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

/// Faux OneDrive qui ne livre jamais le fichier : la lecture reste bloquée, comme pendant un
/// vrai téléchargement.
#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::MetadataExt;
    use std::sync::atomic::AtomicUsize;
    use std::time::Instant;
    use windows_sys::core::GUID;
    use windows_sys::Win32::Storage::CloudFilters::*;

    static ASKED: AtomicUsize = AtomicUsize::new(0);
    static DROPPED: AtomicUsize = AtomicUsize::new(0);

    unsafe extern "system" fn ask(_: *const CF_CALLBACK_INFO, _: *const CF_CALLBACK_PARAMETERS) {
        ASKED.fetch_add(1, Ordering::SeqCst);
    }
    unsafe extern "system" fn dropped(_: *const CF_CALLBACK_INFO, _: *const CF_CALLBACK_PARAMETERS) {
        DROPPED.fetch_add(1, Ordering::SeqCst);
    }

    fn wide(text: &std::ffi::OsStr) -> Vec<u16> {
        text.encode_wide().chain(Some(0)).collect()
    }

    fn wait(what: impl Fn() -> bool, seconds: u64) -> bool {
        let begun = Instant::now();
        while begun.elapsed() < Duration::from_secs(seconds) {
            if what() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        what()
    }

    #[test]
    #[ignore = "crée un faux dossier OneDrive"]
    fn annuler_arrete_vraiment_le_telechargement() {
        let root = std::env::temp_dir().join(format!("medflix-nuage-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let folder = wide(root.as_os_str());
        let (name, version) = (wide("Medflix essai".as_ref()), wide("1".as_ref()));
        let identity = *b"film";
        let film = wide("film.mkv".as_ref());
        let mut key = 0;
        // SAFETY : structures remplies puis lues par Windows pendant chaque appel seulement.
        unsafe {
            let mut who: CF_SYNC_REGISTRATION = std::mem::zeroed();
            who.StructSize = std::mem::size_of::<CF_SYNC_REGISTRATION>() as u32;
            who.ProviderName = name.as_ptr();
            who.ProviderVersion = version.as_ptr();
            who.ProviderId = GUID::from_u128(0x6d65_6466_6c69_7800_8000_0000_0000_0001);
            let mut how: CF_SYNC_POLICIES = std::mem::zeroed();
            how.StructSize = std::mem::size_of::<CF_SYNC_POLICIES>() as u32;
            how.Hydration.Primary = CF_HYDRATION_POLICY_FULL;
            how.Population.Primary = CF_POPULATION_POLICY_ALWAYS_FULL;
            let done = CfRegisterSyncRoot(folder.as_ptr(), &who, &how, CF_REGISTER_FLAG_NONE);
            assert!(done >= 0, "dossier refusé : {done:#x}");
            let calls = [
                CF_CALLBACK_REGISTRATION { Type: CF_CALLBACK_TYPE_FETCH_DATA, Callback: Some(ask) },
                CF_CALLBACK_REGISTRATION { Type: CF_CALLBACK_TYPE_CANCEL_FETCH_DATA, Callback: Some(dropped) },
                CF_CALLBACK_REGISTRATION { Type: CF_CALLBACK_TYPE_NONE, Callback: None },
            ];
            let done = CfConnectSyncRoot(
                folder.as_ptr(),
                calls.as_ptr(),
                std::ptr::null(),
                CF_CONNECT_FLAG_NONE,
                &mut key,
            );
            assert!(done >= 0, "connexion refusée : {done:#x}");
            let mut file: CF_PLACEHOLDER_CREATE_INFO = std::mem::zeroed();
            file.RelativeFileName = film.as_ptr();
            file.FsMetadata.BasicInfo.FileAttributes = 0x80; // fichier ordinaire
            file.FsMetadata.FileSize = 64 * 1024 * 1024;
            file.FileIdentity = identity.as_ptr().cast();
            file.FileIdentityLength = identity.len() as u32;
            file.Flags = CF_PLACEHOLDER_CREATE_FLAG_MARK_IN_SYNC;
            let mut made = 0;
            let done = CfCreatePlaceholders(folder.as_ptr(), &mut file, 1, CF_CREATE_FLAG_NONE, &mut made);
            assert!(done >= 0 && file.Result >= 0, "film refusé : {done:#x} {:#x}", file.Result);
        }

        let path = root.join("film.mkv").to_string_lossy().into_owned();
        assert!(is_online_only(&path), "le film devrait être en ligne uniquement");
        let cancel = Arc::new(AtomicBool::new(false));
        let reader = {
            let (path, cancel) = (path.clone(), cancel.clone());
            std::thread::spawn(move || download(&path, &AtomicU64::new(0), &cancel))
        };
        assert!(wait(|| ASKED.load(Ordering::SeqCst) > 0, 15), "téléchargement jamais demandé");

        // Ce qui se passait avant : demander l'arrêt ne suffit pas, la lecture reste bloquée.
        cancel.store(true, Ordering::Relaxed);
        std::thread::sleep(Duration::from_secs(1));
        println!("::notice::Sans interruption, la lecture reste bloquée : {}", !reader.is_finished());

        let begun = Instant::now();
        while !reader.is_finished() && begun.elapsed() < Duration::from_secs(10) {
            interrupt(&reader);
            std::thread::sleep(Duration::from_millis(50));
        }
        let freed = reader.is_finished();
        println!("::notice::Lecture rendue : {freed}, en {} ms", begun.elapsed().as_millis());
        let told = wait(|| DROPPED.load(Ordering::SeqCst) > 0, 5);
        println!("::notice::Le fournisseur (OneDrive) est prévenu de l'arrêt : {told}");

        // Deux fois : un film déjà marqué doit pouvoir l'être à nouveau.
        let marks = [free_up(&path), free_up(&path)];
        let attributes = std::fs::symlink_metadata(&path).map(|m| m.file_attributes()).unwrap_or(0);
        println!("::notice::Film marqué à libérer : {marks:?}, attributs {attributes:#x}");
        let still_online = is_online_only(&path);

        unsafe {
            CfDisconnectSyncRoot(key);
            CfUnregisterSyncRoot(folder.as_ptr());
        }
        let _ = std::fs::remove_dir_all(&root);
        assert!(freed, "la lecture est restée bloquée");
        assert!(told, "OneDrive n'est pas prévenu");
        assert_eq!(marks, [true, true]);
        assert_eq!(attributes & (PINNED | UNPINNED), UNPINNED);
        assert!(still_online);
    }
}
