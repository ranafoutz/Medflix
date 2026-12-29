//! Lecteur intégré : `medflix.exe --film=<demande>`.
//!
//! Un processus à part, lancé par Medflix pour chaque film : s'il plante, Medflix reste
//! ouvert et rouvre le film dans VLC. Deux fenêtres superposées : « film », noire, où
//! libvlc dessine l'image, et « commandes », transparente, avec les boutons (film.html).
//!
//! Dialogue avec Medflix, une ligne par message : « lecture » dès que l'image et les
//! boutons sont là, « fin » juste avant de se fermer ; « stop » en entrée arrête le film.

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
pub const STOP: &str = "stop";
/// Le film n'a pas pu démarrer ici : Medflix l'ouvre dans VLC.
const CANNOT_PLAY: i32 = 3;
/// Au-delà, on laisse la main à VLC.
const START_LIMIT: Duration = Duration::from_secs(20);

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
}

// ---------- Mémoire : volume, reprise ----------

#[derive(Default, Serialize, Deserialize)]
struct Memory {
    volume: Option<i32>,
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
    fullscreen: bool,
    resumed: i64,
    audio: i32,
    audio_list: Vec<Choice>,
    subtitles: i32,
    subtitle_list: Vec<Choice>,
}

#[tauri::command(async)]
fn film_state(app: AppHandle, film: State<Arc<Film>>) -> View {
    film.controls.store(true, Ordering::SeqCst);
    let fullscreen = app.get_window("film").and_then(|w| w.is_fullscreen().ok()).unwrap_or(false);
    let p = film.player.get();
    View {
        title: film.request.title.clone(),
        ready: film.started.load(Ordering::SeqCst),
        playing: p.is_some_and(|p| p.state() == Engine::Playing),
        time: p.map_or(0, Player::time),
        length: p.map_or(0, Player::length),
        volume: p.and_then(Player::volume),
        fullscreen,
        resumed: film.resumed.load(Ordering::Relaxed),
        audio: p.map_or(-1, Player::audio),
        audio_list: p.map(Player::audio_list).unwrap_or_default(),
        subtitles: p.map_or(-1, Player::subtitles),
        subtitle_list: p.map(Player::subtitle_list).unwrap_or_default(),
    }
}

#[tauri::command(async)]
fn film_do(app: AppHandle, film: State<Arc<Film>>, action: String, value: Option<f64>) {
    let number = value.unwrap_or(0.0);
    match action.as_str() {
        "close" => return close(&app, &film, 0),
        "fullscreen" => {
            if let Some(w) = app.get_window("film") {
                let on = value.map_or_else(|| !w.is_fullscreen().unwrap_or(false), |v| v > 0.0);
                let _ = w.set_fullscreen(on);
                follow(&app);
            }
            return;
        }
        "minimize" => {
            if let Some(w) = app.get_window("film") {
                let _ = w.minimize();
            }
            return;
        }
        _ => {}
    }
    let Some(p) = film.player.get() else { return };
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
        "audio" => p.set_audio(number as i32),
        "subtitles" => {
            film.subtitles_chosen.store(true, Ordering::Relaxed);
            p.set_subtitles(number as i32);
        }
        _ => {}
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
            // Fini : la prochaine fois, le film repart du début.
            if state == Engine::Ended {
                let mut memory = film.memory.lock().unwrap();
                memory.films.remove(&r.file.to_lowercase());
                memory.write(&r.memory);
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
                .fullscreen(film.request.fullscreen)
                .visible(false)
                .build()?;
            if let Some([x, y, width, height]) = film.request.rect.filter(|_| !film.request.fullscreen) {
                window.set_position(PhysicalPosition::new(x, y))?;
                window.set_size(PhysicalSize::new(width.max(480) as u32, height.max(270) as u32))?;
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
            let _ = controls.set_focus();

            let handle = app.handle().clone();
            window.on_window_event(move |event| match event {
                WindowEvent::Moved(_) | WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => follow(&handle),
                // Retour par la barre des tâches : les touches vont aux boutons.
                WindowEvent::Focused(true) => {
                    if let Some(top) = handle.get_webview_window("commandes") {
                        let _ = top.set_focus();
                    }
                }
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
        let mut m = Memory { volume: Some(70), ..Default::default() };
        m.note("a.mkv", 600_000, 7_200_000, 1);
        m.write(&path);
        let back = Memory::read(&path);
        assert_eq!((back.volume, back.films.get("a.mkv").copied()), (Some(70), Some((600_000, 1))));
        std::fs::write(&path, "{abîmé").unwrap();
        assert!(Memory::read(&path).films.is_empty());
        let _ = std::fs::remove_file(path);
    }

    /// Photo de l'écran, déposée dans `essais/captures` (lue ensuite sur la branche d'essai).
    #[cfg(windows)]
    fn capture(name: &str) {
        let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("essais").join("captures");
        std::fs::create_dir_all(&out).unwrap();
        let script = format!(
            "Add-Type -AssemblyName System.Windows.Forms,System.Drawing; \
             $b = [System.Windows.Forms.SystemInformation]::VirtualScreen; \
             $i = New-Object Drawing.Bitmap $b.Width, $b.Height; \
             $g = [Drawing.Graphics]::FromImage($i); \
             $g.CopyFromScreen($b.Location, [Drawing.Point]::Empty, $b.Size); \
             $i.Save('{}', [Drawing.Imaging.ImageFormat]::Png)",
            out.join(format!("{name}.png")).display()
        );
        let done = std::process::Command::new("powershell").args(["-NoProfile", "-Command", &script]).status();
        println!("capture {name} : {done:?}");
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
        // Fabriqué juste avant par `cargo build`.
        let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join("debug").join("medflix.exe");
        assert!(app.is_file(), "{} absent", app.display());
        let film = dir.join("L'été à [FR] & co.mkv");
        std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("essais").join("film.mkv"), &film).unwrap();

        let mut problems = Vec::new();
        for (name, fullscreen, rect) in [("plein-ecran", true, None), ("fenetre", false, Some([80, 60, 800, 520]))] {
            let request = Request {
                file: film.to_string_lossy().into_owned(),
                title: "L'été, essai".into(),
                engine: engine.clone(),
                options: Vec::new(),
                no_subtitles: false,
                rect,
                fullscreen,
                memory: dir.join("lecteur.json"),
            };
            let begun = Instant::now();
            let mut child = Command::new(&app)
                .arg(format!("{ARG}{}", serde_json::to_string(&request).unwrap()))
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let (tell, lines) = std::sync::mpsc::channel();
            let output = child.stdout.take().unwrap();
            std::thread::spawn(move || {
                for line in std::io::BufReader::new(output).lines().map_while(Result::ok) {
                    let _ = tell.send(line);
                }
            });
            let first = lines.recv_timeout(Duration::from_secs(40));
            let started = begun.elapsed().as_millis();
            std::thread::sleep(Duration::from_millis(1500));
            capture(&format!("{name}-boutons"));
            std::thread::sleep(Duration::from_secs(5));
            capture(&format!("{name}-image"));
            let _ = writeln!(child.stdin.take().unwrap(), "{STOP}");
            let asked = Instant::now();
            let status = loop {
                match child.try_wait().unwrap() {
                    Some(s) => break s.code(),
                    None if asked.elapsed() > Duration::from_secs(10) => {
                        let _ = child.kill();
                        break None;
                    }
                    None => std::thread::sleep(Duration::from_millis(50)),
                }
            };
            println!("::notice::lecteur intégré, {name} : {first:?} en {started} ms, arrêt en {} ms, code {status:?}", asked.elapsed().as_millis());
            if first.as_deref() != Ok(STARTED) || status != Some(0) {
                problems.push(name);
            }
        }

        // Medflix entier : ouvre un film, puis un autre, puis revient.
        let output = Command::new(&app)
            .env("MEDFLIX_ESSAI_MOTEUR", &engine)
            .env("MEDFLIX_ESSAI_FILM", &film)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&output.stdout).replace('\n', " | ").replace('\r', "");
        println!("::notice::enchaînement : {said}");
        let expected = [
            "essai premier film : true", "essai pendant : visible=Some(false) films=1",
            "essai second film : true", "essai pendant le second : visible=Some(false) films=1",
            "essai après : visible=Some(true) films=0", "essai fichier absent : false", "essai fin : visible=Some(true) films=0",
        ];
        problems.extend(expected.into_iter().filter(|e| !said.contains(e)));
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
        };
        let back: Request = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
        assert_eq!((back.file, back.rect, back.options), (r.file, r.rect, r.options));
    }
}
