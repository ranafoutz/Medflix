//! Moteur de lecture de VLC (libvlc), pris dans le même dossier que vlc.exe : celui du PC
//! ou notre copie. Chargé à la demande ; rien n'est lié à la compilation.

use libloading::Library;
use std::ffi::{c_char, c_int, c_uint, c_void, CStr, CString};
use std::path::Path;

type Ptr = *mut c_void;

/// Liste chaînée rendue par libvlc pour les langues et les sous-titres.
#[repr(C)]
struct TrackNode {
    id: c_int,
    name: *const c_char,
    next: *mut TrackNode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Waiting,
    Playing,
    Paused,
    Ended,
    Failed,
}

/// Une piste proposée dans le menu. `id` : numéro donné par libvlc (-1 = aucune).
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Choice {
    pub id: i32,
    pub name: String,
}

macro_rules! api {
    ($($name:ident: fn($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        /// Fonctions de libvlc 3 utilisées par le lecteur.
        struct Api { $($name: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)* _lib: Library }
        impl Api {
            unsafe fn load(lib: Library) -> Result<Self, String> {
                Ok(Api {
                    $($name: *lib
                        .get(concat!("libvlc_", stringify!($name), "\0").as_bytes())
                        .map_err(|e| e.to_string())?,)*
                    _lib: lib,
                })
            }
        }
    };
}

api! {
    get_version: fn() -> *const c_char;
    new: fn(c_int, *const *const c_char) -> Ptr;
    release: fn(Ptr);
    media_new_path: fn(Ptr, *const c_char) -> Ptr;
    media_add_option: fn(Ptr, *const c_char);
    media_release: fn(Ptr);
    media_player_new_from_media: fn(Ptr) -> Ptr;
    media_player_release: fn(Ptr);
    media_player_play: fn(Ptr) -> c_int;
    media_player_set_pause: fn(Ptr, c_int);
    media_player_stop: fn(Ptr);
    media_player_get_state: fn(Ptr) -> c_int;
    media_player_get_time: fn(Ptr) -> i64;
    media_player_set_time: fn(Ptr, i64);
    media_player_get_length: fn(Ptr) -> i64;
    media_player_set_hwnd: fn(Ptr, Ptr);
    media_player_set_xwindow: fn(Ptr, u32);
    media_player_has_vout: fn(Ptr) -> c_uint;
    audio_get_volume: fn(Ptr) -> c_int;
    audio_set_volume: fn(Ptr, c_int) -> c_int;
    audio_get_track: fn(Ptr) -> c_int;
    audio_set_track: fn(Ptr, c_int) -> c_int;
    audio_get_track_description: fn(Ptr) -> *mut TrackNode;
    video_get_spu: fn(Ptr) -> c_int;
    video_set_spu: fn(Ptr, c_int) -> c_int;
    video_get_spu_description: fn(Ptr) -> *mut TrackNode;
    video_set_mouse_input: fn(Ptr, c_uint);
    video_set_key_input: fn(Ptr, c_uint);
    track_description_list_release: fn(*mut TrackNode);
}

/// Où dessiner l'image.
#[derive(Clone, Copy)]
pub enum Surface {
    #[cfg_attr(not(windows), allow(dead_code))]
    Hwnd(isize),
    #[cfg_attr(windows, allow(dead_code))]
    X11(u32),
}

/// Un film ouvert. libvlc accepte les appels depuis n'importe quel fil.
pub struct Player {
    api: Api,
    instance: Ptr,
    player: Ptr,
}

unsafe impl Send for Player {}
unsafe impl Sync for Player {}

fn open_library(dir: &Path) -> Result<Library, String> {
    #[cfg(windows)]
    {
        use libloading::os::windows::{Library as Dll, LOAD_WITH_ALTERED_SEARCH_PATH};
        // Cherche libvlccore.dll à côté de libvlc.dll, pas à côté de Medflix.
        unsafe { Dll::load_with_flags(dir.join("libvlc.dll"), LOAD_WITH_ALTERED_SEARCH_PATH) }
            .map(Library::from)
            .map_err(|e| e.to_string())
    }
    #[cfg(not(windows))]
    unsafe { Library::new(dir.join("libvlc.so.5")) }.map_err(|e| e.to_string())
}

fn c_text(text: &str) -> Result<CString, String> {
    CString::new(text).map_err(|_| "texte invalide".to_string())
}

impl Player {
    /// Prépare le film sans le lancer. `options` : celles de la ligne de commande de VLC.
    pub fn open(dir: &Path, options: &[String], file: &str, start_ms: i64, surface: Surface) -> Result<Self, String> {
        // Sans emplacement, VLC ouvrirait sa propre fenêtre.
        if matches!(surface, Surface::Hwnd(0) | Surface::X11(0)) {
            return Err("fenêtre du film introuvable".into());
        }
        let api = unsafe { Api::load(open_library(dir)?)? };
        let version = unsafe { CStr::from_ptr((api.get_version)()) }.to_string_lossy().into_owned();
        // VLC 4 change la signature de plusieurs fonctions : seule la branche 3 est sûre.
        if !version.starts_with("3.") {
            return Err(format!("version de VLC non prise en charge : {version}"));
        }
        let args: Vec<CString> = options.iter().map(|o| c_text(o)).collect::<Result<_, _>>()?;
        let argv: Vec<*const c_char> = args.iter().map(|a| a.as_ptr()).collect();
        let path = c_text(file)?;
        let start = c_text(&format!(":start-time={}", start_ms / 1000))?;
        unsafe {
            let instance = (api.new)(argv.len() as c_int, argv.as_ptr());
            if instance.is_null() {
                return Err("le moteur de VLC refuse de démarrer".into());
            }
            let media = (api.media_new_path)(instance, path.as_ptr());
            if media.is_null() {
                (api.release)(instance);
                return Err("film illisible".into());
            }
            if start_ms > 0 {
                (api.media_add_option)(media, start.as_ptr());
            }
            let player = (api.media_player_new_from_media)(media);
            (api.media_release)(media);
            if player.is_null() {
                (api.release)(instance);
                return Err("lecteur indisponible".into());
            }
            match surface {
                Surface::Hwnd(w) => (api.media_player_set_hwnd)(player, w as Ptr),
                Surface::X11(w) => (api.media_player_set_xwindow)(player, w),
            }
            // Souris et clavier : c'est la fenêtre des boutons qui les reçoit.
            (api.video_set_mouse_input)(player, 0);
            (api.video_set_key_input)(player, 0);
            Ok(Player { api, instance, player })
        }
    }

    pub fn play(&self) -> bool {
        unsafe { (self.api.media_player_play)(self.player) == 0 }
    }
    pub fn pause(&self, on: bool) {
        unsafe { (self.api.media_player_set_pause)(self.player, on as c_int) }
    }
    /// À ne pas appeler depuis le fil des fenêtres : libvlc l'attend pour fermer l'image.
    pub fn stop(&self) {
        unsafe { (self.api.media_player_stop)(self.player) }
    }
    pub fn state(&self) -> State {
        match unsafe { (self.api.media_player_get_state)(self.player) } {
            3 => State::Playing,
            4 => State::Paused,
            5 | 6 => State::Ended,
            7 => State::Failed,
            _ => State::Waiting,
        }
    }
    /// Une image est affichée (faux aussi pour un fichier sans vidéo).
    pub fn has_picture(&self) -> bool {
        unsafe { (self.api.media_player_has_vout)(self.player) > 0 }
    }
    pub fn time(&self) -> i64 {
        unsafe { (self.api.media_player_get_time)(self.player) }.max(0)
    }
    pub fn seek(&self, ms: i64) {
        unsafe { (self.api.media_player_set_time)(self.player, ms.max(0)) }
    }
    pub fn length(&self) -> i64 {
        unsafe { (self.api.media_player_get_length)(self.player) }.max(0)
    }
    /// None tant que le son n'est pas ouvert.
    pub fn volume(&self) -> Option<i32> {
        Some(unsafe { (self.api.audio_get_volume)(self.player) }).filter(|v| *v >= 0)
    }
    pub fn set_volume(&self, percent: i32) {
        unsafe { (self.api.audio_set_volume)(self.player, percent.clamp(0, 100)) };
    }
    pub fn audio(&self) -> i32 {
        unsafe { (self.api.audio_get_track)(self.player) }
    }
    pub fn set_audio(&self, id: i32) {
        unsafe { (self.api.audio_set_track)(self.player, id) };
    }
    pub fn subtitles(&self) -> i32 {
        unsafe { (self.api.video_get_spu)(self.player) }
    }
    pub fn set_subtitles(&self, id: i32) {
        unsafe { (self.api.video_set_spu)(self.player, id) };
    }
    pub fn audio_list(&self) -> Vec<Choice> {
        self.list(unsafe { (self.api.audio_get_track_description)(self.player) })
    }
    pub fn subtitle_list(&self) -> Vec<Choice> {
        self.list(unsafe { (self.api.video_get_spu_description)(self.player) })
    }

    /// Copie la liste sans l'entrée « Désactiver » (-1), puis la rend à libvlc.
    fn list(&self, first: *mut TrackNode) -> Vec<Choice> {
        let mut out = Vec::new();
        let mut node = first;
        while let Some(n) = unsafe { node.as_ref() } {
            if n.id >= 0 && !n.name.is_null() {
                let name = unsafe { CStr::from_ptr(n.name) }.to_string_lossy().into_owned();
                out.push(Choice { id: n.id, name });
            }
            node = n.next;
        }
        if !first.is_null() {
            unsafe { (self.api.track_description_list_release)(first) };
        }
        out
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        unsafe {
            (self.api.media_player_release)(self.player);
            (self.api.release)(self.instance);
        }
    }
}
