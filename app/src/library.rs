//! Trouve tout seul le dossier des films : sur les disques branchés, dans OneDrive et dans les
//! dossiers de l'utilisateur. Le bon dossier est celui qui contient les films du catalogue, aux
//! mêmes endroits que dans le catalogue ; seuls les noms sont lus, rien n'est ouvert ni téléchargé.

use crate::find;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use unicode_normalization::UnicodeNormalization;

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Found {
    pub root: String,
    /// Films du catalogue présents dans ce dossier.
    pub films: usize,
}

/// Jamais fouillés : Windows, les programmes, la corbeille, les dossiers de développement.
fn skipped(name: &str) -> bool {
    let n = name.to_lowercase();
    n.starts_with('$')
        || n.starts_with('.')
        || matches!(
            n.as_str(),
            "windows" | "program files" | "program files (x86)" | "programdata" | "perflogs" | "recovery"
                | "system volume information" | "appdata" | "node_modules"
        )
}

fn fold(text: &str) -> String {
    text.nfc().collect::<String>().to_lowercase()
}

/// Morceaux d'un chemin, comparables entre eux (accents et majuscules neutralisés).
fn parts(path: &str) -> Vec<String> {
    path.split(['/', '\\']).filter(|p| !p.is_empty()).map(fold).collect()
}

/// `path` sans ses `n` derniers morceaux.
fn above(path: &Path, n: usize) -> Option<PathBuf> {
    path.ancestors().nth(n).map(Path::to_path_buf)
}

/// Plus petit dossier qui contient tous ces fichiers.
fn common(files: &[PathBuf]) -> Option<PathBuf> {
    let mut root = files.first()?.parent()?.to_path_buf();
    for f in files {
        while !f.starts_with(&root) {
            root = root.parent()?.to_path_buf();
        }
    }
    Some(root)
}

/// Cherche les films du catalogue (« [ FILMS ]/US/x.mkv ») dans chaque endroit.
/// Les dossiers trouvés, le plus fourni d'abord.
pub fn search(places: &[PathBuf], films: &[String]) -> Vec<Found> {
    let mut by_name: HashMap<String, Vec<Vec<String>>> = HashMap::new();
    for film in films {
        let p = parts(film);
        if let Some(name) = p.last().cloned() {
            by_name.entry(name).or_default().push(p);
        }
    }
    let mut found: Vec<Found> = Vec::new();
    for place in places {
        // Tous les films reconnus ici, et le dossier que désigne leur place dans le catalogue.
        let mut all: Vec<PathBuf> = Vec::new();
        let mut names: HashSet<String> = HashSet::new();
        let mut votes: HashMap<PathBuf, HashSet<String>> = HashMap::new();
        find::walk_where(place, &|name| !skipped(name), |path, name| {
            let name = fold(name);
            let Some(known) = by_name.get(&name) else { return };
            all.push(path.to_path_buf());
            names.insert(name.clone());
            let here = parts(&path.to_string_lossy());
            for film in known {
                if here.ends_with(film) {
                    if let Some(root) = above(path, film.len()) {
                        votes.entry(root).or_default().insert(name.clone());
                    }
                }
            }
        });
        let best = votes.into_iter().max_by_key(|(root, n)| (n.len(), std::cmp::Reverse(root.clone())));
        let choice = match best {
            // Rangement du catalogue retrouvé pour au moins la moitié des films.
            Some((root, n)) if n.len() * 2 >= names.len() => Some((root, n.len())),
            _ => common(&all).map(|root| (root, names.len())),
        };
        if let Some((root, films)) = choice {
            let root = root.to_string_lossy().into_owned();
            if !found.iter().any(|f| f.root.eq_ignore_ascii_case(&root)) {
                found.push(Found { root, films });
            }
        }
    }
    found.sort_by(|a, b| b.films.cmp(&a.films));
    found
}

/// Lettres des disques présents, clés USB comprises (pas les lecteurs réseau, parfois très lents).
#[cfg(windows)]
pub fn drives() -> Vec<String> {
    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    const REMOVABLE: u32 = 2;
    const FIXED: u32 = 3;
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .map(|i| format!("{}:\\", (b'A' + i) as char))
        .filter(|d| {
            let wide: Vec<u16> = d.encode_utf16().chain([0]).collect();
            matches!(unsafe { GetDriveTypeW(wide.as_ptr()) }, REMOVABLE | FIXED)
        })
        .collect()
}

#[cfg(not(windows))]
pub fn drives() -> Vec<String> {
    Vec::new()
}

/// Où chercher : chaque dossier de l'utilisateur (Vidéos, Bureau, OneDrive…), puis chaque disque.
/// Chaque endroit a son propre budget : un gros dossier n'empêche pas de voir les autres.
pub fn places() -> Vec<PathBuf> {
    let mut list: Vec<PathBuf> = ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"]
        .iter()
        .filter_map(|v| std::env::var_os(v).map(PathBuf::from))
        .collect();
    let profile = std::env::var_os("USERPROFILE").map(PathBuf::from);
    let mut inside = |dir: &Path, also: &dyn Fn(&str) -> bool| {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !skipped(&name) && !also(&name) && e.path().is_dir() {
                list.push(e.path());
            }
        }
    };
    if let Some(p) = &profile {
        inside(p, &|_| false);
    }
    let system = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    let mut whole = Vec::new();
    for d in drives() {
        if d.to_lowercase().starts_with(&system.to_lowercase()) {
            // Disque de Windows : « Users » a déjà été vu, dossier par dossier.
            inside(Path::new(&d), &|n| n.eq_ignore_ascii_case("users"));
        } else {
            whole.push(PathBuf::from(d));
        }
    }
    list.extend(whole);
    let mut seen = HashSet::new();
    list.retain(|p| p.is_dir() && seen.insert(p.to_string_lossy().to_lowercase()));
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disk(name: &str, files: &[&str]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("medflix-lib-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for f in files {
            let p = f.split('/').fold(dir.clone(), |d, s| d.join(s));
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"").unwrap();
        }
        dir
    }

    fn catalogue() -> Vec<String> {
        ["[ FILMS ]/US/Dune.mkv", "[ FILMS ]/EU/Amélie.mkv", "[ DESSINS ANIMÉS ]/Paprika.mkv"]
            .map(String::from)
            .to_vec()
    }

    #[test]
    fn retrouve_le_rangement_du_catalogue() {
        let d = disk("range", &[
            "Mes trucs/VIDEOS/[ FILMS ]/US/DUNE.mkv",
            "Mes trucs/VIDEOS/[ FILMS ]/EU/Ame\u{301}lie.mkv",
            "Mes trucs/VIDEOS/[ DESSINS ANIMÉS ]/Paprika.mkv",
            "Vacances/plage.mp4",
            "Copie/Dune.mkv",
        ]);
        let f = search(&[d.clone()], &catalogue());
        assert_eq!(f, vec![Found { root: d.join("Mes trucs").join("VIDEOS").to_string_lossy().into(), films: 3 }]);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn films_ranges_autrement_puis_rien() {
        let d = disk("vrac", &["Films/a/Dune.mkv", "Films/b/Paprika.mkv", "$RECYCLE.BIN/Amélie.mkv"]);
        let f = search(&[d.clone()], &catalogue());
        assert_eq!(f, vec![Found { root: d.join("Films").to_string_lossy().into(), films: 2 }]);
        std::fs::remove_dir_all(d).unwrap();
        let vide = disk("vide", &["Photos/plage.mp4"]);
        assert_eq!(search(&[vide.clone()], &catalogue()), vec![]);
        std::fs::remove_dir_all(vide).unwrap();
    }

    #[test]
    fn le_plus_fourni_d_abord() {
        let a = disk("a", &["[ FILMS ]/US/Dune.mkv"]);
        let b = disk("b", &["[ FILMS ]/US/Dune.mkv", "[ FILMS ]/EU/Amélie.mkv"]);
        let f = search(&[a.clone(), b.clone(), b.clone()], &catalogue());
        assert_eq!(f.iter().map(|x| x.films).collect::<Vec<_>>(), [2, 1]);
        assert_eq!(f[0].root, b.to_string_lossy());
        std::fs::remove_dir_all(a).unwrap();
        std::fs::remove_dir_all(b).unwrap();
    }
}
