//! L'épisode qui suit celui qu'on regarde, trouvé dans le dossier des films.
//! Seuls les noms sont lus : rien n'est ouvert ni téléchargé.

use crate::{find, names, paths};
use std::path::Path;
use unicode_normalization::UnicodeNormalization;

/// `series` : le site dit que c'est un épisode. Les fichiers seulement numérotés
/// (« 3 - Titre.mp4 ») ne se suivent que dans ce cas : une collection de films l'est aussi.
pub fn after(root: &str, file: &str, series: bool) -> Option<String> {
    // Sous Linux (essais seulement), les chemins ne sont pas ceux que `is_allowed` contrôle.
    look(root, file, series).filter(|next| next != file && (cfg!(not(windows)) || paths::is_allowed(root, next)))
}

fn look(root: &str, file: &str, series: bool) -> Option<String> {
    let path = Path::new(file);
    let (dir, name) = (path.parent()?, path.file_name()?.to_str()?);
    match names::episode_number(name) {
        Some((series, season, _, last)) => by_episode(root, dir, series, season, last),
        None if series => by_rank(root, dir, name),
        None => None,
    }
}

/// Titre à montrer : le nom du fichier, nettoyé.
pub fn title(file: &str) -> String {
    let name = file.rsplit(['\\', '/']).next().unwrap_or(file);
    let clean = names::clean_file_name(name).unwrap_or_else(|| name.to_string());
    clean.rsplit_once('.').map_or(clean.as_str(), |(stem, _)| stem).to_string()
}

/// Lettres et chiffres seulement, sans accents : « LEGO.Ninjago » → « lego ninjago ».
fn plain(text: &str) -> String {
    let flat: String = text
        .nfd()
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { ' ' })
        .collect();
    flat.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Nom de série comparable : ni marque LEGO, ni année (« Raised by Wolves 2020 »).
fn identity(series: &str) -> String {
    let flat = plain(series);
    let mut words: Vec<&str> = flat.split(' ').collect();
    if words.len() > 1 && words[0] == "lego" {
        words.remove(0);
    }
    if words.len() > 1 && words.last().is_some_and(|w| w.len() == 4 && w.parse::<u32>().is_ok_and(|y| (1900..2100).contains(&y))) {
        words.pop();
    }
    words.concat()
}

/// « Saison 2 », « Livre IV », « S03 ».
fn is_season_folder(name: &str) -> bool {
    let flat = plain(name);
    let mut words = flat.split(' ');
    match (words.next(), words.next(), words.next()) {
        (Some(one), None, _) => one.strip_prefix('s').is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())),
        (Some("saison" | "season" | "livre" | "book"), Some(n), None) => {
            n.chars().all(|c| c.is_ascii_digit()) || n.chars().all(|c| "ivx".contains(c))
        }
        _ => false,
    }
}

/// Dossier de rangement (« [ SERIES ] », ou le dossier des films lui-même) : plusieurs séries.
fn is_shelf(root: &str, dir: &Path) -> bool {
    dir.file_name().is_none_or(|n| n.to_string_lossy().trim_start().starts_with('[')) || dir == Path::new(root)
}

fn by_episode(root: &str, dir: &Path, series: &str, season: u32, last: u32) -> Option<String> {
    let me = identity(series);
    let same = |other: &str| !me.is_empty() && names::episode_number(other).is_some_and(|(s, ..)| identity(s) == me);
    let shelf = is_shelf(root, dir);
    let mut best: Option<((u32, u32), String)> = None;
    let mut offer = |path: &Path, other: &str, related: bool| {
        if !related || !paths::is_video(other) {
            return;
        }
        let Some((_, s, first, _)) = names::episode_number(other) else { return };
        if !(s == season && first > last || s == season + 1 && season > 0) {
            return;
        }
        let file = path.to_string_lossy().into_owned();
        if best.as_ref().is_none_or(|(at, old)| ((s, first), &file) < (*at, old)) {
            best = Some(((s, first), file));
        }
    };
    // Dans un dossier de série, un épisode peut porter le titre dans une autre langue.
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let other = entry.file_name().to_string_lossy().into_owned();
        offer(&entry.path(), &other, !shelf || same(&other));
    }
    // Suite rangée ailleurs : dossier de la saison suivante, au-dessous ou à côté.
    let related = |folder: &str| is_season_folder(folder) || (!me.is_empty() && identity(folder).contains(&me));
    let near = if shelf { None } else { dir.parent().filter(|p| Path::new(root).components().count() <= p.components().count()) };
    for place in [Some(dir).filter(|_| !shelf), near].into_iter().flatten() {
        find::walk_where(place, &related, |path, other| {
            if path.parent() != Some(dir) {
                offer(path, other, same(other));
            }
        });
    }
    best.map(|(_, file)| file)
}

/// Rang écrit dans le nom : « 3 - Titre », « Série - 03 - Titre » → (« » ou « serie », 3).
fn rank(name: &str) -> Option<(String, u32)> {
    let stem = name.rsplit_once('.').map_or(name, |(s, ext)| if ext.len() <= 4 { s } else { name });
    let mut before = Vec::new();
    for part in stem.replace('_', " ").split(" - ") {
        let digits = part.trim().trim_end_matches('.');
        if !digits.is_empty() && digits.len() <= 3 && digits.chars().all(|c| c.is_ascii_digit()) {
            return Some((plain(&before.join(" ")), digits.parse().ok()?));
        }
        before.push(part.to_string());
    }
    // « 03. Titre », « 03 Titre ».
    let first = stem.split_whitespace().next()?.trim_end_matches('.');
    let digits = !first.is_empty() && first.len() <= 3 && first.chars().all(|c| c.is_ascii_digit());
    digits.then(|| first.parse().ok().map(|n| (String::new(), n))).flatten()
}

fn by_rank(root: &str, dir: &Path, name: &str) -> Option<String> {
    let (series, n) = rank(name)?;
    let lowest = |dir: &Path, series: Option<&str>, above: Option<u32>| {
        std::fs::read_dir(dir)
            .ok()?
            .flatten()
            .filter_map(|e| {
                let other = e.file_name().to_string_lossy().into_owned();
                let (s, r) = rank(&other).filter(|_| paths::is_video(&other))?;
                (series.is_none_or(|x| x == s) && above.is_none_or(|a| r > a))
                    .then(|| (r, e.path().to_string_lossy().into_owned()))
            })
            .min()
            .map(|(_, file)| file)
    };
    if let Some(next) = lowest(dir, Some(&series), Some(n)) {
        return Some(next);
    }
    // Fin du dossier « 1 - Thème » : le début de « 2 - Thème ».
    if is_shelf(root, dir) {
        return None;
    }
    let (theme, here) = rank(dir.file_name()?.to_str()?)?;
    let folder = std::fs::read_dir(dir.parent()?)
        .ok()?
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| {
            let (t, r) = rank(e.file_name().to_str()?)?;
            (t == theme && r > here).then(|| (r, e.path()))
        })
        .min()?
        .1;
    lowest(&folder, None, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Les rangements réels de la vidéothèque.
    #[test]
    fn episodes_ranges_de_toutes_les_facons() {
        let root = std::env::temp_dir().join(format!("medflix-suite-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for file in [
            "[ SERIES ]/ANDOR/Andor S01E11.mkv", "[ SERIES ]/ANDOR/Andor S01E12.mkv", "[ SERIES ]/ANDOR/Andor S02E01.mkv",
            "[ SERIES ]/ANDOR/Andor S01E12.srt",
            "[ SERIES ]/handmaid's tale/la servante ecarlate S01E10.mkv", "[ SERIES ]/handmaid's tale/The Handmaid's Tale S02E01.m4v",
            "[ SERIES ]/Kaamelott Integrale/Livre I/Kaamelott S01E099 Le Sort.mkv", "[ SERIES ]/Kaamelott Integrale/Livre I/Kaamelott S01E100 La Fin.mkv",
            "[ SERIES ]/Kaamelott Integrale/Livre II/Kaamelott S02E001 Spangenhelm.mkv", "[ SERIES ]/Kaamelott Integrale/Livre III/Kaamelott S03E001 Le Chevalier.mkv",
            "[ SERIES ]/Slow Horses/S01/Slow Horses S01E06 CUSTOM.mkv", "[ SERIES ]/Slow Horses/S02/Slow Horses S02E01 CUSTOM.mkv",
            "[ SERIES ]/Pluribus.S01.MULTi.VFF/Pluribus.S01E08.MULTi.mkv", "[ SERIES ]/Pluribus.S01.MULTi.VFF/Pluribus.S01E09.FiNAL.MULTi.mkv",
            "[ SERIES ]/Silo/Silo S01E10.mkv", "[ SERIES ]/Silo/Silo S03E01.mkv",
            "[ SERIES ]/Duo S01E01.mkv", "[ SERIES ]/Autre S01E02.mkv",
            "[ ANIMES ]/Ninjago.Dragons.Rising.S02.MULTi/Ninjago Dragons Rising S02E20.mkv",
            "[ ANIMES ]/Ninjago.Dragons.Rising.S02.MULTi/LEGO.Ninjago.Dragons.Rising.S03.FRENCH/LEGO Ninjago Dragons Rising S03E01 Les disparus.mkv",
            "[ ANIMES ]/Lego Ninjago Dragons Rising.S01.MULTI/Lego Ninjago Dragons Rising.S01E20.FiNAL.mkv",
            "[ ANIMES ]/Ninjago.Dragons.Rising.S02.MULTi/Ninjago Dragons Rising S02E01.mkv",
            "[ ANIMES ]/Denver/Denver le dernier dinosaure - 09 - Un.avi", "[ ANIMES ]/Denver/Denver le dernier dinosaure - 10 - Deux.avi",
            "[ EMISSIONS ]/Cartes/1 - Religion/2 - Suite.mp4", "[ EMISSIONS ]/Cartes/1 - Religion/10 - Fin.mp4", "[ EMISSIONS ]/Cartes/1 - Religion/9 - Jérusalem (1 sur 2).mp4",
            "[ EMISSIONS ]/Cartes/2 - Planète/0 - Editorial.mp4", "[ EMISSIONS ]/Cartes/10 - Europe/1 - Pourquoi.mp4",
            "[ EMISSIONS ]/Tribunal/JC.mkv", "[ EMISSIONS ]/Tribunal/PPDA.mkv",
            "[ FILMS ]/Disney/1 - Blanche-Neige.mkv", "[ FILMS ]/Disney/2 - Pinocchio.mkv",
        ] {
            let path = root.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"").unwrap();
        }
        let next = |file: &str, series: bool| {
            let found = look(&root.to_string_lossy(), &root.join(file).to_string_lossy(), series)?;
            Some(Path::new(&found).strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/"))
        };
        let same = |a: &str, b: &str| assert_eq!(next(a, true).as_deref(), Some(b), "après {a}");
        same("[ SERIES ]/ANDOR/Andor S01E11.mkv", "[ SERIES ]/ANDOR/Andor S01E12.mkv");
        same("[ SERIES ]/ANDOR/Andor S01E12.mkv", "[ SERIES ]/ANDOR/Andor S02E01.mkv");
        same("[ SERIES ]/handmaid's tale/la servante ecarlate S01E10.mkv", "[ SERIES ]/handmaid's tale/The Handmaid's Tale S02E01.m4v");
        same("[ SERIES ]/Kaamelott Integrale/Livre I/Kaamelott S01E099 Le Sort.mkv", "[ SERIES ]/Kaamelott Integrale/Livre I/Kaamelott S01E100 La Fin.mkv");
        same("[ SERIES ]/Kaamelott Integrale/Livre I/Kaamelott S01E100 La Fin.mkv", "[ SERIES ]/Kaamelott Integrale/Livre II/Kaamelott S02E001 Spangenhelm.mkv");
        same("[ SERIES ]/Slow Horses/S01/Slow Horses S01E06 CUSTOM.mkv", "[ SERIES ]/Slow Horses/S02/Slow Horses S02E01 CUSTOM.mkv");
        same("[ SERIES ]/Pluribus.S01.MULTi.VFF/Pluribus.S01E08.MULTi.mkv", "[ SERIES ]/Pluribus.S01.MULTi.VFF/Pluribus.S01E09.FiNAL.MULTi.mkv");
        same("[ ANIMES ]/Lego Ninjago Dragons Rising.S01.MULTI/Lego Ninjago Dragons Rising.S01E20.FiNAL.mkv", "[ ANIMES ]/Ninjago.Dragons.Rising.S02.MULTi/Ninjago Dragons Rising S02E01.mkv");
        same("[ ANIMES ]/Ninjago.Dragons.Rising.S02.MULTi/Ninjago Dragons Rising S02E20.mkv", "[ ANIMES ]/Ninjago.Dragons.Rising.S02.MULTi/LEGO.Ninjago.Dragons.Rising.S03.FRENCH/LEGO Ninjago Dragons Rising S03E01 Les disparus.mkv");
        same("[ ANIMES ]/Denver/Denver le dernier dinosaure - 09 - Un.avi", "[ ANIMES ]/Denver/Denver le dernier dinosaure - 10 - Deux.avi");
        same("[ EMISSIONS ]/Cartes/1 - Religion/2 - Suite.mp4", "[ EMISSIONS ]/Cartes/1 - Religion/9 - Jérusalem (1 sur 2).mp4");
        same("[ EMISSIONS ]/Cartes/1 - Religion/10 - Fin.mp4", "[ EMISSIONS ]/Cartes/2 - Planète/0 - Editorial.mp4");
        // Rien à proposer : dernier épisode, saison manquante, autre série, pas de numéro.
        for last in [
            "[ SERIES ]/ANDOR/Andor S02E01.mkv", "[ SERIES ]/Pluribus.S01.MULTi.VFF/Pluribus.S01E09.FiNAL.MULTi.mkv", "[ SERIES ]/Silo/Silo S01E10.mkv",
            "[ SERIES ]/Duo S01E01.mkv", "[ ANIMES ]/Denver/Denver le dernier dinosaure - 10 - Deux.avi", "[ EMISSIONS ]/Cartes/10 - Europe/1 - Pourquoi.mp4", "[ EMISSIONS ]/Tribunal/JC.mkv",
        ] {
            assert_eq!(next(last, true), None, "après {last}");
        }
        // Films numérotés d'une collection : jamais « l'épisode suivant ».
        assert_eq!(next("[ FILMS ]/Disney/1 - Blanche-Neige.mkv", false), None);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn titre_montre() {
        assert_eq!(title("D:\\S\\Pluribus.S01E05.MULTi.1080p.mkv"), "Pluribus S01E05");
        assert_eq!(title("D:\\S\\2 - Pinocchio.mp4"), "2 - Pinocchio");
        assert_eq!(names::episode_number("Trust - S01E05E06 Titre.mkv"), Some(("Trust - ", 1, 5, 6)));
    }
}
