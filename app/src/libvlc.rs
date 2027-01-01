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

/// Régulateur de son : le compresseur de VLC. Les voix gagnent environ 7 dB, une explosion en
/// perd 6, et rien ne sature (mesuré par `regulateur` plus bas).
const CALM: [&str; 7] = [
    "--compressor-rms-peak=0.2",
    "--compressor-attack=5",
    "--compressor-release=300",
    "--compressor-threshold=-24",
    "--compressor-ratio=8",
    "--compressor-knee=6",
    "--compressor-makeup-gain=9",
];

#[repr(C)]
struct ObjectList {
    kind: c_int,
    count: c_int,
    values: *const Ptr,
}

/// libvlc ne sait pas poser un filtre de son : on passe par libvlccore, comme il le fait
/// lui-même pour son égaliseur. Identique dans toute la branche 3.0.
struct Core {
    set: unsafe extern "C" fn(Ptr, *const c_char, c_int, *const c_char) -> c_int,
    children: unsafe extern "C" fn(Ptr) -> *mut ObjectList,
    release: unsafe extern "C" fn(*mut ObjectList),
    _lib: Library,
}

impl Core {
    fn load(dir: &Path) -> Option<Self> {
        let plugin = if cfg!(windows) {
            dir.join("plugins").join("audio_filter").join("libcompressor_plugin.dll")
        } else {
            dir.join("vlc/plugins/audio_filter/libcompressor_plugin.so")
        };
        if !plugin.is_file() {
            return None;
        }
        let lib = open_library(dir, if cfg!(windows) { "libvlccore.dll" } else { "libvlccore.so.9" }).ok()?;
        unsafe {
            Some(Core {
                set: *lib.get(b"var_SetChecked\0").ok()?,
                children: *lib.get(b"vlc_list_children\0").ok()?,
                release: *lib.get(b"vlc_list_release\0").ok()?,
                _lib: lib,
            })
        }
    }

    /// Filtre du son qui s'ouvrira, et de celui déjà ouvert.
    unsafe fn filter(&self, player: Ptr, name: &CStr) {
        const TEXT: c_int = 0x40;
        let variable = c"audio-filter".as_ptr();
        (self.set)(player, variable, TEXT, name.as_ptr());
        let list = (self.children)(player);
        let Some(all) = list.as_ref() else { return };
        for i in 0..all.count.max(0) as usize {
            let object = *all.values.add(i);
            // Le premier champ d'un objet de VLC est son genre.
            let kind = *(object as *const *const c_char);
            if !kind.is_null() && CStr::from_ptr(kind) == c"audio output" {
                (self.set)(object, variable, TEXT, name.as_ptr());
            }
        }
        (self.release)(list);
    }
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
    /// Absent : VLC trop différent, le régulateur n'est pas proposé.
    core: Option<Core>,
    instance: Ptr,
    player: Ptr,
}

unsafe impl Send for Player {}
unsafe impl Sync for Player {}

fn open_library(dir: &Path, name: &str) -> Result<Library, String> {
    #[cfg(windows)]
    {
        use libloading::os::windows::{Library as Dll, LOAD_WITH_ALTERED_SEARCH_PATH};
        // Cherche libvlccore.dll à côté de libvlc.dll, pas à côté de Medflix.
        unsafe { Dll::load_with_flags(dir.join(name), LOAD_WITH_ALTERED_SEARCH_PATH) }
            .map(Library::from)
            .map_err(|e| e.to_string())
    }
    #[cfg(not(windows))]
    unsafe { Library::new(dir.join(name)) }.map_err(|e| e.to_string())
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
        let api = unsafe { Api::load(open_library(dir, if cfg!(windows) { "libvlc.dll" } else { "libvlc.so.5" })?)? };
        let version = unsafe { CStr::from_ptr((api.get_version)()) }.to_string_lossy().into_owned();
        // VLC 4 change la signature de plusieurs fonctions : seule la branche 3 est sûre.
        if !version.starts_with("3.") {
            return Err(format!("version de VLC non prise en charge : {version}"));
        }
        let core = Some(dir).filter(|_| version.starts_with("3.0.")).and_then(Core::load);
        // VLC refuse de démarrer avec les réglages d'un filtre qu'il n'a pas.
        let calm = CALM.iter().filter(|_| core.is_some()).copied();
        let args: Vec<CString> = options.iter().map(String::as_str).chain(calm).map(c_text).collect::<Result<_, _>>()?;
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
            Ok(Player { api, core, instance, player })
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
    pub fn can_calm(&self) -> bool {
        self.core.is_some()
    }
    /// Régulateur de son, avant ou pendant la lecture.
    pub fn calm(&self, on: bool) {
        if let Some(core) = &self.core {
            unsafe { core.filter(self.player, if on { c"compressor" } else { c"" }) };
        }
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

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    const RATE: usize = 48_000;

    /// Une « voix » (1 kHz, -28 dB) puis une « explosion » (-9 dB), trois secondes chacune.
    fn sound(path: &Path) {
        let samples = (0..RATE * 6).flat_map(|i| {
            let level = if i < RATE * 3 { -28.0 } else { -9.0 };
            let peak = 10f64.powf(level / 20.0) * std::f64::consts::SQRT_2;
            let x = (peak * (i as f64 / RATE as f64 * 1000.0 * std::f64::consts::TAU).sin() * 32767.0) as i16;
            [x, x]
        });
        let data: Vec<u8> = samples.flat_map(i16::to_le_bytes).collect();
        let mut out = b"RIFF".to_vec();
        out.extend((36 + data.len() as u32).to_le_bytes());
        out.extend(b"WAVEfmt ");
        out.extend(16u32.to_le_bytes());
        out.extend([1u16, 2].iter().flat_map(|n| n.to_le_bytes()));
        out.extend([RATE as u32, RATE as u32 * 4].iter().flat_map(|n| n.to_le_bytes()));
        out.extend([4u16, 16].iter().flat_map(|n| n.to_le_bytes()));
        out.extend(b"data");
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(data);
        std::fs::write(path, out).unwrap();
    }

    /// Niveaux (dB) de la voix et de l'explosion dans ce que VLC aurait envoyé aux enceintes.
    fn levels(engine: &Path, dir: &Path, calm: bool) -> [f64; 2] {
        let (from, to) = (dir.join("son.wav"), dir.join("enceintes.wav"));
        sound(&from);
        let _ = std::fs::remove_file(&to);
        let options = ["--no-video".into(), "--aout=afile".into(), "--audiofile-format=s16".into(), format!("--audiofile-file={}", to.display())];
        let p = Player::open(engine, &options, &from.to_string_lossy(), 0, Surface::X11(1)).unwrap();
        assert!(p.can_calm(), "régulateur absent de ce VLC");
        p.calm(calm);
        p.play();
        let begun = Instant::now();
        while p.state() != State::Ended && begun.elapsed() < Duration::from_secs(30) {
            std::thread::sleep(Duration::from_millis(50));
        }
        p.stop();
        drop(p);
        let bytes = std::fs::read(&to).unwrap();
        let start = bytes.windows(4).position(|w| w == b"data").unwrap() + 8;
        let left: Vec<f64> = bytes[start..].chunks_exact(4).map(|c| i16::from_le_bytes([c[0], c[1]]) as f64 / 32768.0).collect();
        [0.5, 3.5].map(|s| {
            let part = &left[(s * RATE as f64) as usize..][..RATE * 2];
            20.0 * (part.iter().map(|x| x * x).sum::<f64>() / part.len() as f64).sqrt().log10()
        })
    }

    /// Mesure le régulateur avec un vrai VLC (voir aussi film.rs, sous Windows).
    pub fn regulator(engine: &Path, dir: &Path) {
        let ([voice, boom], [calm_voice, calm_boom]) = (levels(engine, dir, false), levels(engine, dir, true));
        println!("::notice::Régulateur : voix {voice:.1} → {calm_voice:.1} dB, explosion {boom:.1} → {calm_boom:.1} dB");
        assert!((voice + 28.0).abs() < 0.5 && (boom + 9.0).abs() < 0.5, "sans régulateur, le son doit rester intact");
        assert!(calm_voice - voice > 5.0, "voix pas assez relevée");
        assert!(boom - calm_boom > 3.0, "explosion pas assez adoucie");
    }

    #[test]
    #[ignore = "demande VLC"]
    #[cfg(not(windows))]
    fn regulateur_de_son() {
        regulator(Path::new("/usr/lib/x86_64-linux-gnu"), &std::env::temp_dir());
    }
}
