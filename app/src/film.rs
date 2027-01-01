//! Lecteur intégré : `medflix.exe --film=<demande>`.
//!
//! Un processus à part, lancé par Medflix pour chaque film : s'il plante, Medflix reste
//! ouvert et rouvre le film dans VLC. Deux fenêtres superposées : « film », noire, où
//! libvlc dessine l'image, et « commandes », transparente, avec les boutons (film.html).
//!
//! Dialogue avec Medflix, une ligne par message : « lecture » dès que l'image et les
//! boutons sont là, « fin » juste avant de se fermer ; « stop » en entrée arrête le film.
//! « suivant {…} » ou « precedent {…} » vient avant « fin » quand un autre épisode est demandé.

use crate::libvlc::{Choice, Player, State as Engine, Surface};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::window::{Color, WindowBuilder};
use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize, State, WebviewUrl, WebviewWindowBuilder, WindowEvent};

pub const ARG: &str = "--film=";
pub const STARTED: &str = "lecture";
pub const FINISHED: &str = "fin";
/// Suivis de ce que l'autre épisode doit garder (voir `Kept`).
pub const NEXT: &str = "suivant ";
pub const PREVIOUS: &str = "precedent ";
pub const STOP: &str = "stop";
/// Le film n'a pas pu démarrer ici : Medflix l'ouvre dans VLC.
const CANNOT_PLAY: i32 = 3;
/// Au-delà, on laisse la main à VLC.
/// Le tout premier film est lent sur un vieux PC (moteur lu sur le disque, antivirus).
const START_LIMIT: Duration = Duration::from_secs(40);
/// Épisode fini, proposition sans réponse : retour à Medflix.
const NEXT_LIMIT: Duration = Duration::from_secs(120);

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Request {
    pub file: String,
    pub title: String,
    /// Dossier de libvlc.
    pub engine: PathBuf,
    /// Langue et sous-titres demandés, en options VLC.
    pub options: Vec<String>,
    pub no_subtitles: bool,
    /// Place de la fenêtre Medflix (x, y, largeur, hauteur, en pixels de l'écran).
    pub rect: Option<[i32; 4]>,
    pub fullscreen: bool,
    /// Volume et endroits où reprendre.
    pub memory: PathBuf,
    /// Titres des épisodes voisins ; aucun des deux pour un film.
    #[serde(default)]
    pub previous: Option<String>,
    #[serde(default)]
    pub next: Option<String>,
}

/// Ce qui passe d'un épisode à l'autre.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    /// Rangs des pistes choisies à la main ; -1 : sous-titres coupés.
    pub audio: Option<usize>,
    pub subtitles: Option<i64>,
    /// Plein écran, et place de la fenêtre sinon.
    pub fullscreen: Option<bool>,
    pub rect: Option<[i32; 4]>,
}

// ---------- Mémoire : volume, reprise ----------

#[derive(Default, Serialize, Deserialize)]
struct Memory {
    volume: Option<i32>,
    /// Régulateur de son allumé.
    #[serde(default)]
    calm: bool,
    /// Fichier → endroit (ms) et date (s), pour oublier les plus anciens.
    #[serde(default)]
    films: HashMap<String, (i64, u64)>,
}

const MAX_FILMS: usize = 300;

/// Où reprendre : ni dans la première minute, ni pendant le générique de fin.
fn worth_resuming(time: i64, length: i64) -> bool {
    time >= 60_000 && length > 0 && time < length * 94 / 100
}

impl Memory {
    fn read(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    fn note(&mut self, file: &str, time: i64, length: i64, now: u64) {
        let key = file.to_lowercase();
        if worth_resuming(time, length) {
            self.films.insert(key, (time, now));
        } else {
            self.films.remove(&key);
        }
        while self.films.len() > MAX_FILMS {
            let Some(oldest) = self.films.iter().min_by_key(|(_, v)| v.1).map(|(k, _)| k.clone()) else { break };
            self.films.remove(&oldest);
        }
    }

    /// Écrit à côté puis remplace : une coupure ne laisse jamais un fichier à moitié écrit.
    fn write(&self, path: &Path) {
        let temp = path.with_extension("tmp");
        if let Ok(text) = serde_json::to_string(self) {
            if std::fs::write(&temp, text).is_ok() {
                let _ = std::fs::rename(&temp, path);
            }
        }
    }
}

// ---------- État ----------

struct Film {
    request: Request,
    player: OnceLock<Player>,
    /// La page des boutons a répondu.
    controls: AtomicBool,
    started: AtomicBool,
    closing: AtomicBool,
    /// L'utilisateur a choisi ses sous-titres : on n'y touche plus.
    subtitles_chosen: AtomicBool,
    kept: Mutex<Kept>,
    /// Épisode fini : l'écran noir reste, avec la proposition du suivant.
    ended: AtomicBool,
    /// Proposition écartée.
    no_next: AtomicBool,
    /// Endroit où le film a repris (0 = depuis le début).
    resumed: AtomicI64,
    memory: Mutex<Memory>,
}

fn say(word: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{word}");
    let _ = out.flush();
}

/// Ce que la page des boutons affiche.
#[derive(Serialize)]
struct View {
    title: String,
    ready: bool,
    playing: bool,
    time: i64,
    length: i64,
    volume: Option<i32>,
    /// Régulateur de son ; None : pas proposé.
    calm: Option<bool>,
    fullscreen: bool,
    resumed: i64,
    audio: i32,
    audio_list: Vec<Choice>,
    subtitles: i32,
    subtitle_list: Vec<Choice>,
    previous: Option<String>,
    next: Option<String>,
    /// La proposition de fin n'a pas été écartée.
    offer: bool,
    ended: bool,
}

#[tauri::command(async)]
fn film_state(app: AppHandle, film: State<Arc<Film>>) -> View {
    film.controls.store(true, Ordering::SeqCst);
    look(&app, &film)
}

fn look(app: &AppHandle, film: &Film) -> View {
    let fullscreen = app.get_window("film").and_then(|w| w.is_fullscreen().ok()).unwrap_or(false);
    let p = film.player.get();
    View {
        title: film.request.title.clone(),
        ready: film.started.load(Ordering::SeqCst),
        playing: p.is_some_and(|p| p.state() == Engine::Playing),
        time: p.map_or(0, Player::time),
        length: p.map_or(0, Player::length),
        volume: p.and_then(Player::volume),
        calm: p.filter(|p| p.can_calm()).map(|_| film.memory.lock().unwrap().calm),
        fullscreen,
        resumed: film.resumed.load(Ordering::Relaxed),
        audio: p.map_or(-1, Player::audio),
        audio_list: p.map(Player::audio_list).unwrap_or_default(),
        subtitles: p.map_or(-1, Player::subtitles),
        subtitle_list: p.map(Player::subtitle_list).unwrap_or_default(),
        previous: film.request.previous.clone(),
        next: film.request.next.clone(),
        offer: !film.no_next.load(Ordering::Relaxed),
        ended: film.ended.load(Ordering::Relaxed),
    }
}

#[tauri::command(async)]
fn film_do(app: AppHandle, film: State<Arc<Film>>, action: String, value: Option<f64>) {
    let number = value.unwrap_or(0.0);
    match action.as_str() {
        "close" => return close(&app, &film, 0),
        // Accepté en fin d'épisode : celui-ci est vu.
        "next" => return go_to(&app, &film, NEXT, true),
        // Boutons précédent et suivant : l'endroit est gardé, pour y revenir.
        "episode" => return go_to(&app, &film, if number < 0.0 { PREVIOUS } else { NEXT }, false),
        "no-next" => {
            film.no_next.store(true, Ordering::Relaxed);
            return;
        }
        "fullscreen" => return set_fullscreen(&app, value.map(|v| v > 0.0)),
        "minimize" => {
            if let Some(w) = app.get_window("film") {
                let _ = w.minimize();
            }
            return;
        }
        _ => {}
    }
    let Some(p) = film.player.get().filter(|_| !film.ended.load(Ordering::Relaxed)) else { return };
    match action.as_str() {
        "toggle" => p.pause(p.state() == Engine::Playing),
        "seek" => {
            film.resumed.store(0, Ordering::Relaxed);
            // Tout au bout, le film se fermerait d'un coup : on garde les dernières secondes.
            p.seek((number as i64).min((p.length() - 2_000).max(0)));
        }
        "volume" => {
            let percent = (number as i32).clamp(0, 100);
            p.set_volume(percent);
            film.memory.lock().unwrap().volume = Some(percent);
        }
        // Gardé pour les films suivants, comme le volume.
        "calm" => {
            let on = value.map_or_else(|| !film.memory.lock().unwrap().calm, |v| v > 0.0);
            p.calm(on);
            let mut memory = film.memory.lock().unwrap();
            memory.calm = on;
            memory.write(&film.request.memory);
        }
        "audio" => {
            p.set_audio(number as i32);
            film.kept.lock().unwrap().audio = rank(p.audio_list(), number as i32);
        }
        "subtitles" => {
            film.subtitles_chosen.store(true, Ordering::Relaxed);
            p.set_subtitles(number as i32);
            film.kept.lock().unwrap().subtitles =
                if number < 0.0 { Some(-1) } else { rank(p.subtitle_list(), number as i32).map(|n| n as i64) };
        }
        _ => {}
    }
}

/// Place de cette piste dans la liste.
fn rank(list: Vec<Choice>, id: i32) -> Option<usize> {
    list.iter().position(|t| t.id == id)
}

/// Se ferme en demandant un autre épisode à Medflix.
fn go_to(app: &AppHandle, film: &Arc<Film>, which: &str, seen: bool) {
    let r = &film.request;
    let there = if which == NEXT { &r.next } else { &r.previous };
    if there.is_none() || !film.started.load(Ordering::SeqCst) || film.closing.load(Ordering::SeqCst) {
        return;
    }
    let mut kept = *film.kept.lock().unwrap();
    if let Some(w) = app.get_window("film") {
        kept.fullscreen = w.is_fullscreen().ok();
        if let (Ok(at), Ok(size)) = (w.inner_position(), w.inner_size()) {
            kept.rect = Some([at.x, at.y, size.width as i32, size.height as i32]);
        }
    }
    say(&format!("{which}{}", serde_json::to_string(&kept).unwrap_or_default()));
    close(app, film, 0);
    if seen {
        forget(film);
    }
}

/// La prochaine fois, le film repart du début.
fn forget(film: &Film) {
    let mut memory = film.memory.lock().unwrap();
    memory.films.remove(&film.request.file.to_lowercase());
    memory.write(&film.request.memory);
}

/// `None` : bascule.
fn set_fullscreen(app: &AppHandle, on: Option<bool>) {
    if let Some(w) = app.get_window("film") {
        let _ = w.set_fullscreen(on.unwrap_or_else(|| !w.is_fullscreen().unwrap_or(false)));
        follow(app);
        // Windows donne alors le clavier à la fenêtre de l'image, parfois un peu après.
        for wait in [0, 150, 400] {
            std::thread::sleep(Duration::from_millis(wait));
            focus_controls(app);
        }
    }
}

/// Le clavier va toujours aux boutons : à leur fenêtre, puis à la page qu'elle contient.
fn focus_controls(app: &AppHandle) {
    if let Some(top) = app.get_webview_window("commandes") {
        let _ = top.set_focus();
        let page: &tauri::Webview = top.as_ref();
        let _ = page.set_focus();
    }
}

/// La fenêtre des boutons couvre exactement celle du film.
fn follow(app: &AppHandle) {
    let (Some(film), Some(top)) = (app.get_window("film"), app.get_webview_window("commandes")) else {
        return;
    };
    if film.is_minimized().unwrap_or(false) {
        return;
    }
    if let (Ok(at), Ok(size)) = (film.inner_position(), film.inner_size()) {
        let _ = top.set_position(PhysicalPosition::new(at.x, at.y));
        let _ = top.set_size(PhysicalSize::new(size.width, size.height));
    }
}

fn remember(film: &Film) {
    let Some(p) = film.player.get() else { return };
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let mut memory = film.memory.lock().unwrap();
    let (time, length) = (p.time(), p.length());
    // Une fois le film arrêté, libvlc ne rend plus que des zéros.
    if length > 0 && time > 0 {
        memory.note(&film.request.file, time, length, now);
    }
    memory.write(&film.request.memory);
}

fn close(app: &AppHandle, film: &Arc<Film>, code: i32) {
    if film.closing.swap(true, Ordering::SeqCst) {
        return;
    }
    // Quoi qu'il arrive au moteur, la fenêtre ne reste jamais bloquée à l'écran.
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(4));
        std::process::exit(code);
    });
    if film.started.load(Ordering::SeqCst) {
        remember(film);
        say(FINISHED);
    }
    if let Some(p) = film.player.get() {
        p.pause(true);
        // Medflix revient dessous avant que l'image disparaisse.
        std::thread::sleep(Duration::from_millis(150));
        p.stop();
    }
    app.exit(code);
}

/// Surveille le film : départ, fin, erreur, mémoire.
fn watch(app: AppHandle, film: Arc<Film>, surface: Surface) {
    let r = &film.request;
    let resume = {
        let memory = film.memory.lock().unwrap();
        memory.films.get(&r.file.to_lowercase()).map_or(0, |v| v.0)
    };
    let mut options: Vec<String> = ["--no-video-title-show", "--no-osd", "--no-metadata-network-access"]
        .map(String::from)
        .into();
    options.extend(r.options.iter().cloned());
    let player = match Player::open(&r.engine, &options, &r.file, resume, surface) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("Lecteur intégré : {e}");
            return close(&app, &film, CANNOT_PLAY);
        }
    };
    film.resumed.store(resume, Ordering::Relaxed);
    let p = film.player.get_or_init(|| player);
    if film.memory.lock().unwrap().calm {
        p.calm(true);
    }
    if !p.play() {
        return close(&app, &film, CANNOT_PLAY);
    }

    let begun = Instant::now();
    let mut saved = Instant::now();
    let mut volume_set = false;
    let mut awake = false;
    loop {
        std::thread::sleep(Duration::from_millis(100));
        if film.closing.load(Ordering::SeqCst) {
            return;
        }
        let state = p.state();
        // Le son s'ouvre un peu après l'image : le volume habituel est remis dès que possible.
        if !volume_set && p.volume().is_some() {
            volume_set = true;
            if let Some(v) = film.memory.lock().unwrap().volume {
                p.set_volume(v);
            }
        }
        if !film.started.load(Ordering::SeqCst) {
            if state == Engine::Failed || state == Engine::Ended || begun.elapsed() > START_LIMIT {
                return close(&app, &film, CANNOT_PLAY);
            }
            if state == Engine::Playing && p.has_picture() && film.controls.load(Ordering::SeqCst) {
                film.started.store(true, Ordering::SeqCst);
                say(STARTED);
            }
        } else if matches!(state, Engine::Ended | Engine::Failed) {
            if state == Engine::Ended {
                forget(&film);
                if r.next.is_some() && !film.no_next.load(Ordering::Relaxed) {
                    return wait_for_answer(&app, &film);
                }
            }
            return close(&app, &film, 0);
        }
        // Sous-titres refusés : VLC peut quand même en activer au démarrage.
        if r.no_subtitles
            && !film.subtitles_chosen.load(Ordering::Relaxed)
            && begun.elapsed() < Duration::from_secs(10)
            && p.subtitles() >= 0
        {
            p.set_subtitles(-1);
        }
        if saved.elapsed() > Duration::from_secs(15) {
            saved = Instant::now();
            remember(&film);
        }
        let playing = state == Engine::Playing;
        if playing != awake {
            awake = playing;
            keep_screen_on(playing);
        }
    }
}

/// Épisode fini : le suivant reste proposé un moment, puis Medflix revient.
fn wait_for_answer(app: &AppHandle, film: &Arc<Film>) {
    film.ended.store(true, Ordering::SeqCst);
    keep_screen_on(false);
    let begun = Instant::now();
    while begun.elapsed() < NEXT_LIMIT && !film.no_next.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(100));
        if film.closing.load(Ordering::SeqCst) {
            return;
        }
    }
    close(app, film, 0);
}

/// Ni veille ni écran noir pendant le film ; normal en pause.
fn keep_screen_on(on: bool) {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Power::{
            SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
        };
        SetThreadExecutionState(if on {
            ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED
        } else {
            ES_CONTINUOUS
        });
    }
    #[cfg(not(windows))]
    let _ = on;
}

/// Demande lue sur la ligne de commande, si ce lancement est celui d'un film.
pub fn requested() -> Option<Request> {
    std::env::args()
        .find_map(|a| a.strip_prefix(ARG).map(str::to_string))
        .and_then(|text| serde_json::from_str(&text).ok())
}

pub fn run(request: Request, browser_args: &'static str) {
    let film = Arc::new(Film {
        memory: Mutex::new(Memory::read(&request.memory)),
        request,
        player: OnceLock::new(),
        controls: AtomicBool::new(false),
        started: AtomicBool::new(false),
        closing: AtomicBool::new(false),
        subtitles_chosen: AtomicBool::new(false),
        kept: Mutex::default(),
        ended: AtomicBool::new(false),
        no_next: AtomicBool::new(false),
        resumed: AtomicI64::new(0),
    });
    let built = tauri::Builder::default()
        .manage(film.clone())
        .invoke_handler(tauri::generate_handler![film_state, film_do])
        .setup(move |app| {
            let window = WindowBuilder::new(app, "film")
                .title(format!("{} — Medflix", film.request.title))
                .decorations(false)
                .shadow(false)
                .background_color(Color(0, 0, 0, 255))
                .inner_size(1280.0, 720.0)
                .min_inner_size(480.0, 270.0)
                .visible(false)
                .build()?;
            // En plein écran, c'est la taille retrouvée en le quittant : les trois quarts de l'écran, au centre.
            let screen = window.current_monitor()?.or(window.primary_monitor()?).map(|m| {
                let (at, size) = (m.position(), m.size());
                let (width, height) = (size.width as i32 * 3 / 4, size.height as i32 * 3 / 4);
                [at.x + size.width as i32 / 8, at.y + size.height as i32 / 8, width, height]
            });
            let place = if film.request.fullscreen { screen } else { film.request.rect.or(screen) };
            if let Some([x, y, width, height]) = place {
                window.set_position(PhysicalPosition::new(x, y))?;
                window.set_size(PhysicalSize::new(width.max(480) as u32, height.max(270) as u32))?;
            }
            if film.request.fullscreen {
                window.set_fullscreen(true)?;
            }
            window.show()?;
            let controls = WebviewWindowBuilder::new(app, "commandes", WebviewUrl::App("film.html".into()))
                .title("Medflix")
                .decorations(false)
                .shadow(false)
                .transparent(true)
                .background_color(Color(0, 0, 0, 0))
                .resizable(false)
                .skip_taskbar(true)
                .additional_browser_args(browser_args);
            #[cfg(windows)]
            let controls = controls.owner_raw(window.hwnd()?);
            #[cfg(target_os = "linux")]
            let controls = controls.transient_for_raw(&window.gtk_window()?);
            let controls = controls.build()?;
            follow(app.handle());
            focus_controls(app.handle());

            let handle = app.handle().clone();
            window.on_window_event(move |event| match event {
                WindowEvent::Moved(_) | WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => follow(&handle),
                // Retour par la barre des tâches : les touches vont aux boutons.
                WindowEvent::Focused(true) => focus_controls(&handle),
                WindowEvent::CloseRequested { api, .. } => {
                    api.prevent_close();
                    let app = handle.clone();
                    std::thread::spawn(move || close(&app, &app.state::<Arc<Film>>(), 0));
                }
                _ => {}
            });
            let handle = app.handle().clone();
            controls.on_window_event(move |event| {
                // Alt+F4 vise la fenêtre des boutons : même effet que la croix.
                if let WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let app = handle.clone();
                    std::thread::spawn(move || close(&app, &app.state::<Arc<Film>>(), 0));
                }
            });

            let handle = app.handle().clone();
            std::thread::spawn(move || {
                for line in std::io::stdin().lock().lines().map_while(Result::ok) {
                    if line.trim() == STOP {
                        close(&handle, &handle.state::<Arc<Film>>(), 0);
                    }
                    // Essais automatiques seulement : où en est le lecteur ?
                    #[cfg(debug_assertions)]
                    if line.trim() == "etat" {
                        let view = look(&handle, &handle.state::<Arc<Film>>());
                        say(&serde_json::to_string(&view).unwrap_or_default());
                    }
                }
            });

            let surface = surface_of(&window)?;
            let (handle, film) = (app.handle().clone(), film.clone());
            std::thread::spawn(move || watch(handle, film, surface));
            Ok(())
        })
        .run(tauri::generate_context!());
    if let Err(e) = built {
        eprintln!("Lecteur intégré : {e}");
        std::process::exit(CANNOT_PLAY);
    }
}

#[cfg(windows)]
fn surface_of(window: &tauri::Window) -> tauri::Result<Surface> {
    Ok(Surface::Hwnd(window.hwnd()?.0 as isize))
}

/// Sous Linux : pour les essais seulement, Medflix ne sort que pour Windows.
#[cfg(not(windows))]
fn surface_of(window: &tauri::Window) -> tauri::Result<Surface> {
    use gtk::prelude::*;
    let gtk = window.gtk_window()?;
    gtk.realize();
    let id = gtk
        .window()
        .and_then(|w| w.downcast::<gdkx11::X11Window>().ok())
        .map_or(0, |w| w.xid() as u32);
    Ok(Surface::X11(id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reprise_ni_au_debut_ni_au_generique() {
        let film = 7_200_000;
        assert!(!worth_resuming(30_000, film));
        assert!(worth_resuming(60_000, film));
        assert!(worth_resuming(6_000_000, film));
        assert!(!worth_resuming(6_900_000, film), "générique de fin");
        assert!(!worth_resuming(100_000, 0), "durée inconnue");
    }

    #[test]
    fn memoire_oublie_les_plus_anciens_et_les_films_finis() {
        let mut m = Memory::default();
        for i in 0..(MAX_FILMS + 5) {
            m.note(&format!("C:\\F{i}.mkv"), 600_000, 7_200_000, i as u64);
        }
        assert_eq!(m.films.len(), MAX_FILMS);
        assert!(!m.films.contains_key("c:\\f4.mkv") && m.films.contains_key("c:\\f5.mkv"));
        m.note("C:\\F10.MKV", 7_100_000, 7_200_000, 999);
        assert!(!m.films.contains_key("c:\\f10.mkv"), "vu jusqu'au bout");
    }

    #[test]
    fn memoire_relue_et_fichier_abime_ignore() {
        let path = std::env::temp_dir().join(format!("medflix-lecteur-{}.json", std::process::id()));
        let mut m = Memory { volume: Some(70), calm: true, ..Default::default() };
        m.note("a.mkv", 600_000, 7_200_000, 1);
        m.write(&path);
        let back = Memory::read(&path);
        assert_eq!((back.volume, back.calm, back.films.get("a.mkv").copied()), (Some(70), true, Some((600_000, 1))));
        // Fichier d'une version plus ancienne.
        std::fs::write(&path, r#"{"volume":40,"films":{}}"#).unwrap();
        assert_eq!((Memory::read(&path).volume, Memory::read(&path).calm), (Some(40), false));
        std::fs::write(&path, "{abîmé").unwrap();
        assert!(Memory::read(&path).films.is_empty());
        let _ = std::fs::remove_file(path);
    }

    /// Souris, clavier et photos de l'écran, par un seul PowerShell gardé ouvert.
    #[cfg(windows)]
    struct Robot {
        input: std::process::ChildStdin,
        answers: std::sync::mpsc::Receiver<String>,
    }

    #[cfg(windows)]
    impl Robot {
        fn new() -> Self {
            use std::process::{Command, Stdio};
            let mut shell = Command::new("powershell")
                .args(["-NoProfile", "-Command", "-"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let mut robot = Robot { answers: lines_of(shell.stdout.take().unwrap()), input: shell.stdin.take().unwrap() };
            robot.run("Add-Type -AssemblyName System.Windows.Forms,System.Drawing");
            robot.run("Add-Type -Name M -Namespace W -MemberDefinition '[DllImport(\"user32.dll\")] public static extern void mouse_event(uint f, int x, int y, uint d, int e);'");
            robot
        }
        fn run(&mut self, command: &str) {
            writeln!(self.input, "{command}; Write-Output 'fait'").unwrap();
            while self.answers.recv_timeout(Duration::from_secs(60)).expect("PowerShell répond") != "fait" {}
        }
        fn keys(&mut self, keys: &str) {
            self.run(&format!("[System.Windows.Forms.SendKeys]::SendWait('{keys}')"));
        }
        fn mouse(&mut self, x: i32, y: i32) {
            // Deux mouvements : la page ignore une souris qui n'a pas bougé.
            for (x, y) in [(x - 7, y - 5), (x, y)] {
                self.run(&format!("[System.Windows.Forms.Cursor]::Position = New-Object Drawing.Point {x},{y}"));
                self.run("[W.M]::mouse_event(1, 1, 0, 0, 0)");
            }
        }
        fn click(&mut self) {
            self.run("[W.M]::mouse_event(2, 0, 0, 0, 0); [W.M]::mouse_event(4, 0, 0, 0, 0)");
        }
        /// Déposée dans `essais/captures`, puis sur la branche d'essai.
        fn photo(&mut self, name: &str) {
            let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("essais").join("captures");
            std::fs::create_dir_all(&out).unwrap();
            self.run(&format!(
                "$b = [System.Windows.Forms.SystemInformation]::VirtualScreen; $i = New-Object Drawing.Bitmap $b.Width, $b.Height; \
                 [Drawing.Graphics]::FromImage($i).CopyFromScreen($b.Location, [Drawing.Point]::Empty, $b.Size); \
                 $i.Save('{}', [Drawing.Imaging.ImageFormat]::Png)",
                out.join(format!("{name}.png")).display()
            ));
        }
    }

    #[cfg(windows)]
    fn lines_of(output: std::process::ChildStdout) -> std::sync::mpsc::Receiver<String> {
        let (tell, lines) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(output).lines().map_while(Result::ok) {
                let _ = tell.send(line);
            }
        });
        lines
    }

    /// Vrai moteur VLC, vrai Windows : lancé par GitHub après `cargo build`.
    #[test]
    #[ignore = "télécharge VLC et ouvre des fenêtres"]
    #[cfg(windows)]
    fn vrai_film_dans_medflix() {
        use std::process::{Command, Stdio};
        let dir = std::env::temp_dir().join("medflix-essai-film");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let progress = crate::vlc::Progress::default();
        assert_eq!(tauri::async_runtime::block_on(crate::vlc::refresh(crate::vlc::SOURCE, &dir, &progress)), Ok(true));
        let engine = crate::vlc::own(&dir).unwrap().1.parent().unwrap().to_path_buf();
        assert!(crate::vlc::has_engine(&engine), "moteur 64 bits");
        crate::libvlc::tests::regulator(&engine, &dir);
        // Fabriqué juste avant par `cargo build`.
        let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join("debug").join("medflix.exe");
        assert!(app.is_file(), "{} absent", app.display());
        let film = dir.join("L'été à [FR] & co.mkv");
        std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("essais").join("film.mkv"), &film).unwrap();
        let nap = |ms| std::thread::sleep(Duration::from_millis(ms));

        let mut robot = Robot::new();
        let request = Request {
            file: film.to_string_lossy().into_owned(),
            title: "L'été, essai".into(),
            engine: engine.clone(),
            options: Vec::new(),
            no_subtitles: false,
            rect: Some([80, 60, 800, 520]),
            fullscreen: true,
            memory: dir.join("lecteur.json"),
            previous: None,
            next: None,
        };
        let begun = Instant::now();
        let mut child = Command::new(&app)
            .arg(format!("{ARG}{}", serde_json::to_string(&request).unwrap()))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let lines = lines_of(child.stdout.take().unwrap());
        let mut input = child.stdin.take().unwrap();
        assert_eq!(lines.recv_timeout(Duration::from_secs(60)).as_deref(), Ok(STARTED));
        println!("::notice::lecteur intégré : film à l'écran en {} ms", begun.elapsed().as_millis());

        // Chaque geste, puis ce que le lecteur en dit.
        let mut report = Vec::new();
        let mut look = |step: &str, good: &dyn Fn(&serde_json::Value) -> bool| {
            writeln!(input, "etat").unwrap();
            let line = lines.recv_timeout(Duration::from_secs(10)).unwrap_or_default();
            let v: serde_json::Value = serde_json::from_str(&line).unwrap_or_default();
            let ok = good(&v);
            report.push(format!(
                "{} {step} (lecture={} temps={} plein={} langue={} sous-titres={} volume={})",
                if ok { "OK" } else { "RATE" }, v["playing"], v["time"], v["fullscreen"], v["audio"], v["subtitles"], v["volume"]
            ));
            v["time"].as_i64().unwrap_or(0)
        };
        nap(1000);
        robot.mouse(512, 300);
        nap(500);
        robot.photo("1-plein-ecran-boutons");
        look("démarre", &|v| v["playing"] == true && v["fullscreen"] == true);
        robot.keys(" ");
        nap(700);
        let paused = look("espace met en pause", &|v| v["playing"] == false);
        nap(1200);
        look("reste en pause", &|v| v["time"] == paused);
        robot.keys(" ");
        nap(500);
        robot.keys("{RIGHT}");
        nap(1200);
        look("flèche avance de 10 s", &|v| v["playing"] == true && v["time"].as_i64().unwrap_or(0) > paused + 10_000);
        robot.keys("r");
        nap(1500);
        look("régulateur allumé, le film continue", &|v| v["calm"] == true && v["playing"] == true && v["time"].as_i64().unwrap_or(0) > paused + 11_000);
        robot.keys("r");
        nap(700);
        look("régulateur éteint", &|v| v["calm"] == false && v["playing"] == true);
        robot.mouse(512, 300);
        robot.click();
        nap(900);
        look("clic sur l'image met en pause", &|v| v["playing"] == false);
        robot.click();
        nap(900);
        look("second clic relance", &|v| v["playing"] == true);
        // Le bouton des langues est le deuxième en partant de la droite.
        robot.mouse(1024 - 28 - 46 - 20, 768 - 22 - 26);
        robot.click();
        nap(600);
        robot.photo("2-plein-ecran-menu");
        robot.keys("{ESC}");
        nap(500);
        look("échap ferme le menu", &|v| v["fullscreen"] == true);
        robot.keys("{ESC}");
        nap(1200);
        look("échap passe en fenêtre", &|v| v["fullscreen"] == false && v["playing"] == true);
        robot.photo("3-fenetre");
        robot.keys("{F11}");
        nap(1200);
        look("F11 remet le plein écran", &|v| v["fullscreen"] == true);
        robot.keys("%{ENTER}");
        nap(1200);
        look("Alt+Entrée repasse en fenêtre", &|v| v["fullscreen"] == false);
        robot.keys("{F11}");
        nap(1200);
        look("F11 une dernière fois", &|v| v["fullscreen"] == true);
        nap(3500);
        robot.photo("4-plein-ecran-sans-boutons");
        robot.mouse(1024 - 28 - 20, 22 + 20);
        nap(300);
        let asked = Instant::now();
        robot.click();
        let status = loop {
            match child.try_wait().unwrap() {
                Some(s) => break s.code(),
                None if asked.elapsed() > Duration::from_secs(10) => {
                    let _ = child.kill();
                    break None;
                }
                None => nap(50),
            }
        };
        report.push(format!("{} croix ferme ({} ms)", if status == Some(0) { "OK" } else { "RATE" }, asked.elapsed().as_millis()));
        println!("::notice::gestes : {}", report.join(" | "));

        // Deux épisodes dont la première piste française est la « forcée ».
        let series = dir.join("Essai");
        std::fs::create_dir_all(&series).unwrap();
        for name in ["Essai S01E01.mkv", "Essai S01E02 La suite.mkv"] {
            std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("essais").join("episode.mkv"), series.join(name)).unwrap();
        }
        // Medflix entier : Alt+Entrée, puis un film, puis un autre, puis une série, puis le retour.
        let mut medflix = Command::new(&app)
            .env("MEDFLIX_ESSAI_MOTEUR", &engine)
            .env("MEDFLIX_ESSAI_FILM", &film)
            .env("MEDFLIX_ESSAI_SERIE", &series)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let lines = lines_of(medflix.stdout.take().unwrap());
        let mut said = lines.recv_timeout(Duration::from_secs(60)).unwrap_or_default();
        robot.photo("5-medflix");
        robot.mouse(8, 760);
        robot.click();
        let limit = Instant::now() + Duration::from_secs(200);
        let mut shown = Vec::new();
        for key in ["{F11}", "%{ENTER}", "{F11}"] {
            robot.keys(key);
            said = format!("{said} | {}", lines.recv_timeout(Duration::from_secs(20)).unwrap_or("RIEN".into()));
        }
        robot.photo("6-medflix-fenetre");
        while let Ok(line) = lines.recv_timeout(limit.saturating_duration_since(Instant::now())) {
            said = format!("{said} | {line}");
            if line.starts_with("essai épisode") {
                nap(1500);
                for _ in 0..3 {
                    robot.keys("{RIGHT}");
                    nap(500);
                }
                nap(4500);
                robot.photo("8-episode-fini");
                robot.keys("{ENTER}");
            } else if line.starts_with("essai à l'écran : Essai S01E0") {
                // E01 (au clavier plus haut), E02, P revient au E01, N repart au E02, puis Échap.
                shown.push(line.contains("S01E02"));
                nap(2500);
                match shown[..] {
                    [_, true] => {
                        robot.mouse(512, 300);
                        nap(400);
                        robot.photo("9-episode-suivant");
                        robot.keys("p");
                    }
                    [_, _, false] => robot.keys("n"),
                    [_, _, _, true] => {
                        robot.photo("10-encore-le-suivant");
                        robot.keys("{ESC}");
                        nap(1200);
                        robot.keys("{ESC}");
                    }
                    _ => {}
                }
            }
        }
        nap(1000);
        if medflix.try_wait().unwrap().is_none() {
            robot.photo("7-bloque");
            let _ = medflix.kill();
            said.push_str(" | BLOQUÉ");
        }
        println!("::notice::enchaînement : {said}");
        assert_eq!(shown, [false, true, false, true], "épisodes vus (vrai : le second)");
        let expected = [
            "essai avant : visible=Some(true) films=0 plein=Some(true)",
            "essai F11 : visible=Some(true) films=0 plein=Some(false)",
            "essai Alt+Entrée : visible=Some(true) films=0 plein=Some(true)",
            "essai F11 encore : visible=Some(true) films=0 plein=Some(false)",
            "essai premier film : true", "essai pendant : visible=Some(false) films=1",
            "essai second film : true", "essai pendant le second : visible=Some(false) films=1",
            "essai après : visible=Some(true) films=0",
            "essai à l'écran : Essai S01E01 [(\"a\", \"1\"), (\"s\", \"1\")]", "essai épisode : Ok(())",
            "essai à l'écran : Essai S01E02 La suite [(\"a\", \"1\"), (\"s\", \"1\")]", "essai série finie : visible=Some(true) films=0", "essai fichier absent : false", "essai fin : visible=Some(true) films=0",
        ];
        let mut problems: Vec<String> = report.into_iter().filter(|r| r.starts_with("RATE")).collect();
        problems.extend(expected.iter().filter(|e| !said.contains(**e)).map(|e| e.to_string()));
        assert!(problems.is_empty(), "{problems:?}");
    }

    #[test]
    fn demande_transmise_telle_quelle() {
        let r = Request {
            file: "D:\\[ FILMS ]\\L'été \"1\" & co.mkv".into(),
            title: "L'été".into(),
            engine: "C:\\VLC".into(),
            options: vec!["--audio-track=1".into()],
            no_subtitles: true,
            rect: Some([-8, 0, 1280, 850]),
            fullscreen: false,
            memory: "C:\\m.json".into(),
            previous: None,
            next: Some("Série S01E02".into()),
        };
        let back: Request = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
        assert_eq!((back.file, back.rect, back.options, back.next), (r.file, r.rect, r.options, r.next));
        let kept = Kept { audio: Some(1), subtitles: Some(-1), fullscreen: Some(false), rect: Some([-8, 0, 800, 500]) };
        let line = format!("{NEXT}{}", serde_json::to_string(&kept).unwrap());
        assert_eq!(line.strip_prefix(NEXT).and_then(|t| serde_json::from_str::<Kept>(t).ok()), Some(kept));
    }
}
