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

/// Ce qui précède le numéro, puis saison, premier et dernier épisode :
/// « Série.S01E05E06.mkv » → (« Série. », 1, 5, 6).
pub fn episode_number(name: &str) -> Option<(&str, u32, u32, u32)> {
    let mut at = 0;
    for token in name.split(|c: char| c.is_whitespace() || "._-[]()".contains(c)) {
        if let Some(found) = episode_of(token) {
            let mut parts = found[1..].split('E').filter_map(|n| n.parse().ok());
            let (season, first) = (parts.next()?, parts.next()?);
            return Some((&name[..at], season, first, parts.next_back().unwrap_or(first)));
        }
        // Le séparateur qui suit peut occuper plusieurs octets (espace insécable).
        at += token.len();
        at += name[at..].chars().next().map_or(0, char::len_utf8);
    }
    None
}

fn split_ext(name: &str) -> (&str, &str) {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem, ext),
        _ => (name, ""),
    }
}

/// Retire une numérotation de collection en tête : « N° 015 - », « Nº015 - », « 07. », « 12 - ».
/// Rendu tel quel s'il n'y en a pas.
fn strip_numbering<'a>(tokens: &'a [&'a str]) -> &'a [&'a str] {
    let digits = |t: &str| {
        let t = t.trim_end_matches(['.', '-', '–']);
        !t.is_empty() && t.len() <= 4 && t.chars().all(|c| c.is_ascii_digit())
    };
    let mut i = 0;
    let first = tokens.first().map(|t| t.to_lowercase()).unwrap_or_default();
    if let Some(rest) = ["n°", "nº", "no.", "no", "n"].iter().find_map(|p| first.strip_prefix(p)) {
        if !rest.is_empty() && digits(rest) {
            i = 1; // « N°015 »
        } else if rest.is_empty() && tokens.get(1).is_some_and(|t| digits(t)) {
            i = 2; // « N° 015 »
        }
    } else if tokens.first().is_some_and(|t| digits(t)) {
        i = 1; // « 07 »
    }
    if i == 0 {
        return tokens;
    }
    if tokens.get(i).is_some_and(|t| matches!(*t, "-" | "–" | ".")) {
        i += 1;
    }
    &tokens[i..]
}

/// Titre placé après l'année : « Walt Disney - Le Livre de la Jungle (Collector) 2007 »
/// → « Le Livre de la Jungle ». Le premier segment (le studio) saute s'il y en a plusieurs ;
/// les précisions entre parenthèses aussi, avec l'année d'édition qui les suit.
fn title_after_year(after: &[&str]) -> Option<Vec<String>> {
    let mut segments: Vec<Vec<&str>> = vec![Vec::new()];
    for t in after {
        if matches!(*t, "-" | "–") {
            segments.push(Vec::new());
        } else {
            segments.last_mut()?.push(t);
        }
    }
    segments.retain(|s| !s.is_empty());
    if segments.len() > 1 {
        segments.remove(0);
    }
    let mut words: Vec<String> = Vec::new();
    let mut in_paren = false;
    let mut after_paren = false;
    for (n, seg) in segments.iter().enumerate() {
        if n > 0 {
            words.push("-".into());
        }
        for t in seg {
            if in_paren || t.starts_with('(') {
                in_paren = !t.ends_with(')');
                after_paren = true;
                continue;
            }
            // Année d'édition après « (Collector) » : pas celle du film.
            if after_paren && year_of(t).is_some() {
                continue;
            }
            after_paren = false;
            words.push(t.to_string());
        }
    }
    while words.last().is_some_and(|w| w == "-") {
        words.pop();
    }
    let letters = words.iter().flat_map(|w| w.chars()).filter(|c| c.is_alphanumeric()).count();
    (letters >= 2).then_some(words)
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
                // « N° 015 - 1951 Walt Disney - Alice au pays des merveilles » : rien d'autre
                // qu'un numéro avant l'année, le titre est après.
                let after = strip_numbering(&kept[..i])
                    .is_empty()
                    .then(|| title_after_year(&kept[i + 1..]))
                    .flatten();
                (after.unwrap_or_else(|| words(&kept[..i])), Vec::new())
            }
            None => {
                // Année après les mots techniques : « Film [FR-EN] (2023) »,
                // « Twelve Monkeys [1080p] MULTi 1995 BluRay » (entre parenthèses d'abord).
                let tail = &tokens[cut..];
                year = tail
                    .iter()
                    .filter(|t| t.starts_with('('))
                    .find_map(|t| year_of(t))
                    .or_else(|| tail.iter().find_map(|t| year_of(t)));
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

/// Nom de la série d'un épisode (« Pluribus.S01E05.MULTi.1080p.mkv » → « Pluribus »), sinon None.
pub fn series_of(name: &str) -> Option<String> {
    let cleaned = clean_file_name(name).unwrap_or_else(|| name.to_string());
    let (stem, _) = split_ext(&cleaned);
    let spaced = if stem.contains(' ') { stem.to_string() } else { stem.replace(['.', '_'], " ") };
    let tokens: Vec<&str> = spaced.split_whitespace().collect();
    let i = tokens.iter().position(|t| episode_of(t).is_some())?;
    let title = tokens[..i]
        .join(" ")
        .trim_matches(|c: char| c == '-' || c == '–' || c.is_whitespace())
        .to_string();
    (title.chars().filter(|c| c.is_alphanumeric()).count() >= 2).then_some(title)
}

/// Clé de doublon plus souple : titre sans accents ni ponctuation, année à part
/// (« Palm Springs » et « Palm Springs (2020) » se retrouvent ; deux années
/// différentes, ce sont deux films). Pour un épisode, la clé s'arrête au S01E01.
pub fn dup_key(name: &str) -> (String, Option<u32>) {
    let cleaned = clean_file_name(name).unwrap_or_else(|| name.to_string());
    let (stem, _) = split_ext(&cleaned);
    let (title, year) = match stem.rsplit_once(" (") {
        Some((t, rest)) if rest.len() == 5 && rest.ends_with(')') => match year_of(&rest[..4]) {
            Some(y) => (t, Some(y)),
            None => (stem, None),
        },
        _ => (stem, None),
    };
    let folded: String = title
        .nfd()
        .filter(|c| !unicode_normalization::char::is_combining_mark(*c))
        .collect::<String>()
        .to_lowercase();
    let mut words: Vec<&str> = folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    if let Some(i) = words.iter().position(|w| episode_of(w).is_some()) {
        words.truncate(i + 1);
    }
    (words.join(" "), year)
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
    fn collections_numerotees() {
        assert_eq!(
            c("N° 015 - 1951 Walt Disney - Alice Au Pays Des Merveilles.avi"),
            "Alice Au Pays Des Merveilles (1951).avi"
        );
        assert_eq!(
            c("N° 022 - 1967 Walt Disney - Le Livre de la Jungle (Collector) 2007.avi"),
            "Le Livre de la Jungle (1967).avi"
        );
        assert_eq!(c("N° 094 - 2008 Walt Disney - Wall-E.avi"), "Wall-E (2008).avi");
        assert_eq!(c("Nº020 - 1963 - Merlin L'Enchanteur.avi"), "Merlin L'Enchanteur (1963).avi");
        assert_eq!(c("07 - 1999 Fantasia 2000.avi"), "Fantasia 2000 (1999).avi");
        assert_eq!(
            c("Twelve Monkeys [1080p] MULTi 1995 BluRay x264-Pop (L'armée Des 12 Singes) .mkv"),
            "Twelve Monkeys (1995).mkv"
        );
        // Un vrai titre avant l'année ne bouge pas.
        assert_eq!(c("Up.2009.1080p.mkv"), "Up (2009).mkv");
        assert_eq!(c("No.Other.Choice.2025.MULTi.1080p.mkv"), "No Other Choice (2025).mkv");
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
    fn series() {
        assert_eq!(series_of("Pluribus.S01E05.MULTi.1080p.WEB.H265-GL0P.mkv").as_deref(), Some("Pluribus"));
        assert_eq!(series_of("Les Mondes Engloutis - S02e18 Les Frères De Barkar.mkv").as_deref(), Some("Les Mondes Engloutis"));
        assert_eq!(series_of("Dune.Part.Two.2024.1080p.mkv"), None);
    }

    #[test]
    fn doublons_souples() {
        let k = |n: &str| dup_key(n);
        assert_eq!(k("Palm Springs.mkv").0, k("Palm Springs (2020).mkv").0);
        assert_eq!(k("Palm Springs (2020).mkv"), k("Palm.Springs.2020.MULTi.VFF.1080p.x264-JiHEFF.mkv"));
        assert_eq!(k("Les Bronzés (1978).mkv"), k("Les.Bronzes.1978.1080p.mkv"));
        assert_eq!(k("Kaamelott S01E001 Heat.mkv").0, k("Kaamelott.S01E001.mkv").0);
        assert_ne!(k("Kaamelott S01E001.mkv").0, k("Kaamelott S01E002.mkv").0);
        assert_eq!(k("Dracula (1931).mkv").0, k("Dracula (1992).mkv").0);
        assert_ne!(k("Dracula (1931).mkv").1, k("Dracula (1992).mkv").1);
    }

    #[test]
    fn doublons() {
        assert_eq!(
            dup_key("The.Matrix.1999.1080p.mkv"),
            dup_key("The Matrix (1999).mp4")
        );
        assert_ne!(dup_key("Dracula (1931).mkv"), dup_key("Dracula (1992).mkv"));
    }
}
