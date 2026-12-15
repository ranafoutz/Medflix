//! Ranger les téléchargements : les vidéos du dossier Téléchargements de Windows
//! sont déplacées dans le dossier des films (Films, Séries, Dessins animés…), où
//! le scan du site les trouve ensuite. Rien n'est supprimé.

use crate::{find, names, paths};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use unicode_normalization::UnicodeNormalization;

/// Sous-dossier du dossier des films où ranger une vidéo.
#[derive(Serialize)]
pub struct Target {
    pub name: String,
    /// « films », « series », « animation » ou « other ».
    pub kind: String,
}

#[derive(Serialize)]
pub struct Video {
    pub path: String,
    pub name: String,
    /// Dossier dans Téléchargements (vide : à la racine), pour l'affichage.
    pub folder: String,
    pub size: u64,
    /// Série reconnue (épisode) : rangée dans un dossier à son nom.
    pub series: Option<String>,
    /// Dossier proposé (nom d'un sous-dossier du dossier des films, ou vide).
    pub target: String,
}

#[derive(Serialize)]
pub struct Report {
    pub dir: String,
    pub targets: Vec<Target>,
    pub videos: Vec<Video>,
}

#[derive(Deserialize)]
pub struct MoveItem {
    pub path: String,
    pub target: String,
}

#[derive(Serialize)]
pub struct MoveResult {
    pub path: String,
    pub ok: bool,
    pub error: Option<String>,
    /// Dossier d'arrivée, relatif au dossier des films (« [ SERIES ]/Pluribus »).
    pub dest: Option<String>,
}

/// minuscules, sans accents ni ponctuation : « [ DESSINS ANIMÉS ] » → « dessins animes ».
fn fold(s: &str) -> String {
    let lower: String = s
        .nfd()
        .filter(|c| !unicode_normalization::char::is_combining_mark(*c))
        .collect::<String>()
        .to_lowercase();
    lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn kind_of(folder: &str) -> &'static str {
    let f = fold(folder);
    if f.contains("anim") || f.contains("dessin") {
        "animation"
    } else if f.contains("serie") {
        "series"
    } else if f.contains("film") {
        "films"
    } else {
        "other"
    }
}

/// Sous-dossiers du dossier des films, Films / Séries / Dessins animés d'abord.
pub fn targets(root: &str) -> Vec<Target> {
    let mut list: Vec<Target> = std::fs::read_dir(root)
        .map(|entries| {
            entries
                .flatten()
                .filter(|e| e.path().is_dir())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| !n.starts_with('.'))
                .map(|name| Target { kind: kind_of(&name).to_string(), name })
                .collect()
        })
        .unwrap_or_default();
    let rank = |k: &str| ["films", "series", "animation", "other"].iter().position(|x| *x == k).unwrap_or(9);
    list.sort_by(|a, b| (rank(&a.kind), fold(&a.name)).cmp(&(rank(&b.kind), fold(&b.name))));
    list
}

/// Extrait de film (« sample ») : on ne le propose pas.
fn is_sample(name: &str, size: u64) -> bool {
    fold(name).split(' ').any(|w| w == "sample") && size < 500 * 1024 * 1024
}

pub fn scan(downloads: &str, root: &str) -> Report {
    let targets = targets(root);
    let first = |kind: &str| targets.iter().find(|t| t.kind == kind).map(|t| t.name.clone());
    let mut videos: Vec<Video> = find::list_videos(downloads)
        .into_iter()
        .filter(|(_, name, size)| !is_sample(name, *size))
        .map(|(path, name, size)| {
            let series = names::series_of(&name);
            let target = if series.is_some() { first("series") } else { first("films") }.unwrap_or_default();
            let folder = Path::new(&paths::relative(downloads, &path))
                .parent()
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            Video { path, name, folder, size, series, target }
        })
        .collect();
    videos.sort_by(|a, b| fold(&a.name).cmp(&fold(&b.name)));
    Report { dir: downloads.to_string(), targets, videos }
}

/// Nom de dossier possible sous Windows.
fn safe_folder(name: &str) -> String {
    let s: String = name.chars().map(|c| if "\\/:*?\"<>|".contains(c) { ' ' } else { c }).collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ").trim_end_matches(['.', ' ']).to_string()
}

/// Déplace un fichier ; d'un disque à l'autre, copie puis efface l'original.
fn move_file(from: &Path, to: &Path) -> std::io::Result<()> {
    match std::fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(_) => {
            std::fs::copy(from, to)?;
            std::fs::remove_file(from)
        }
    }
}

/// Sous-titres posés à côté de la vidéo avec le même début de nom : ils la suivent.
fn sibling_subs(video: &Path) -> Vec<PathBuf> {
    let (Some(dir), Some(stem)) = (video.parent(), video.file_stem().map(|s| s.to_string_lossy().to_lowercase())) else {
        return Vec::new();
    };
    std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    let name = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
                    let sub = ["srt", "ass", "ssa", "sub", "idx", "vtt"]
                        .iter()
                        .any(|ext| name.ends_with(&format!(".{ext}")));
                    sub && name.starts_with(&stem)
                })
                .collect()
        })
        .unwrap_or_default()
}

fn move_one(downloads: &Path, root: &Path, item: &MoveItem) -> Result<String, String> {
    let src = Path::new(&item.path)
        .canonicalize()
        .map_err(|_| "Fichier introuvable".to_string())?;
    let name = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if !src.starts_with(downloads) || !paths::is_video(&name) {
        return Err("Seules les vidéos du dossier Téléchargements peuvent être rangées".into());
    }
    // Dossier d'arrivée : le dossier des films ou l'un de ses sous-dossiers directs.
    let target = item.target.trim();
    if target.contains(['\\', '/']) || target == ".." || target == "." {
        return Err("Dossier d'arrivée invalide".into());
    }
    let mut dest_dir = if target.is_empty() { root.to_path_buf() } else { root.join(target) };
    if !dest_dir.is_dir() {
        return Err(format!("Dossier « {target} » introuvable"));
    }
    let mut dest_rel = target.to_string();
    // Épisode : dans le dossier de sa série (existant ou créé).
    if let Some(series) = names::series_of(&name) {
        let wanted = fold(&series);
        let existing = std::fs::read_dir(&dest_dir).ok().and_then(|entries| {
            entries
                .flatten()
                .find(|e| e.path().is_dir() && fold(&e.file_name().to_string_lossy()) == wanted)
                .map(|e| e.file_name().to_string_lossy().into_owned())
        });
        let folder = existing.unwrap_or_else(|| safe_folder(&series));
        if !folder.is_empty() {
            dest_dir = dest_dir.join(&folder);
            std::fs::create_dir_all(&dest_dir).map_err(|e| e.to_string())?;
            dest_rel = if dest_rel.is_empty() { folder } else { format!("{dest_rel}/{folder}") };
        }
    }
    let dest = dest_dir.join(&name);
    if dest.exists() {
        return Err("Un fichier porte déjà ce nom à l'arrivée".into());
    }
    let subs = sibling_subs(&src);
    move_file(&src, &dest).map_err(|e| e.to_string())?;
    for sub in subs {
        if let Some(n) = sub.file_name() {
            let to = dest_dir.join(n);
            if !to.exists() {
                let _ = move_file(&sub, &to);
            }
        }
    }
    Ok(dest_rel)
}

pub fn move_all(downloads: &str, root: &str, items: &[MoveItem]) -> Vec<MoveResult> {
    let (Ok(downloads), Ok(root)) = (Path::new(downloads).canonicalize(), Path::new(root).canonicalize()) else {
        return items
            .iter()
            .map(|i| MoveResult { path: i.path.clone(), ok: false, error: Some("Dossier introuvable".into()), dest: None })
            .collect();
    };
    items
        .iter()
        .map(|item| match move_one(&downloads, &root, item) {
            Ok(dest) => MoveResult { path: item.path.clone(), ok: true, error: None, dest: Some(dest) },
            Err(e) => MoveResult { path: item.path.clone(), ok: false, error: Some(e), dest: None },
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rangement() {
        let base = std::env::temp_dir().join(format!("medflix-dl-{}", std::process::id()));
        let dl = base.join("Downloads");
        let root = base.join("Films");
        std::fs::create_dir_all(dl.join("Pluribus.S01E05.1080p")).unwrap();
        std::fs::create_dir_all(root.join("[ FILMS ]")).unwrap();
        std::fs::create_dir_all(root.join("[ SERIES ]").join("pluribus")).unwrap();
        std::fs::create_dir_all(root.join("[ DESSINS ANIMÉS ]")).unwrap();
        std::fs::write(dl.join("Sinners.2025.1080p.mkv"), b"v").unwrap();
        std::fs::write(dl.join("Sinners.2025.1080p.fr.srt"), b"s").unwrap();
        std::fs::write(dl.join("Pluribus.S01E05.1080p").join("Pluribus.S01E05.1080p.mkv"), b"e").unwrap();
        std::fs::write(dl.join("Pluribus.S01E05.1080p").join("sample.mkv"), b"x").unwrap();
        let (dl_s, root_s) = (dl.to_string_lossy().into_owned(), root.to_string_lossy().into_owned());

        let report = scan(&dl_s, &root_s);
        assert_eq!(report.targets.iter().map(|t| t.kind.as_str()).collect::<Vec<_>>(), ["films", "series", "animation"]);
        assert_eq!(report.videos.len(), 2, "l'extrait « sample » n'est pas proposé");
        let film = report.videos.iter().find(|v| v.name.starts_with("Sinners")).unwrap();
        assert_eq!(film.target, "[ FILMS ]");
        let ep = report.videos.iter().find(|v| v.name.starts_with("Pluribus")).unwrap();
        assert_eq!((ep.target.as_str(), ep.series.as_deref()), ("[ SERIES ]", Some("Pluribus")));

        let items: Vec<MoveItem> = report
            .videos
            .iter()
            .map(|v| MoveItem { path: v.path.clone(), target: v.target.clone() })
            .collect();
        let done = move_all(&dl_s, &root_s, &items);
        assert!(done.iter().all(|r| r.ok), "{:?}", done.iter().map(|r| &r.error).collect::<Vec<_>>());
        assert!(root.join("[ FILMS ]").join("Sinners.2025.1080p.mkv").exists());
        assert!(root.join("[ FILMS ]").join("Sinners.2025.1080p.fr.srt").exists(), "les sous-titres suivent");
        assert!(root.join("[ SERIES ]").join("pluribus").join("Pluribus.S01E05.1080p.mkv").exists(), "dossier de série existant réutilisé");

        // Hors Téléchargements, ou dossier d'arrivée bricolé : refusé.
        std::fs::write(base.join("autre.mkv"), b"z").unwrap();
        let refused = move_all(&dl_s, &root_s, &[
            MoveItem { path: base.join("autre.mkv").to_string_lossy().into_owned(), target: "[ FILMS ]".into() },
        ]);
        assert!(!refused[0].ok);
        std::fs::write(dl.join("x.mkv"), b"z").unwrap();
        let refused = move_all(&dl_s, &root_s, &[
            MoveItem { path: dl.join("x.mkv").to_string_lossy().into_owned(), target: "../..".into() },
        ]);
        assert!(!refused[0].ok);
        let _ = std::fs::remove_dir_all(&base);
    }
}
