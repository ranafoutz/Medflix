//! Nettoyage des noms de fichiers vidéo : « The.Matrix.1999.1080p.BluRay.x264-GRP.mkv » → « The Matrix (1999).mkv ».
//! Prudent : on coupe seulement sur des mots techniques sans ambiguïté, jamais sur des mots qui
//! pourraient faire partie d'un titre (« French », « Cam », « Edition »…).

use unicode_normalization::UnicodeNormalization;

const JUNK: &[&str] = &[
    "480p",
    "576p",
    "720p",
    "1080p",
    "1080i",
    "1440p",
    "2160p",
    "4320p",
    "4k",
    "8k",
    "uhd",
    "bluray",
    "blu-ray",
    "bdrip",
    "brrip",
    "bdremux",
    "web-dl",
    "webdl",
    "webrip",
    "web",
    "hdrip",
    "hdtv",
    "dvdrip",
    "dvdscr",
    "hdcam",
    "dvd9",
    "dvd5",
    "remux",
    "x264",
    "x265",
    "h264",
    "h265",
    "h.264",
    "h.265",
    "hevc",
    "avc",
    "xvid",
    "av1",
    "vp9",
    "aac",
    "ac3",
    "eac3",
    "dts",
    "dts-hd",
    "truehd",
    "atmos",
    "dd5.1",
    "ddp5.1",
    "dd+5.1",
    "flac",
    "multi",
    "multi.vff",
    "vff",
    "vfq",
    "vfi",
    "vostfr",
    "truefrench",
    "subfrench",
    "subforced",
    "hdr",
    "hdr10",
    "hdr10+",
    "dolby.vision",
    "10bit",
    "10bits",
    "8bit",
    "vf2",
    "vof",
    "vostf",
    "hdlight",
    "6ch",
    "amzn",
    "nf",
    "dsnp",
    "atvp",
    "hmax",
    "pcok",
];

fn is_junk(token: &str) -> bool {
    let t = token
        .trim_matches(|c: char| "[]()".contains(c))
        .to_lowercase();
    // « x265-GROUPE » : la partie avant le tiret suffit.
    let head = t.split('-').next().unwrap_or("");
    JUNK.contains(&t.as_str()) || (t.contains('-') && JUNK.contains(&head))
}

fn year_of(token: &str) -> Option<u32> {
    let t = token.trim_matches(|c: char| "[]()".contains(c));
    let y: u32 = t.parse().ok().filter(|_| t.len() == 4)?;
    (1900..=2099).contains(&y).then_some(y)
}

/// Mots retirés seulement après le numéro d'épisode (ailleurs, ils peuvent faire partie d'un titre).
const AFTER_EPISODE_JUNK: &[&str] = &[
    "french",
    "truefrench",
    "vf",
    "vo",
    "vost",
    "ad",
    "final",
    "eng",
    "english",
    "doc",
];

/// « S01E05 », « s1e5 », « S01E05E06 » → forme normalisée en majuscules.
fn episode_of(token: &str) -> Option<String> {
    let t = token.to_lowercase();
    let rest = t.strip_prefix('s')?;
    let (season, after) = rest.split_once('e')?;
    let ok = |s: &str| !s.is_empty() && s.len() <= 3 && s.chars().all(|c| c.is_ascii_digit());
    let episodes: Vec<&str> = after.split('e').collect();
    if !ok(season) || !episodes.iter().all(|e| ok(e)) {
        return None;
    }
    let season: u32 = season.parse().ok()?;
    let eps: Vec<String> = episodes.iter().map(|e| format!("E{:0>2}", e)).collect();
    Some(format!("S{season:02}{}", eps.concat()))
}

fn split_ext(name: &str) -> (&str, &str) {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem, ext),
        _ => (name, ""),
    }
}

/// Nom proposé pour un fichier, ou None s'il est déjà propre.
pub fn clean_file_name(name: &str) -> Option<String> {
    let (stem, ext) = split_ext(name);
    // Les noms « à points » n'ont pas d'espaces : on remplace points et tirets bas.
    let dotted = !stem.contains(' ');
    let spaced = if stem.contains(' ') {
        stem.replace('_', " ")
    } else {
        stem.replace(['.', '_'], " ")
    };
    let tokens: Vec<&str> = spaced.split_whitespace().collect();

    // Tout ce qui suit le premier mot technique est retiré.
    let cut = (1..tokens.len())
        .find(|&i| is_junk(tokens[i]) || tokens[i].starts_with('['))
        .unwrap_or(tokens.len());
    let kept = &tokens[..cut];
    let words = |range: &[&str]| range.iter().map(|t| t.to_string()).collect::<Vec<_>>();

    let mut episode: Option<String> = None;
    let mut year: Option<u32> = None;
    let (title, after_episode) = if let Some(i) = kept.iter().position(|t| episode_of(t).is_some())
    {
        episode = episode_of(kept[i]);
        (words(&kept[..i]), words(&kept[i + 1..]))
    } else {
        // L'année : la dernière, sauf un nombre final isolé (« Blade Runner 2049 ») qui fait partie du titre.
        let found = (1..kept.len()).rev().find(|&i| {
            year_of(kept[i]).is_some()
                && (kept[i].starts_with('(') || i + 1 < kept.len() || cut < tokens.len() || dotted)
        });
        match found {
            Some(i) => {
                year = year_of(kept[i]);
                (words(&kept[..i]), Vec::new())
            }
            None => {
                // Année entre parenthèses après les mots techniques : « Film [FR-EN] (2023) ».
                year = tokens[cut..]
                    .iter()
                    .filter(|t| t.starts_with('('))
                    .find_map(|t| year_of(t));
                (words(kept), Vec::new())
            }
        }
    };

    let tidy = |words: &[String]| {
        let s = words.join(" ");
        s.trim_matches(|c: char| c == '-' || c == '–' || c.is_whitespace())
            .to_string()
    };
    // « Série - S01E01 » garde son tiret.
    let sep = if title.last().map(|w| w == "-" || w == "–").unwrap_or(false) {
        " - "
    } else {
        " "
    };
    let title = tidy(&title);
    if title.chars().filter(|c| c.is_alphanumeric()).count() < 2 {
        return None;
    }
    let mut out = title;
    if let Some(ep) = &episode {
        out = format!("{out}{sep}{ep}");
        let extra: Vec<String> = after_episode
            .into_iter()
            .filter(|w| !AFTER_EPISODE_JUNK.contains(&w.to_lowercase().as_str()))
            .collect();
        let extra = tidy(&extra);
        if !extra.is_empty() {
            out = format!("{out} {extra}");
        }
    } else if let Some(y) = year {
        out = format!("{out} ({y})");
    }
    let out = out.trim_end_matches(['.', ' ']).to_string();
    let out = if ext.is_empty() {
        out
    } else {
        format!("{out}.{ext}")
    };
    let forbidden = out.chars().any(|c| "\\/:*?\"<>|\0".contains(c));
    (!forbidden && out != name).then_some(out)
}

/// Clé de comparaison : deux fichiers de même clé sont probablement le même film ou épisode.
pub fn same_key(name: &str) -> String {
    let cleaned = clean_file_name(name).unwrap_or_else(|| name.to_string());
    let (stem, _) = split_ext(&cleaned);
    stem.nfc().collect::<String>().to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(name: &str) -> String {
        clean_file_name(name).unwrap_or_else(|| name.to_string())
    }

    #[test]
    fn films() {
        assert_eq!(
            c("The.Matrix.1999.1080p.BluRay.x264-GRP.mkv"),
            "The Matrix (1999).mkv"
        );
        assert_eq!(
            c("Dune.Part.Two.2024.MULTi.2160p.WEB.H265-ABC.mkv"),
            "Dune Part Two (2024).mkv"
        );
        assert_eq!(c("Le Parrain (1972) [1080p].mkv"), "Le Parrain (1972).mkv");
        assert_eq!(
            c("Inherent Vice 2014 MULTi VFF 1080p.mkv"),
            "Inherent Vice (2014).mkv"
        );
        assert_eq!(c("Spider-Man.2002.720p.mkv"), "Spider-Man (2002).mkv");
        assert_eq!(c("Joker.2019.mkv"), "Joker (2019).mkv");
        assert_eq!(
            c("Les Gardiens de la Galaxie vol.3 [FR-EN] (2023).mkv"),
            "Les Gardiens de la Galaxie vol.3 (2023).mkv"
        );
    }

    #[test]
    fn deja_propres_ou_ambigus() {
        assert_eq!(clean_file_name("Fight Club.mkv"), None);
        assert_eq!(clean_file_name("The French Connection.mkv"), None);
        assert_eq!(clean_file_name("12 - Sortir de l'Europe.mp4"), None);
        assert_eq!(clean_file_name("2001 A Space Odyssey.mkv"), None);
        assert_eq!(clean_file_name("Blade Runner 2049.mkv"), None);
        assert_eq!(
            c("Blade.Runner.2049.2017.1080p.mkv"),
            "Blade Runner 2049 (2017).mkv"
        );
    }

    #[test]
    fn episodes() {
        assert_eq!(
            c("Silo.S03E01.MULTi.1080p.WEB.H265-GL0P.mkv"),
            "Silo S03E01.mkv"
        );
        assert_eq!(
            c("Kaamelott.S01E001.Heat.mkv"),
            "Kaamelott S01E001 Heat.mkv"
        );
        assert_eq!(
            c("Ninjago.S03E01.Les.disparus.FRENCH.1080p.WEB.mkv"),
            "Ninjago S03E01 Les disparus.mkv"
        );
        assert_eq!(
            c("Show - S01e08 Dit D.D. x265-Amen.mkv"),
            "Show - S01E08 Dit D.D.mkv"
        );
        assert_eq!(
            c("Les Mondes Engloutis - S02e18 Les Frères De Barkar x265-Amen.mkv"),
            "Les Mondes Engloutis - S02E18 Les Frères De Barkar.mkv"
        );
    }

    #[test]
    fn doublons() {
        assert_eq!(
            same_key("The.Matrix.1999.1080p.mkv"),
            same_key("The Matrix (1999).mp4")
        );
        assert_ne!(
            same_key("Dracula (1931).mkv"),
            same_key("Dracula (1992).mkv")
        );
    }
}
