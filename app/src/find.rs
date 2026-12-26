//! Retrouve un film par son nom exact quand le chemin donné par le site est faux.
//! Seuls les noms sont lus : aucun fichier n'est ouvert ni téléchargé.

use crate::paths::is_video;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use unicode_normalization::UnicodeNormalization;

fn same(name: &str) -> String {
    name.nfc().collect::<String>().to_lowercase()
}

/// Parcourt `root` et ses sous-dossiers ; appelle `on_file` pour chaque fichier.
fn walk(root: &Path, on_file: impl FnMut(&Path, &str)) {
    walk_where(root, &|_| true, on_file);
}

/// Pareil, en n'entrant que dans les dossiers dont le nom convient à `enter`.
pub fn walk_where(root: &Path, enter: &dyn Fn(&str) -> bool, mut on_file: impl FnMut(&Path, &str)) {
    const MAX_DEPTH: usize = 12;
    const MAX_DIRS: usize = 20_000;
    let mut queue = VecDeque::from([(root.to_path_buf(), 0usize)]);
    let mut seen = 0;
    while let Some((dir, depth)) = queue.pop_front() {
        seen += 1;
        if seen > MAX_DIRS {
            break;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        }; // dossier illisible : on continue ailleurs
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            // Sous Windows, certains dossiers « cloud » peuvent être vus comme des liens.
            let is_dir = match entry.file_type() {
                Ok(t) if t.is_dir() => true,
                Ok(t) if t.is_file() => false,
                _ => std::fs::metadata(&path)
                    .map(|m| m.is_dir())
                    .unwrap_or(false),
            };
            if !is_dir {
                on_file(&path, &name);
            } else if depth < MAX_DEPTH && enter(&name) {
                queue.push_back((path, depth + 1));
            }
        }
    }
}

/// Tous les fichiers portant ce nom sous `root`.
pub fn find_by_name(root: &str, name: &str) -> Vec<String> {
    let wanted = same(name);
    let mut found = Vec::new();
    walk(Path::new(root), |path, entry| {
        if same(entry) == wanted {
            found.push(path.to_string_lossy().into_owned());
        }
    });
    found
}

/// Toutes les vidéos du dossier : (chemin, nom, taille).
pub fn list_videos(root: &str) -> Vec<(String, String, u64)> {
    let mut found = Vec::new();
    walk(Path::new(root), |path, name| {
        if is_video(name) {
            let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
            found.push((path.to_string_lossy().into_owned(), name.to_string(), size));
        }
    });
    found
}

pub fn count_videos(root: &Path) -> usize {
    let mut count = 0;
    walk(root, |_, name| {
        if is_video(name) {
            count += 1;
        }
    });
    count
}

/// Parmi plusieurs copies, garde celles dont les derniers dossiers ressemblent le plus au chemin demandé.
pub fn closest(matches: &[String], wanted: &str) -> Vec<String> {
    let parts = |p: &str| -> Vec<String> {
        p.split(['\\', '/'])
            .filter(|s| !s.is_empty())
            .map(same)
            .rev()
            .collect()
    };
    let target = parts(wanted);
    let score = |m: &str| {
        let p = parts(m);
        p.iter().zip(&target).take_while(|(a, b)| a == b).count()
    };
    let best = matches.iter().map(|m| score(m)).max().unwrap_or(0);
    matches
        .iter()
        .filter(|m| score(m) == best)
        .cloned()
        .collect()
}

pub fn is_folder(dir: &str) -> bool {
    PathBuf::from(dir).is_dir()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copie_la_plus_proche() {
        let matches = vec![
            "C:\\F\\Vieux\\a.mkv".to_string(),
            "C:\\F\\Films\\a.mkv".to_string(),
        ];
        assert_eq!(
            closest(&matches, "D:\\X\\Films\\a.mkv"),
            vec!["C:\\F\\Films\\a.mkv".to_string()]
        );
        assert_eq!(closest(&matches, "a.mkv").len(), 2);
    }

    #[test]
    fn recherche_par_nom_et_comptage() {
        let dir = std::env::temp_dir().join(format!("medflix-test-{}", std::process::id()));
        let sub = dir.join("Séries").join("S1");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("Amélie.MKV"), b"").unwrap();
        std::fs::write(dir.join("notes.txt"), b"").unwrap();
        let root = dir.to_string_lossy().into_owned();
        // Même nom écrit autrement (accent décomposé, minuscules).
        assert_eq!(find_by_name(&root, "ame\u{301}lie.mkv").len(), 1);
        assert_eq!(count_videos(&dir), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
