//! Medflix pour Windows : une fenêtre qui affiche le site et ouvre les films dans VLC.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod cloud;
mod downloads;
mod film;
mod find;
mod library;
mod libvlc;
mod menage;
mod names;
mod net;
mod next;
mod onedrive;
mod paths;
mod sound;
mod tracks;
mod stats;
mod vlc;

use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::webview::{PageLoadEvent, WebviewBuilder};
use tauri::window::{Color, ProgressBarState, ProgressBarStatus, WindowBuilder};
use tauri::{
    AppHandle, LogicalPosition, LogicalSize, Manager, State, Url, Webview, WebviewUrl,
    WebviewWindowBuilder, Window, WindowEvent,
};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
use tauri_plugin_opener::OpenerExt;

const SITE: &str = "https://medflix.ranafoutz.workers.dev";
/// Options du moteur WebView2, identiques pour toutes les fenêtres (sinon la seconde
/// ne s'ouvre pas) : celles de Tauri par défaut, plus la lecture automatique avec le
/// son (bande-annonce lancée depuis la télécommande, sans clic sur le PC). Pendant un film la
/// page est cachée : sans les deux dernières, elle s'endort au bout de 5 minutes et la
/// télécommande se coupe.
const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,IntensiveWakeUpThrottling --autoplay-policy=no-user-gesture-required --disable-background-timer-throttling --disable-renderer-backgrounding";
/// Hauteur de la barre de titre noire (cachée en plein écran).
const BAR: f64 = 32.0;

/// Scripts ajoutés au site : démarrage, puis fiche allégée, barre étoilée et suivi du chargement.
fn page_script() -> String {
    format!(
        "if (window.location.origin === {site:?}) window.__medflixPc = {{ name: {pc} }};\n{start}\n;(() => {{\n  if (window.location.origin !== {site:?}) return;\n  const run = () => {{\n{inject}\n;\n{sky}\n;\n{mini}\n  }};\n  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', run, {{ once: true }});\n  else run();\n}})();",
        pc = js_string(&pc_name()),
        start = include_str!("../scripts/start.js"),
        site = SITE,
        inject = include_str!("../scripts/inject.js"),
        sky = include_str!("../scripts/sky.js"),
        mini = include_str!("../scripts/mini.js"),
    )
}

/// Nom Windows du PC (ex. « MT-PC »), montré sur la télécommande du téléphone.
fn pc_name() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .map(|n| n.trim().to_string())
        .ok()
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "PC".to_string())
}

/// Texte JavaScript entre guillemets, caractères spéciaux échappés.
fn js_string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 || c == '<' || c == '>' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// État partagé du logiciel.
#[derive(Default)]
struct Shared {
    busy: AtomicBool,
    players: AtomicUsize,
    was_fullscreen: AtomicBool,
    choosing: Mutex<()>,
    /// Dernière réponse du suivi affiché dans la page.
    report: Mutex<Option<Value>>,
    /// Préparation du lecteur vidéo.
    player: vlc::Progress,
    /// Film en cours dans le lecteur intégré : de quoi lui dire de s'arrêter.
    film: Mutex<Option<std::process::ChildStdin>>,
    /// Dossiers trouvés par la dernière recherche : les seuls que le site peut faire adopter.
    found: Mutex<Vec<String>>,
}

fn window(app: &AppHandle) -> Option<Window> {
    app.get_window("main")
}

/// La page du site, sous la barre de titre.
fn site(app: &AppHandle) -> Option<Webview> {
    app.get_webview("site")
}

/// Place la barre noire et le site ; en plein écran, le site prend tout.
fn layout(app: &AppHandle) {
    let (Some(w), Some(page)) = (window(app), site(app)) else {
        return;
    };
    let (Ok(scale), Ok(size)) = (w.scale_factor(), w.inner_size()) else {
        return;
    };
    let size = size.to_logical::<f64>(scale);
    let full = w.is_fullscreen().unwrap_or(false);
    let top = if full { 0.0 } else { BAR };
    if let Some(bar) = app.get_webview("bar") {
        if full {
            let _ = bar.hide();
        } else {
            let _ = bar.set_position(LogicalPosition::new(0.0, 0.0));
            let _ = bar.set_size(LogicalSize::new(size.width, BAR));
            let _ = bar.show();
        }
    }
    let _ = page.set_position(LogicalPosition::new(0.0, top));
    let _ = page.set_size(LogicalSize::new(size.width, (size.height - top).max(1.0)));
}

fn is_site(url: &Url) -> bool {
    url.origin().ascii_serialization() == SITE
}

// ---------- Réglages : le dossier des films ----------

fn config_file(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_config_dir()
        .ok()
        .map(|d| d.join("reglages.json"))
}

/// Dossier des films : le nôtre, sinon celui de l'ancienne appli (Electron) pour ne rien perdre.
fn read_root(app: &AppHandle) -> Option<String> {
    let mut files: Vec<PathBuf> = config_file(app).into_iter().collect();
    if let Ok(roaming) = std::env::var("APPDATA") {
        for old in ["Medflix", "Med-Flix", "Popcorn", "CocPorn"] {
            files.push(PathBuf::from(&roaming).join(old).join("reglages.json"));
        }
    }
    files.iter().find_map(|f| {
        let text = std::fs::read_to_string(f).ok()?;
        let v: Value = serde_json::from_str(&text).ok()?;
        v.get("root")?.as_str().map(str::to_string)
    })
}

fn write_root(app: &AppHandle, root: &str) {
    if let Some(file) = config_file(app) {
        if let Some(dir) = file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(file, json!({ "root": root }).to_string());
    }
}

// ---------- Fenêtres de dialogue (appelées hors du fil principal) ----------

/// Question à deux boutons ; vrai si le premier est choisi.
fn ask(app: &AppHandle, message: &str, detail: &str, yes: &str, no: &str) -> bool {
    let mut d = app
        .dialog()
        .message(format!("{message}\n\n{detail}"))
        .title("Medflix")
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom(yes.into(), no.into()));
    if let Some(w) = window(app) {
        d = d.parent(&w);
    }
    d.blocking_show()
}

fn warn(app: &AppHandle, message: &str, detail: &str) {
    let text = if detail.is_empty() {
        message.to_string()
    } else {
        format!("{message}\n\n{detail}")
    };
    let mut d = app
        .dialog()
        .message(text)
        .title("Medflix")
        .kind(MessageDialogKind::Warning);
    if let Some(w) = window(app) {
        d = d.parent(&w);
    }
    d.blocking_show();
}

/// Une seule fenêtre de choix à la fois ; le dossier n'est gardé que s'il contient au moins une vidéo.
fn choose_root(app: &AppHandle) -> Option<String> {
    let shared = app.state::<Shared>();
    let Ok(_guard) = shared.choosing.try_lock() else {
        return None;
    };
    let mut start = read_root(app);
    loop {
        let mut picker = app
            .dialog()
            .file()
            .set_title("Choisir le dossier qui contient TOUS tes films");
        if let Some(dir) = start.as_deref().filter(|d| find::is_folder(d)) {
            picker = picker.set_directory(dir);
        }
        if let Some(w) = window(app) {
            picker = picker.set_parent(&w);
        }
        let chosen = picker.blocking_pick_folder()?.into_path().ok()?;
        let root = chosen.to_string_lossy().into_owned();
        let count = find::count_videos(&chosen);
        if count == 0 {
            if ask(
                app,
                "Aucune vidéo dans ce dossier",
                &root,
                "Choisir un autre dossier",
                "Annuler",
            ) {
                start = Some(root);
                continue;
            }
            return None;
        }
        let s = if count > 1 { "s" } else { "" };
        let keep = ask(
            app,
            &format!("{count} vidéo{s} trouvée{s}"),
            &format!("{root}\n\nSous-dossiers compris. Si le nombre paraît trop faible, choisis le dossier du dessus."),
            "Utiliser ce dossier",
            "Choisir un autre",
        );
        if !keep {
            start = Some(root);
            continue;
        }
        write_root(app, &root);
        return Some(root);
    }
}

/// Dossier enregistré et toujours présent, sinon on le redemande.
fn ensure_root(app: &AppHandle) -> Option<String> {
    match read_root(app) {
        Some(root) if find::is_folder(&root) => Some(root),
        Some(root) => {
            if ask(
                app,
                "Ton dossier de films est introuvable",
                &root,
                "Choisir le dossier",
                "Annuler",
            ) {
                choose_root(app)
            } else {
                None
            }
        }
        None => choose_root(app),
    }
}

/// Chemin à lire : celui du site s'il est bon, sinon le même nom de fichier dans le dossier choisi.
fn locate(
    app: &AppHandle,
    root: &str,
    wanted: Option<&str>,
    name: &str,
    retry: bool,
) -> Option<String> {
    // Contrôle AVANT tout accès au fichier.
    if let Some(w) = wanted {
        if paths::is_allowed(root, w) && std::path::Path::new(w).exists() {
            return Some(w.to_string());
        }
    }
    // Le nom seul doit désigner une vidéo ; la recherche ne sort pas du dossier choisi.
    let matches: Vec<String> = if paths::is_allowed_name(root, name) {
        find::find_by_name(root, name)
            .into_iter()
            .filter(|m| paths::is_allowed(root, m))
            .collect()
    } else {
        Vec::new()
    };
    if matches.is_empty() {
        let change = ask(
            app,
            "Film introuvable dans ton dossier",
            &format!(
                "{name}\n\nDossier fouillé, sous-dossiers compris :\n{root}\n\nLe film a peut-être été renommé ou supprimé, ou ce n'est pas le bon dossier."
            ),
            if retry { "Choisir un autre dossier" } else { "OK" },
            "Fermer",
        );
        if !change || !retry {
            return None;
        }
        let other = choose_root(app)?;
        return locate(app, &other, wanted, name, false);
    }
    let best = find::closest(&matches, wanted.unwrap_or(name));
    let chosen = if best.len() == 1 {
        best.into_iter().next()
    } else {
        pick_copy(app, root, best)
    };
    if let Some(file) = &chosen {
        offer_trash(app, root, file, &matches);
    }
    chosen
}

/// Plusieurs exemplaires de même nom : proposer de mettre les autres à la corbeille.
fn offer_trash(app: &AppHandle, root: &str, kept: &str, matches: &[String]) {
    for other in matches.iter().filter(|m| m.as_str() != kept) {
        let size = |p: &str| {
            std::fs::metadata(p)
                .map(|m| m.len() / 1_048_576)
                .unwrap_or(0)
        };
        let remove = ask(
            app,
            "Ce film existe en plusieurs exemplaires",
            &format!(
                "Exemplaire lu ({} Mo) :\n{}\n\nAutre exemplaire ({} Mo) :\n{}\n\nMettre l'autre exemplaire à la corbeille ? Il restera récupérable dans la corbeille de Windows.",
                size(kept),
                paths::relative(root, kept),
                size(other),
                paths::relative(root, other)
            ),
            "Mettre à la corbeille",
            "Garder les deux",
        );
        if remove {
            if let Err(e) = menage::to_trash(root, other) {
                warn(app, "Impossible de mettre ce fichier à la corbeille", &e);
            }
        }
    }
}

fn pick_copy(app: &AppHandle, root: &str, best: Vec<String>) -> Option<String> {
    // Plusieurs exemplaires : on les propose un par un.
    let choices: Vec<String> = best.into_iter().take(5).collect();
    for (i, m) in choices.iter().enumerate() {
        let last = i + 1 == choices.len();
        let read = ask(
            app,
            "Ce film existe en plusieurs exemplaires",
            &format!(
                "Exemplaire {} sur {} :\n{}",
                i + 1,
                choices.len(),
                paths::relative(root, m)
            ),
            "Lire celui-ci",
            if last {
                "Annuler"
            } else {
                "Exemplaire suivant"
            },
        );
        if read {
            return Some(m.clone());
        }
    }
    None
}

// ---------- Fenêtre : s'effacer pendant la lecture ----------

fn set_fullscreen(app: &AppHandle, on: bool) {
    if let Some(w) = window(app) {
        let _ = w.set_fullscreen(on);
    }
    if let Some(page) = site(app) {
        let _ = page.eval(format!("window.__medflixFs = {on};"));
        // La barre du haut a pu garder les touches (clic sur son bouton), puis disparaître.
        let _ = page.set_focus();
    }
    layout(app);
}

/// Medflix s'efface pour que le lecteur passe devant, même depuis le plein écran.
fn step_aside(app: &AppHandle) {
    let Some(w) = window(app) else { return };
    if !w.is_minimized().unwrap_or(false) {
        app.state::<Shared>()
            .was_fullscreen
            .store(w.is_fullscreen().unwrap_or(false), Ordering::Relaxed);
    }
    if w.is_fullscreen().unwrap_or(false) {
        set_fullscreen(app, false);
    }
    let _ = w.minimize();
}

fn come_back(app: &AppHandle) {
    let Some(w) = window(app) else { return };
    let _ = w.unminimize();
    if app.state::<Shared>().was_fullscreen.load(Ordering::Relaxed) {
        set_fullscreen(app, true);
    }
    let _ = w.set_focus();
}

fn in_page(app: &AppHandle, code: &str) {
    if let Some(page) = site(app) {
        let _ = page.eval(format!(
            "window.__medflixMini && window.__medflixMini.{code};"
        ));
    }
}

/// Dossier de notre copie de VLC (retiré par le désinstallateur, voir modele.nsi).
fn player_dir(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_local_data_dir().ok().map(|d| d.join("vlc"))
}

/// Lecteur prêt à servir : celui du PC, sinon notre copie avec ses options.
fn find_vlc(app: &AppHandle) -> Option<(PathBuf, &'static [&'static str])> {
    if let Some(exe) = vlc::system() {
        return Some((exe, &[]));
    }
    let (_, exe) = vlc::own(&player_dir(app)?)?;
    Some((exe, &vlc::OWN_ARGS))
}

/// Télécharge ou met à jour notre copie de VLC, une seule fois à la fois.
fn refresh_player(app: &AppHandle) {
    let progress = &app.state::<Shared>().player;
    let Some(dir) = player_dir(app) else { return };
    if progress.running.swap(true, Ordering::SeqCst) {
        return;
    }
    progress.bytes.store(0, Ordering::Relaxed);
    progress.total.store(0, Ordering::Relaxed);
    // Hors connexion ou site injoignable : nouvel essai au prochain démarrage ou au prochain film.
    if let Err(e) = tauri::async_runtime::block_on(vlc::refresh(vlc::SOURCE, &dir, progress)) {
        eprintln!("VLC : {e}");
    }
    progress.running.store(false, Ordering::SeqCst);
}

/// Au démarrage, si le PC n'a pas VLC : range les restes, puis prend la dernière version.
fn prepare_player(app: AppHandle) {
    std::thread::spawn(move || {
        // Un VLC 32 bits ne suffit pas au lecteur intégré : notre copie le complète.
        if system_engine().is_some() {
            return;
        }
        if let Some(dir) = player_dir(&app) {
            vlc::clean(&dir);
            // Déjà un lecteur : la mise à jour laisse d'abord le site se charger.
            if vlc::own(&dir).is_some() {
                std::thread::sleep(Duration::from_secs(60));
            }
        }
        refresh_player(&app);
    });
}

/// Le lecteur, en attendant sa première préparation si besoin. Err : attente annulée.
fn wait_for_player(app: &AppHandle, file: &str) -> Result<Option<(PathBuf, &'static [&'static str])>, ()> {
    if let Some(player) = find_vlc(app) {
        return Ok(Some(player));
    }
    #[cfg(debug_assertions)]
    if std::env::var_os("MEDFLIX_ESSAI_MOTEUR").is_some() {
        return Ok(None);
    }
    let worker = {
        let app = app.clone();
        std::thread::spawn(move || refresh_player(&app))
    };
    let progress = &app.state::<Shared>().player;
    let mut view = Loading::start(app, file);
    // Le démarrage a pu commencer avant nous : on attend la fin de l'un comme de l'autre.
    while !worker.is_finished() || progress.running.load(Ordering::SeqCst) {
        let bytes = progress.bytes.load(Ordering::Relaxed);
        let percent = (bytes * 100).checked_div(progress.total.load(Ordering::Relaxed));
        if view.tick(percent.filter(|p| *p > 0), "Préparation du lecteur") {
            view.end();
            return Err(());
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    view.end();
    Ok(find_vlc(app))
}

fn open_with_default(app: &AppHandle, file: &str) {
    if let Err(e) = app.opener().open_path(file, None::<&str>) {
        come_back(app);
        warn(app, "Impossible d'ouvrir la vidéo", &e.to_string());
    }
}

// ---------- Suivi d'une attente : page et barre des tâches ----------

/// Suivi affiché pendant qu'un film se prépare (grande vue sur la fiche, ou mini barre).
struct Loading<'a> {
    app: &'a AppHandle,
    /// Nom affiché si la fiche n'est pas ouverte.
    name: String,
    /// Fiche suivie : titre, affiche, bande-annonce.
    target: Value,
}

impl<'a> Loading<'a> {
    fn start(app: &'a AppHandle, file: &str) -> Self {
        *app.state::<Shared>().report.lock().unwrap() = None;
        let name = std::path::Path::new(file)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        Loading { app, name, target: Value::Null }
    }

    /// Affiche l'avancement ; vrai si l'utilisateur vient d'annuler.
    fn tick(&mut self, percent: Option<u64>, label: &str) -> bool {
        let view = json!({ "percent": percent, "label": label });
        if let Some(w) = window(self.app) {
            let _ = w.set_progress_bar(ProgressBarState {
                status: Some(match percent {
                    Some(_) => ProgressBarStatus::Normal,
                    None => ProgressBarStatus::Indeterminate,
                }),
                progress: percent,
            });
        }
        if let Some(page) = site(self.app) {
            let _ = page.eval(format!(
                "window.__medflixBridge && window.__medflixBridge.tick({target}, {view}, {name});",
                target = self.target,
                name = Value::String(self.name.clone())
            ));
        }
        let Some(report) = self.app.state::<Shared>().report.lock().unwrap().take() else {
            return false;
        };
        if let Some(t) = report.get("target").filter(|t| !t.is_null()) {
            self.target = t.clone();
        }
        report.get("cancel").and_then(Value::as_bool) == Some(true)
    }

    /// Retire le suivi et la bande-annonce.
    fn end(&self) {
        if let Some(w) = window(self.app) {
            let _ = w.set_progress_bar(ProgressBarState {
                status: Some(ProgressBarStatus::None),
                progress: None,
            });
        }
        in_page(self.app, "end()");
    }
}

// ---------- Téléchargement OneDrive avec suivi ----------

enum Download {
    Ready,
    Cancelled,
    Failed,
}

fn download_with_progress(app: &AppHandle, file: &str) -> Download {
    let total = std::fs::metadata(file).map(|m| m.len()).unwrap_or(0);
    let done = Arc::new(AtomicU64::new(0));
    let on_disk = Arc::new(AtomicU64::new(0));
    let cancel = Arc::new(AtomicBool::new(false));
    let stop = Arc::new(AtomicBool::new(false));
    cloud::watch_disk_size(file.to_string(), on_disk.clone(), stop.clone());

    let reader = {
        let (file, done, cancel) = (file.to_string(), done.clone(), cancel.clone());
        std::thread::spawn(move || cloud::download(&file, &done, &cancel))
    };

    let started = Instant::now();
    let mut stats = stats::Stats::new(total);
    let mut view = Loading::start(app, file);
    let mut last_disk = 0u64;
    while !reader.is_finished() {
        // Une taille égale au total avant la fin ne prouve rien : on l'ignore.
        let disk = on_disk.load(Ordering::Relaxed);
        if disk < total {
            last_disk = disk;
        }
        let m = stats.update(
            started.elapsed().as_millis() as u64,
            done.load(Ordering::Relaxed).max(last_disk),
        );
        let percent = (m.bytes * 100).checked_div(total).unwrap_or(0);
        let label = match m.remaining {
            Some(s) => format!("Reste env. {}", stats::format_duration(s)),
            None => "Chargement".to_string(),
        };
        if view.tick((m.bytes > 0).then_some(percent), &label) {
            cancel.store(true, Ordering::Relaxed);
            break;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    stop.store(true, Ordering::Relaxed);
    if cancel.load(Ordering::Relaxed) {
        view.end();
        // La lecture est interrompue, puis le film repasse « en ligne uniquement » : OneDrive
        // efface ce qui était déjà arrivé. On attend un peu, au cas où il serait relancé aussitôt.
        let (tell, freed) = std::sync::mpsc::channel();
        let file = file.to_string();
        std::thread::spawn(move || {
            while !reader.is_finished() {
                cloud::interrupt(&reader);
                std::thread::sleep(Duration::from_millis(50));
            }
            let _ = reader.join();
            cloud::free_up(&file);
            let _ = tell.send(());
        });
        let _ = freed.recv_timeout(Duration::from_secs(5));
        return Download::Cancelled;
    }
    let result = reader
        .join()
        .unwrap_or_else(|_| Err(std::io::Error::other("lecture interrompue")));
    view.end();
    match result {
        Ok(true) => Download::Ready,
        Ok(false) => Download::Cancelled,
        Err(e) => {
            warn(
                app,
                "Le téléchargement depuis OneDrive a échoué",
                &format!("Vérifie que OneDrive est démarré et connecté, et qu'il reste de la place sur le disque.\n\n{e}"),
            );
            Download::Failed
        }
    }
}

// ---------- Lecture ----------

fn play(app: &AppHandle, url: &str) {
    let shared = app.state::<Shared>();
    if shared.busy.swap(true, Ordering::SeqCst) {
        // Un chargement est déjà en cours : la mini barre clignote.
        in_page(app, "flash()");
        report_play(
            app,
            Err("Un film est déjà en cours de préparation sur le PC."),
        );
        return;
    }
    let result = play_inner(app, url);
    shared.busy.store(false, Ordering::SeqCst);
    report_play(app, result);
}

/// Dit au site (et donc à la télécommande) si la lecture a démarré.
fn report_play(app: &AppHandle, result: Result<(), &str>) {
    let payload = match result {
        Ok(()) => serde_json::json!({ "ok": true }),
        Err(message) => serde_json::json!({ "ok": false, "message": message }),
    };
    if let Some(page) = site(app) {
        let _ = page.eval(format!(
            "window.__medflixPlayResult && window.__medflixPlayResult({payload});"
        ));
    }
}

/// Langue et sous-titres demandés par le site, ajoutés en fin de lien :
/// « #a=1&s=0 » (rang des pistes), « s=off », « sx=0 » (sous-titre à côté du film),
/// ou par langue quand les pistes sont inconnues : « al=fr&sl=off ».
/// Renvoie le lien sans ce morceau et les choix lus.
fn track_choice(url: &str) -> (&str, Vec<(String, String)>) {
    match url.split_once('#') {
        Some((link, extra)) => (
            link,
            extra
                .split('&')
                .filter_map(|p| p.split_once('='))
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        ),
        None => (url, Vec::new()),
    }
}

/// Options VLC pour ces choix, une fois le fichier trouvé.
fn track_args(file: &str, choice: &[(String, String)]) -> Vec<String> {
    let codes = |lang: &str| match lang {
        "fr" => Some("fr,fre,fra"),
        "en" => Some("en,eng"),
        _ => None,
    };
    let num = |v: &str| v.parse::<usize>().ok().filter(|n| *n < 100);
    let mut args = Vec::new();
    let mut sub_chosen = false;
    for (k, v) in choice {
        match (k.as_str(), v.as_str()) {
            ("a", n) => {
                if let Some(n) = num(n) {
                    args.push(format!("--audio-track={n}"));
                }
            }
            ("s", "off") | ("sl", "off") => {
                args.push("--no-spu".into());
                sub_chosen = true;
            }
            ("s", n) => {
                if let Some(n) = num(n) {
                    args.push(format!("--sub-track={n}"));
                    sub_chosen = true;
                }
            }
            ("sx", n) => {
                let external = tracks::external_subs(file);
                let path = num(n)
                    .and_then(|n| external.get(n))
                    .and_then(|t| t.file.as_ref())
                    .and_then(|name| Some(std::path::Path::new(file).parent()?.join(name)));
                if let Some(path) = path {
                    args.push(format!("--sub-file={}", path.display()));
                    sub_chosen = true;
                }
            }
            ("al", lang) => {
                if let Some(c) = codes(lang) {
                    args.push(format!("--audio-language={c}"));
                }
            }
            ("sl", lang) => {
                if let Some(c) = codes(lang) {
                    args.push(format!("--sub-language={c}"));
                }
            }
            _ => {}
        }
    }
    // Choix précis : les sous-titres trouvés tout seuls à côté du film ne décalent pas les rangs.
    if sub_chosen {
        args.push("--no-sub-autodetect-file".into());
    }
    args
}

/// Dossier du VLC installé sur le PC, si Medflix peut se servir de son moteur.
fn system_engine() -> Option<PathBuf> {
    let dir = vlc::system()?.parent()?.to_path_buf();
    vlc::has_engine(&dir).then_some(dir)
}

fn engine(app: &AppHandle) -> Option<PathBuf> {
    #[cfg(debug_assertions)]
    if let Some(dir) = std::env::var_os("MEDFLIX_ESSAI_MOTEUR") {
        return Some(dir.into());
    }
    system_engine().or_else(|| {
        let (_, exe) = vlc::own(&player_dir(app)?)?;
        let dir = exe.parent()?.to_path_buf();
        vlc::has_engine(&dir).then_some(dir)
    })
}

/// Un épisode voisin de celui qui passe.
struct Episode {
    file: String,
    title: String,
}

/// Les épisodes voisins, et la langue demandée au départ.
#[derive(Default)]
struct Series {
    previous: Option<Episode>,
    next: Option<Episode>,
    asked: tracks::Pairs,
}

/// Plein écran ou non, et place de la fenêtre.
type Place = (bool, Option<[i32; 4]>);

/// Lit le film dans Medflix (voir film.rs). Faux : rien n'est à l'écran, à ouvrir dans VLC.
/// `place` : celle de l'épisode qu'on quitte ; sinon, celle de Medflix.
fn play_inside(app: &AppHandle, file: &str, choice: &[(String, String)], series: Series, place: Option<Place>) -> bool {
    let (Some(engine), Some(w)) = (engine(app), window(app)) else {
        return false;
    };
    let (Ok(exe), Some(memory)) = (std::env::current_exe(), data_file(app, "lecteur.json")) else {
        return false;
    };
    stop_film(app);

    let name = std::path::Path::new(file)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let clean = names::clean_file_name(&name).unwrap_or(name);
    // « --no-spu » interdirait d'activer un sous-titre en cours de film.
    let mut options = track_args(file, choice);
    let no_subtitles = options.iter().any(|o| o == "--no-spu");
    options.retain(|o| o != "--no-spu");
    let (fullscreen, rect) = place.unwrap_or_else(|| {
        let rect = match (w.inner_position(), w.inner_size()) {
            (Ok(at), Ok(size)) => Some([at.x, at.y, size.width as i32, size.height as i32]),
            _ => None,
        };
        (w.is_fullscreen().unwrap_or(true), rect)
    });
    let request = film::Request {
        file: file.to_string(),
        title: clean.rsplit_once('.').map_or(clean.as_str(), |(stem, _)| stem).to_string(),
        engine,
        options,
        no_subtitles,
        rect,
        fullscreen,
        memory,
        previous: series.previous.as_ref().map(|e| e.title.clone()),
        next: series.next.as_ref().map(|e| e.title.clone()),
    };
    let Ok(request) = serde_json::to_string(&request) else {
        return false;
    };
    let Ok(mut child) = Command::new(exe)
        .arg(format!("{}{request}", film::ARG))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
    else {
        return false;
    };
    allow_foreground(child.id());
    let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
        let _ = child.kill();
        return false;
    };
    // Chaque ligne du lecteur, puis la fermeture du canal quand il s'arrête.
    let (tell, lines) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        use std::io::BufRead;
        for line in std::io::BufReader::new(output).lines().map_while(Result::ok) {
            if tell.send(line).is_err() {
                break;
            }
        }
    });
    let started = loop {
        match lines.recv_timeout(Duration::from_secs(50)) {
            Ok(line) if line == film::STARTED => break true,
            Ok(_) => {}
            Err(_) => break false,
        }
    };
    if !started {
        let _ = child.kill();
        let _ = child.wait();
        return false;
    }

    let shared = app.state::<Shared>();
    *shared.film.lock().unwrap() = Some(input);
    shared.players.fetch_add(1, Ordering::SeqCst);
    // Le film est exactement par-dessus : Medflix peut disparaître sans que rien ne clignote.
    let _ = w.hide();
    let app = app.clone();
    let file = file.to_string();
    std::thread::spawn(move || {
        let mut wanted = None;
        while let Ok(line) = lines.recv() {
            if line == film::FINISHED {
                break;
            }
            for next in [true, false] {
                if let Some(kept) = line.strip_prefix(if next { film::NEXT } else { film::PREVIOUS }) {
                    wanted = serde_json::from_str::<film::Kept>(kept).ok().map(|kept| (next, kept));
                }
            }
        }
        let shared = app.state::<Shared>();
        *shared.film.lock().unwrap() = None;
        // Un autre film vient d'être lancé (télécommande) : il passe devant.
        let Series { previous, next, asked } = series;
        let wanted = wanted
            .and_then(|(after, kept)| Some((if after { next } else { previous }?, kept, after)))
            .filter(|_| !shared.busy.swap(true, Ordering::SeqCst));
        if let Some((episode, _, after)) = &wanted {
            // Le suivi couvre la page avant qu'elle ne réapparaisse.
            Loading::start(&app, &episode.file).tick(None, if *after { "Épisode suivant" } else { "Épisode précédent" });
        }
        // De retour sous le film avant qu'il disparaisse (ou tout de suite s'il a planté).
        if let Some(w) = window(&app) {
            let _ = w.show();
        }
        let _ = child.wait();
        shared.players.fetch_sub(1, Ordering::SeqCst);
        if let Some(w) = window(&app) {
            let _ = w.set_focus();
        }
        if let Some(page) = site(&app) {
            let _ = page.set_focus();
        }
        if let Some((episode, kept, _)) = wanted {
            change_episode(&app, &file, kept, &episode.file, &asked);
        }
    });
    true
}

/// Un autre épisode, dans la langue, avec les sous-titres et à la place de celui qu'on quitte.
/// `busy` est déjà pris.
fn change_episode(app: &AppHandle, left: &str, kept: film::Kept, file: &str, asked: &tracks::Pairs) {
    let choice = tracks::by_language(&tracks::read(left), asked, kept.audio, kept.subtitles);
    let series = asked.iter().filter(|(k, _)| k == "ep").cloned();
    let place = kept.fullscreen.map(|full| (full, kept.rect));
    let result = open_file(app, file, &choice.into_iter().chain(series).collect(), place);
    in_page(app, "end()");
    app.state::<Shared>().busy.store(false, Ordering::SeqCst);
    if let Err(message) = result {
        eprintln!("Changement d'épisode : {message}");
    }
}

/// Essais automatiques (jamais dans la version publiée) : enchaîne deux films comme le
/// ferait la télécommande et dit à chaque étape si la fenêtre de Medflix est visible.
#[cfg(debug_assertions)]
fn rehearse(app: AppHandle, film: String) {
    std::thread::spawn(move || {
        let pause = |s| std::thread::sleep(Duration::from_secs(s));
        let show = |step: &str| {
            let players = app.state::<Shared>().players.load(Ordering::SeqCst);
            let visible = window(&app).and_then(|w| w.is_visible().ok());
            let full = window(&app).and_then(|w| w.is_fullscreen().ok());
            println!("essai {step} : visible={visible:?} films={players} plein={full:?}");
        };
        pause(5);
        show("avant");
        // Le robot tape F11 puis Alt+Entrée, une touche après chaque ligne.
        for step in ["F11", "Alt+Entrée", "F11 encore"] {
            pause(4);
            show(step);
        }
        println!("essai premier film : {}", play_inside(&app, &film, &[], Series::default(), None));
        pause(3);
        show("pendant");
        println!("essai second film : {}", play_inside(&app, &film, &[], Series::default(), None));
        pause(3);
        show("pendant le second");
        stop_film(&app);
        pause(1);
        show("après");
        // Le robot va au bout de l'épisode, accepte le suivant, revient, repart, puis ferme.
        if let Ok(folder) = std::env::var("MEDFLIX_ESSAI_SERIE") {
            write_root(&app, &folder);
            let first = std::path::Path::new(&folder).join("Essai S01E01.mkv").to_string_lossy().into_owned();
            let asked: tracks::Pairs = [("al", "en"), ("sl", "fr"), ("ep", "1")].map(|(k, v)| (k.into(), v.into())).into();
            println!("essai épisode : {:?}", open_file(&app, &first, &asked, None));
            let shared = app.state::<Shared>();
            let idle = || shared.players.load(Ordering::SeqCst) == 0 && !shared.busy.load(Ordering::SeqCst);
            let mut quiet = 0;
            for _ in 0..600 {
                quiet = if idle() { quiet + 1 } else { 0 };
                if quiet > 10 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            show("série finie");
        }
        println!("essai fichier absent : {}", play_inside(&app, "Z:\\rien.mkv", &[], Series::default(), None));
        show("fin");
        app.exit(0);
    });
}

/// Un autre film est demandé (télécommande) : celui en cours note où il en est et se ferme.
fn stop_film(app: &AppHandle) {
    use std::io::Write;
    let shared = app.state::<Shared>();
    let Some(mut input) = shared.film.lock().unwrap().take() else {
        return;
    };
    let before = shared.players.load(Ordering::SeqCst);
    let _ = writeln!(input, "{}", film::STOP);
    let _ = input.flush();
    let begun = Instant::now();
    while shared.players.load(Ordering::SeqCst) >= before && begun.elapsed() < Duration::from_secs(6) {
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Windows ne laisse passer devant que les programmes autorisés par celui qui est devant.
fn allow_foreground(process: u32) {
    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(process);
    }
    #[cfg(not(windows))]
    let _ = process;
}

fn play_inner(app: &AppHandle, url: &str) -> Result<(), &'static str> {
    let (url, choice) = track_choice(url);
    let wanted = paths::parse_vlc_url(url);
    let name = match &wanted {
        Some(w) => w.rsplit('\\').next().map(str::to_string),
        None => paths::file_name_from_vlc_url(url),
    };
    let Some(name) = name else {
        warn(app, "Lien de lecture non reconnu", "");
        return Err("Lien de lecture non reconnu par le PC.");
    };
    let Some(root) = ensure_root(app) else {
        return Err("Aucun dossier de films choisi sur le PC.");
    };
    let Some(file) = locate(app, &root, wanted.as_deref(), &name, true) else {
        return Err("Film introuvable sur le PC (ou choix annulé).");
    };
    open_file(app, &file, &choice, None)
}

/// Télécharge si besoin, choisit les pistes et lance la lecture.
fn open_file(app: &AppHandle, file: &str, asked: &tracks::Pairs, place: Option<Place>) -> Result<(), &'static str> {
    if cloud::is_online_only(file) {
        match download_with_progress(app, file) {
            Download::Ready => {}
            Download::Cancelled => return Err("Téléchargement annulé."),
            Download::Failed => return Err("Le téléchargement OneDrive n'a pas abouti."),
        }
    }
    let Ok(player) = wait_for_player(app, file) else {
        return Err("Lecture annulée.");
    };
    // Le fichier est là : ses vraies pistes, plutôt que la première de la bonne langue.
    let choice = tracks::resolve(&tracks::read(file), asked);
    let episode = asked.iter().any(|(k, v)| k == "ep" && v == "1");
    let root = read_root(app);
    let near = |way| {
        let file = next::neighbour(root.as_deref()?, file, episode, way)?;
        Some(Episode { title: next::title(&file), file })
    };
    let series = Series { previous: near(next::Way::Before), next: near(next::Way::After), asked: asked.clone() };
    if play_inside(app, file, &choice, series, place) {
        #[cfg(debug_assertions)]
        println!("essai à l'écran : {} {choice:?}", next::title(file));
        return Ok(());
    }
    step_aside(app);
    // Pas de VLC (hors connexion au premier film, par exemple) : le lecteur de Windows.
    let Some((vlc, own_args)) = player else {
        open_with_default(app, file);
        return Ok(());
    };
    // Instance dédiée : sa fermeture signale la fin de la lecture.
    match Command::new(vlc)
        .args(["--no-one-instance", "--fullscreen", "--play-and-exit"])
        .args(own_args)
        .args(track_args(file, &choice))
        .arg(file)
        .spawn()
    {
        Ok(mut child) => {
            let shared = app.state::<Shared>();
            shared.players.fetch_add(1, Ordering::SeqCst);
            let app = app.clone();
            std::thread::spawn(move || {
                let _ = child.wait();
                if app.state::<Shared>().players.fetch_sub(1, Ordering::SeqCst) == 1 {
                    come_back(&app);
                }
            });
            Ok(())
        }
        Err(_) => {
            open_with_default(app, file);
            Ok(())
        }
    }
}

// ---------- Commandes appelées par le site ----------

#[tauri::command]
fn mini_report(shared: State<Shared>, report: Value) {
    if !report.is_null() {
        *shared.report.lock().unwrap() = Some(report);
    }
}

/// Pistes audio et sous-titres d'un film, sans rien demander ni télécharger.
#[tauri::command]
async fn media_tracks(app: AppHandle, url: String) -> tracks::Info {
    tauri::async_runtime::spawn_blocking(move || {
        let (url, _) = track_choice(&url);
        let Some(root) = read_root(&app) else {
            return tracks::Info::with_status("missing");
        };
        let wanted = paths::parse_vlc_url(url);
        let name = match &wanted {
            Some(w) => w.rsplit('\\').next().map(str::to_string),
            None => paths::file_name_from_vlc_url(url),
        };
        let file = wanted
            .filter(|w| paths::is_allowed(&root, w) && std::path::Path::new(w).exists())
            .or_else(|| {
                let name = name.filter(|n| paths::is_allowed_name(&root, n))?;
                let matches: Vec<String> = find::find_by_name(&root, &name)
                    .into_iter()
                    .filter(|m| paths::is_allowed(&root, m))
                    .collect();
                find::closest(&matches, &name).into_iter().next()
            });
        match file {
            None => tracks::Info::with_status("missing"),
            Some(f) if cloud::is_online_only(&f) => {
                let mut info = tracks::Info::with_status("cloud");
                info.external = tracks::external_subs(&f);
                info
            }
            Some(f) => tracks::read(&f),
        }
    })
    .await
    .unwrap_or_else(|_| tracks::Info::with_status("unknown"))
}

// ---------- Dossier des films trouvé tout seul (fenêtre d'accueil du site) ----------

/// Dossier enregistré, s'il est accessible, et disques présents (le site guette un branchement).
#[derive(serde::Serialize)]
struct LibraryStatus {
    root: Option<String>,
    ok: bool,
    drives: Vec<String>,
}

#[tauri::command]
async fn library_status(app: AppHandle) -> LibraryStatus {
    tauri::async_runtime::spawn_blocking(move || {
        let root = read_root(&app);
        LibraryStatus {
            ok: root.as_deref().is_some_and(find::is_folder),
            root,
            drives: library::drives(),
        }
    })
    .await
    .unwrap_or(LibraryStatus { root: None, ok: true, drives: Vec::new() })
}

/// Cherche les films du catalogue sur ce PC. `films` : « [ FILMS ]/US/x.mkv ».
#[tauri::command]
async fn library_search(app: AppHandle, films: Vec<String>) -> Vec<library::Found> {
    tauri::async_runtime::spawn_blocking(move || {
        let found = library::search(&library::places(), &films);
        *app.state::<Shared>().found.lock().unwrap() = found.iter().map(|f| f.root.clone()).collect();
        found
    })
    .await
    .unwrap_or_default()
}

/// Adopte un dossier proposé par la dernière recherche, et aucun autre.
#[tauri::command]
fn library_use(app: AppHandle, root: String) -> bool {
    let known = app.state::<Shared>().found.lock().unwrap().contains(&root);
    if known {
        write_root(&app, &root);
    }
    known
}

/// Choix à la main, dans la fenêtre de Windows. Vrai si un dossier a été retenu.
#[tauri::command]
async fn library_choose(app: AppHandle) -> bool {
    tauri::async_runtime::spawn_blocking(move || choose_root(&app).is_some())
        .await
        .unwrap_or(false)
}

/// Monte ou baisse le son de l'ordinateur (télécommande).
#[tauri::command]
fn sound(steps: i32) {
    sound::press(steps);
}

#[tauri::command]
fn window_action(app: AppHandle, action: String) {
    let Some(w) = window(&app) else { return };
    match action.as_str() {
        "leave_fullscreen" => set_fullscreen(&app, false),
        "toggle_fullscreen" => set_fullscreen(&app, !w.is_fullscreen().unwrap_or(false)),
        "minimize" => {
            let _ = w.minimize();
        }
        "maximize" => {
            let _ = if w.is_maximized().unwrap_or(false) {
                w.unmaximize()
            } else {
                w.maximize()
            };
        }
        "close" => app.exit(0),
        "menage" => {
            // Le Ménage s'affiche dans le site, en fenêtre modale comme le suivi de
            // téléchargement. À défaut (site pas chargé), fenêtre à part, créée hors
            // du fil principal (sinon blocage possible sous Windows).
            let shown = site(&app)
                .filter(|p| p.url().map(|u| is_site(&u)).unwrap_or(false))
                .map(|p| p.eval("window.dispatchEvent(new Event('medflix:menage'))").is_ok())
                .unwrap_or(false);
            if !shown {
                let app = app.clone();
                std::thread::spawn(move || open_menage(&app));
            }
        }
        "choose_root" => {
            std::thread::spawn(move || {
                choose_root(&app);
            });
        }
        "quit" => app.exit(0),
        _ => {}
    }
}

/// Fenêtre Ménage : noms à nettoyer et doublons.
fn open_menage(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("menage") {
        let _ = w.unminimize();
        let _ = w.set_focus();
        return;
    }
    // Hors du plein écran, pour que la fenêtre Ménage passe devant.
    if window(app)
        .and_then(|w| w.is_fullscreen().ok())
        .unwrap_or(false)
    {
        set_fullscreen(app, false);
    }
    let _ = WebviewWindowBuilder::new(app, "menage", WebviewUrl::App("menage.html".into()))
        .title("Ménage du dossier — Medflix")
        .inner_size(1000.0, 760.0)
        .min_inner_size(640.0, 480.0)
        .background_color(Color(10, 10, 12, 255))
        .additional_browser_args(BROWSER_ARGS)
        .build();
}

#[tauri::command]
async fn menage_scan(app: AppHandle) -> Result<menage::Report, String> {
    let root = read_root(&app)
        .filter(|r| find::is_folder(r))
        .ok_or("Aucun dossier de films choisi (Ctrl+O dans Medflix).")?;
    tauri::async_runtime::spawn_blocking(move || menage::scan(&root))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn menage_rename(
    app: AppHandle,
    items: Vec<menage::RenameItem>,
) -> Result<Vec<menage::RenameResult>, String> {
    let root = read_root(&app).ok_or("Aucun dossier de films choisi.")?;
    let (results, done) = tauri::async_runtime::spawn_blocking(move || {
        let results = menage::rename(&root, &items);
        let done: Vec<menage::Done> = results
            .iter()
            .zip(&items)
            .filter(|(r, _)| r.ok)
            .map(|(_, item)| menage::Done {
                dir: menage::site_dir(&root, &item.path),
                from: std::path::Path::new(&item.path)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                to: item.to.clone(),
            })
            .collect();
        (results, done)
    })
    .await
    .map_err(|e| e.to_string())?;
    if !done.is_empty() {
        let mut pending = read_pending(&app);
        pending.extend(done);
        write_pending(&app, &pending);
        sync_pending(&app);
    }
    Ok(results)
}

// ---------- Renommages : mise à jour de la base du site ----------

fn data_file(app: &AppHandle, name: &str) -> Option<PathBuf> {
    let dir = app.path().app_config_dir().ok()?;
    let _ = std::fs::create_dir_all(&dir);
    Some(dir.join(name))
}

/// Renommages pas encore transmis au site (site fermé, hors connexion…).
fn read_pending(app: &AppHandle) -> Vec<menage::Done> {
    data_file(app, "renommages-a-envoyer.json")
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn write_pending(app: &AppHandle, pending: &[menage::Done]) {
    if let Some(file) = data_file(app, "renommages-a-envoyer.json") {
        let _ = std::fs::write(
            file,
            serde_json::to_string(pending).unwrap_or_else(|_| "[]".into()),
        );
    }
}

/// Demande au site d'appliquer les renommages en attente ; il répond par `renames_synced`.
fn sync_pending(app: &AppHandle) {
    let pending = read_pending(app);
    if pending.is_empty() {
        return;
    }
    let Some(page) = site(app) else { return };
    if !page.url().map(|u| is_site(&u)).unwrap_or(false) {
        return;
    }
    let list = serde_json::to_string(&pending).unwrap_or_else(|_| "[]".into());
    let _ = page.eval(format!(
        "window.medflixDesktop && window.medflixDesktop.applyRenames({list})\
         .then((r) => window.__TAURI_INTERNALS__.invoke('renames_synced', {{ result: r }}))\
         .catch(() => {{}});"
    ));
}

#[tauri::command]
fn renames_synced(app: AppHandle, result: Value) {
    let processed: Vec<menage::Done> = result
        .get("results")
        .and_then(|r| serde_json::from_value(r.clone()).ok())
        .unwrap_or_default();
    let updated = result.get("updated").and_then(Value::as_u64).unwrap_or(0);
    let pending: Vec<menage::Done> = read_pending(&app)
        .into_iter()
        .filter(|p| !processed.contains(p))
        .collect();
    write_pending(&app, &pending);
    if let Some(w) = app.get_webview_window("menage") {
        let _ = w.eval(format!(
            "window.onSynced && window.onSynced({updated}, {});",
            processed.len()
        ));
    }
}

#[tauri::command]
async fn menage_trash(app: AppHandle, path: String) -> Result<(), String> {
    let root = read_root(&app).ok_or("Aucun dossier de films choisi.")?;
    tauri::async_runtime::spawn_blocking(move || menage::to_trash(&root, &path))
        .await
        .map_err(|e| e.to_string())?
}

/// Ménage, onglet « Téléchargements » : vidéos du dossier Téléchargements de Windows.
#[tauri::command]
async fn downloads_scan(app: AppHandle) -> Result<downloads::Report, String> {
    let root = read_root(&app).ok_or("Aucun dossier de films choisi.")?;
    let dir = app
        .path()
        .download_dir()
        .map_err(|_| "Dossier Téléchargements introuvable.".to_string())?
        .to_string_lossy()
        .into_owned();
    tauri::async_runtime::spawn_blocking(move || downloads::scan(&dir, &root))
        .await
        .map_err(|e| e.to_string())
}

/// Range ces vidéos de Téléchargements dans le dossier des films (déplacées, pas copiées).
#[tauri::command]
async fn downloads_move(
    app: AppHandle,
    items: Vec<downloads::MoveItem>,
) -> Result<Vec<downloads::MoveResult>, String> {
    let root = read_root(&app).ok_or("Aucun dossier de films choisi.")?;
    let dir = app
        .path()
        .download_dir()
        .map_err(|_| "Dossier Téléchargements introuvable.".to_string())?
        .to_string_lossy()
        .into_owned();
    tauri::async_runtime::spawn_blocking(move || downloads::move_all(&dir, &root, &items))
        .await
        .map_err(|e| e.to_string())
}

/// Fiche d'un film : met son fichier à la corbeille de Windows (récupérable).
/// `rel` : chemin relatif au dossier des films, comme dans la base du site
/// (« [ FILMS ]/US/Palm Springs.mkv »). Uniquement une vidéo du dossier des films.
#[tauri::command]
async fn trash_video(app: AppHandle, rel: String) -> Result<(), String> {
    let root = read_root(&app).ok_or("Aucun dossier de films choisi.")?;
    tauri::async_runtime::spawn_blocking(move || {
        let rel = rel.replace('/', "\\");
        let rel = rel.trim_start_matches('\\');
        if rel.is_empty() || rel.split('\\').any(|p| p == ".." || p == ".") {
            return Err("Chemin du fichier invalide".to_string());
        }
        let path = std::path::Path::new(&root).join(rel);
        menage::to_trash(&root, &path.to_string_lossy())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn open_external(app: AppHandle, url: String) {
    if url.to_ascii_lowercase().starts_with("https://") {
        let _ = app.opener().open_url(url, None::<&str>);
    }
}

/// Mise à jour automatique : au démarrage, si une version plus récente est
/// publiée sur GitHub, elle s'installe (fenêtre de progression Windows) puis
/// l'appli redémarre. Rien ne se passe pendant la lecture d'un film.
fn check_for_update(app: AppHandle) {
    use tauri_plugin_updater::UpdaterExt;
    tauri::async_runtime::spawn(async move {
        let _ = tauri::async_runtime::spawn_blocking(|| {
            std::thread::sleep(std::time::Duration::from_secs(8))
        })
        .await;
        let Ok(updater) = app.updater() else { return };
        let Ok(Some(update)) = updater.check().await else {
            return;
        };
        let Ok(package) = update.download(|_, _| {}, || {}).await else {
            return;
        };
        // L'installation ferme Medflix et le lecteur : jamais pendant un film.
        let waiting = app.clone();
        let _ = tauri::async_runtime::spawn_blocking(move || {
            let shared = waiting.state::<Shared>();
            while shared.busy.load(Ordering::SeqCst) || shared.players.load(Ordering::SeqCst) > 0 {
                std::thread::sleep(Duration::from_secs(2));
            }
        })
        .await;
        if update.install(package).is_ok() {
            app.restart();
        }
    });
}

fn main() {
    // Appelé par l'installateur, sans ouvrir Medflix.
    if std::env::args().any(|a| a == onedrive::PREPARE) {
        if let Err(e) = onedrive::prepare() {
            eprintln!("OneDrive : {e}");
        }
        return;
    }
    // Lancé par Medflix lui-même pour lire un film (voir film.rs).
    if let Some(request) = film::requested() {
        return film::run(request, BROWSER_ARGS);
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(w) = window(app) {
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(Shared::default())
        .invoke_handler(tauri::generate_handler![
            mini_report,
            media_tracks,
            window_action,
            open_external,
            menage_scan,
            menage_rename,
            menage_trash,
            trash_video,
            downloads_scan,
            downloads_move,
            renames_synced,
            library_status,
            library_search,
            library_use,
            library_choose,
            sound
        ])
        .setup(|app| {
            check_for_update(app.handle().clone());
            prepare_player(app.handle().clone());
            let handle = app.handle().clone();
            let address: Url = SITE.parse().expect("adresse du site");
            // Fenêtre sans cadre Windows : une barre noire (bar.html) au-dessus du site.
            let win = WindowBuilder::new(app, "main")
                .title("Medflix")
                .inner_size(1280.0, 850.0)
                // Sous 768 px le site passe en affichage téléphone, sans le bouton de lecture.
                .min_inner_size(820.0, 600.0)
                .decorations(false)
                .fullscreen(true)
                .background_color(Color(0, 0, 0, 255))
                .build()?;
            let size = win.inner_size()?.to_logical::<f64>(win.scale_factor()?);

            let nav = handle.clone();
            let popup = handle.clone();
            let page = WebviewBuilder::new("site", WebviewUrl::External(address))
                .background_color(Color(0, 0, 0, 255))
                .additional_browser_args(BROWSER_ARGS)
                .initialization_script(page_script())
                .initialization_script_for_all_frames(include_str!("../scripts/frames.js"))
                .on_navigation(move |url| {
                    if url.scheme().eq_ignore_ascii_case("vlc") {
                        // Seule la page de Medflix peut demander une lecture.
                        let from_site = site(&nav)
                            .and_then(|w| w.url().ok())
                            .map(|u| is_site(&u))
                            .unwrap_or(false);
                        if from_site {
                            let (app, link) = (nav.clone(), url.to_string());
                            std::thread::spawn(move || play(&app, &link));
                        }
                        return false;
                    }
                    if is_site(url) || url.scheme() == "about" || url.scheme() == "tauri" {
                        return true;
                    }
                    // Tout le reste s'ouvre dans le navigateur habituel.
                    if url.scheme() == "https" {
                        let _ = nav.opener().open_url(url.as_str(), None::<&str>);
                    }
                    false
                })
                // Liens « nouvel onglet » (souhaits, OneDrive…) : WebView2 les ignorait.
                // On les ouvre dans le navigateur habituel.
                .on_new_window(move |url, _features| {
                    if matches!(url.scheme(), "https" | "http") {
                        let _ = popup.opener().open_url(url.as_str(), None::<&str>);
                    }
                    tauri::webview::NewWindowResponse::Deny
                })
                .on_page_load(|page, payload| {
                    if payload.event() == PageLoadEvent::Finished {
                        let full = page.window().is_fullscreen().unwrap_or(false);
                        let _ = page.eval(format!("window.__medflixFs = {full};"));
                        // Renommages faits pendant que le site n'était pas joignable.
                        let app = page.app_handle().clone();
                        std::thread::spawn(move || {
                            std::thread::sleep(Duration::from_secs(3));
                            sync_pending(&app);
                        });
                    }
                });
            win.add_child(
                WebviewBuilder::new("bar", WebviewUrl::App("bar.html".into()))
                    .background_color(Color(0, 0, 0, 255))
                    .additional_browser_args(BROWSER_ARGS),
                LogicalPosition::new(0.0, 0.0),
                LogicalSize::new(size.width, BAR),
            )?;
            win.add_child(
                page,
                LogicalPosition::new(0.0, 0.0),
                LogicalSize::new(size.width, size.height),
            )?;
            layout(&handle);
            #[cfg(debug_assertions)]
            if let Ok(film) = std::env::var("MEDFLIX_ESSAI_FILM") {
                rehearse(handle.clone(), film);
            }
            let resized = handle.clone();
            win.on_window_event(move |event| {
                if matches!(
                    event,
                    WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. }
                ) {
                    layout(&resized);
                }
            });
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("impossible de démarrer Medflix");
}
