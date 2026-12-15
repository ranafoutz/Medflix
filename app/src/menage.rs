//! Ménage du dossier des films : noms à nettoyer et doublons.
//! Tout chemin reçu de la fenêtre Ménage est revérifié ; rien ne sort du dossier choisi.

use crate::{find, names, paths};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;

#[derive(Serialize)]
pub struct Rename {
    pub path: String,
    pub folder: String,
    pub from: String,
    pub to: String,
}

#[derive(Serialize, Clone)]
pub struct Copy {
    pub path: String,
    pub rel: String,
    pub size: u64,
}

#[derive(Serialize)]
pub struct Report {
    pub root: String,
    pub total: usize,
    pub renames: Vec<Rename>,
    pub duplicates: Vec<Vec<Copy>>,
}

#[derive(Deserialize)]
pub struct RenameItem {
    pub path: String,
    pub to: String,
}

#[derive(Serialize)]
pub struct RenameResult {
    pub path: String,
    pub ok: bool,
    pub error: Option<String>,
}

/// Lien « ancien nom → nouveau nom » transmis à la base du site.
/// `dir` : dossier relatif au dossier des films, séparé par « / » et terminé par « / » (vide à la racine).
#[derive(Serialize, Deserialize, Clone, PartialEq)]
pub struct Done {
    pub dir: String,
    pub from: String,
    pub to: String,
}

/// Dossier relatif d'un fichier, au format de la base du site.
pub fn site_dir(root: &str, path: &str) -> String {
    let folder = folder_of(root, path).replace('\\', "/");
    if folder.is_empty() {
        folder
    } else {
        format!("{folder}/")
    }
}

fn folder_of(root: &str, path: &str) -> String {
    let rel = paths::relative(root, path);
    match rel.rsplit_once(['\\', '/']) {
        Some((dir, _)) => dir.to_string(),
        None => String::new(),
    }
}

pub fn scan(root: &str) -> Report {
    let videos = find::list_videos(root);
    let mut renames = Vec::new();
    // Deux propositions ne doivent pas viser le même nom dans le même dossier.
    let mut taken: HashSet<String> = videos.iter().map(|(p, _, _)| p.to_lowercase()).collect();
    for (path, name, _) in &videos {
        let Some(to) = names::clean_file_name(name) else {
            continue;
        };
        let parent = Path::new(path)
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let target = format!("{parent}\\{to}").to_lowercase();
        let case_only = to.to_lowercase() == name.to_lowercase();
        if !case_only && !taken.insert(target) {
            continue;
        }
        renames.push(Rename {
            path: path.clone(),
            folder: folder_of(root, path),
            from: name.clone(),
            to,
        });
    }
    renames.sort_by(|a, b| {
        (a.folder.to_lowercase(), a.from.to_lowercase())
            .cmp(&(b.folder.to_lowercase(), b.from.to_lowercase()))
    });

    // Doublons, tous dossiers confondus : même titre (accents, ponctuation et
    // mots techniques ignorés). Une copie sans année rejoint celles qui en ont une,
    // sauf si plusieurs années existent (remakes : là, seules les mêmes années).
    let mut by_title: BTreeMap<String, Vec<(Option<u32>, Copy)>> = BTreeMap::new();
    for (path, name, size) in &videos {
        let (title, year) = names::dup_key(name);
        if title.is_empty() {
            continue;
        }
        by_title.entry(title).or_default().push((
            year,
            Copy {
                path: path.clone(),
                rel: paths::relative(root, path),
                size: *size,
            },
        ));
    }
    let mut duplicates: Vec<Vec<Copy>> = Vec::new();
    for items in by_title.into_values() {
        let years: BTreeSet<u32> = items.iter().filter_map(|(y, _)| *y).collect();
        if years.len() <= 1 {
            if items.len() > 1 {
                duplicates.push(items.into_iter().map(|(_, c)| c).collect());
            }
            continue;
        }
        for y in years {
            let same: Vec<Copy> = items
                .iter()
                .filter(|(iy, _)| *iy == Some(y))
                .map(|(_, c)| c.clone())
                .collect();
            if same.len() > 1 {
                duplicates.push(same);
            }
        }
    }
    Report {
        root: root.to_string(),
        total: videos.len(),
        renames,
        duplicates,
    }
}

fn rename_one(root: &str, item: &RenameItem) -> Result<(), String> {
    if !paths::is_allowed(root, &item.path) {
        return Err("Fichier hors du dossier des films".into());
    }
    let from = Path::new(&item.path);
    let old_name = from
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = |n: &str| {
        n.rsplit_once('.')
            .map(|(_, e)| e.to_lowercase())
            .unwrap_or_default()
    };
    if item.to.trim().is_empty() || item.to.chars().any(|c| "\\/:*?\"<>|\0".contains(c)) {
        return Err("Nom invalide".into());
    }
    if ext(&old_name) != ext(&item.to) || item.to.ends_with(['.', ' ']) {
        return Err("L'extension doit rester la même".into());
    }
    let target = from.with_file_name(&item.to);
    let target_str = target.to_string_lossy().into_owned();
    if !paths::is_allowed(root, &target_str) {
        return Err("Nom refusé".into());
    }
    let case_only = item.to.to_lowercase() == old_name.to_lowercase();
    if target.exists() && !case_only {
        return Err("Un fichier porte déjà ce nom".into());
    }
    if !from.exists() {
        return Err("Fichier introuvable (déjà renommé ou déplacé ?)".into());
    }
    std::fs::rename(from, &target).map_err(|e| e.to_string())
}

pub fn rename(root: &str, items: &[RenameItem]) -> Vec<RenameResult> {
    items
        .iter()
        .map(|item| match rename_one(root, item) {
            Ok(()) => RenameResult {
                path: item.path.clone(),
                ok: true,
                error: None,
            },
            Err(e) => RenameResult {
                path: item.path.clone(),
                ok: false,
                error: Some(e),
            },
        })
        .collect()
}

/// Met un exemplaire à la corbeille (récupérable), jamais d'effacement définitif.
pub fn to_trash(root: &str, path: &str) -> Result<(), String> {
    if !paths::is_allowed(root, path) {
        return Err("Fichier hors du dossier des films".into());
    }
    if !Path::new(path).exists() {
        return Err("Fichier introuvable".into());
    }
    trash::delete(path).map_err(|e| e.to_string())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn menage_complet() {
        let dir = std::env::temp_dir().join(format!("medflix-menage-{}", std::process::id()));
        let sub = dir.join("Films");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("The.Matrix.1999.1080p.BluRay.x264-GRP.mkv"), b"a").unwrap();
        std::fs::write(dir.join("The Matrix (1999).mp4"), b"bb").unwrap();
        let root = dir.to_string_lossy().into_owned();

        let report = scan(&root);
        assert_eq!(report.total, 2);
        assert_eq!(report.duplicates.len(), 1);
        let item = report
            .renames
            .iter()
            .find(|r| r.from.starts_with("The.Matrix"))
            .unwrap();
        assert_eq!(item.to, "The Matrix (1999).mkv");

        let results = rename(
            &root,
            &[RenameItem {
                path: item.path.clone(),
                to: item.to.clone(),
            }],
        );
        assert!(results[0].ok, "{:?}", results[0].error);
        assert!(sub.join("The Matrix (1999).mkv").exists());

        // Refus : extension changée, sortie du dossier, fichier hors dossier.
        let moved = sub
            .join("The Matrix (1999).mkv")
            .to_string_lossy()
            .into_owned();
        assert!(
            !rename(
                &root,
                &[RenameItem {
                    path: moved.clone(),
                    to: "x.exe".into()
                }]
            )[0]
            .ok
        );
        assert!(
            !rename(
                &root,
                &[RenameItem {
                    path: moved.clone(),
                    to: "..\\x.mkv".into()
                }]
            )[0]
            .ok
        );
        assert!(to_trash(&root, "C:\\Windows\\notepad.exe").is_err());

        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(test)]
mod dossier {
    #[test]
    fn dossier_au_format_du_site() {
        let root = "C:\\Films";
        assert_eq!(
            super::site_dir(root, "C:\\Films\\[ SERIES ]\\Silo\\a.mkv"),
            "[ SERIES ]/Silo/"
        );
        assert_eq!(super::site_dir(root, "C:\\Films\\a.mkv"), "");
    }
}
