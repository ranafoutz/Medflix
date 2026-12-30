//! Pistes audio et sous-titres d'un film, lues dans l'en-tête du fichier
//! (MKV et MP4), plus les sous-titres rangés à côté (.srt, .ass…).
//! Seul le début du fichier (ou la zone « moov » d'un MP4) est lu.

use serde::Serialize;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Serialize, Clone, Debug, Default)]
pub struct Track {
    /// Rang parmi les pistes du même genre (0, 1, 2…), comme le compte VLC.
    pub n: usize,
    /// Code langue tel qu'écrit dans le fichier (« fre », « eng », « fr-FR »…), vide si absent.
    pub lang: String,
    /// Nom donné à la piste (« VFF », « Commentaires »…).
    pub name: String,
    pub codec: String,
    pub channels: Option<u32>,
    pub default: bool,
    pub forced: bool,
    /// Pour malentendants : complets, avec les bruits en plus.
    pub sdh: bool,
    /// Nombre de lignes de sous-titres, quand le fichier l'indique.
    pub frames: Option<u64>,
    /// Numéro interne de la piste (MKV), pour retrouver ses statistiques.
    #[serde(skip)]
    uid: u64,
    /// Sous-titre externe : nom du fichier à côté du film.
    pub file: Option<String>,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct Info {
    /// « ok », « cloud » (fichier pas encore téléchargé), « unknown » (format non lu), « missing ».
    pub status: String,
    pub audio: Vec<Track>,
    pub subs: Vec<Track>,
    /// Sous-titres en fichiers séparés.
    pub external: Vec<Track>,
}

impl Info {
    pub fn with_status(status: &str) -> Self {
        Info { status: status.to_string(), ..Default::default() }
    }
}

/// Lit les pistes d'un fichier présent sur le disque.
pub fn read(file: &str) -> Info {
    let lower = file.to_ascii_lowercase();
    let parsed = if lower.ends_with(".mkv") || lower.ends_with(".webm") || lower.ends_with(".mka") {
        File::open(file).ok().and_then(|mut f| mkv(&mut f))
    } else if lower.ends_with(".mp4") || lower.ends_with(".m4v") || lower.ends_with(".mov") {
        File::open(file).ok().and_then(|mut f| mp4(&mut f))
    } else {
        None
    };
    let mut info = match parsed {
        Some((audio, subs)) => Info { status: "ok".into(), audio, subs, external: Vec::new() },
        None => Info::with_status("unknown"),
    };
    info.external = external_subs(file);
    info
}

// ---------- Sous-titres à côté du film ----------

const SUB_EXT: [&str; 5] = ["srt", "ass", "ssa", "vtt", "sub"];

/// Fichiers de sous-titres du même dossier dont le nom commence comme celui du film.
pub fn external_subs(file: &str) -> Vec<Track> {
    let path = Path::new(file);
    let (Some(dir), Some(stem)) = (path.parent(), path.file_stem().and_then(|s| s.to_str())) else {
        return Vec::new();
    };
    let stem = stem.to_lowercase();
    let mut found: Vec<String> = std::fs::read_dir(dir)
        .map(|it| {
            it.filter_map(|e| e.ok())
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|name| {
                    let low = name.to_lowercase();
                    let ext = low.rsplit('.').next().unwrap_or("");
                    // « Film.srt », « Film.fr.srt » oui ; « Film 2.srt » non.
                    SUB_EXT.contains(&ext)
                        && low.starts_with(&stem)
                        && low[stem.len()..].starts_with('.')
                })
                .collect()
        })
        .unwrap_or_default();
    found.sort();
    found
        .into_iter()
        .enumerate()
        .map(|(n, name)| {
            let low = name.to_lowercase();
            // Ce qui suit le nom du film : « .fr.forced.srt » → [fr, forced, srt].
            let rest: Vec<&str> = low[stem.len().min(low.len())..]
                .split(|c: char| !c.is_alphanumeric())
                .filter(|s| !s.is_empty())
                .collect();
            let lang = rest
                .iter()
                .find_map(|w| match *w {
                    "fr" | "fre" | "fra" | "french" | "francais" | "vf" | "vff" => Some("fre"),
                    "en" | "eng" | "english" | "anglais" | "vo" => Some("eng"),
                    _ => None,
                })
                .unwrap_or("")
                .to_string();
            Track {
                n,
                lang,
                forced: rest.iter().any(|w| *w == "forced" || *w == "force"),
                sdh: rest.contains(&"sdh"),
                codec: low.rsplit('.').next().unwrap_or("").to_string(),
                file: Some(name.clone()),
                name,
                ..Default::default()
            }
        })
        .collect()
}

// ---------- MKV (EBML) ----------

const ID_SEGMENT: u32 = 0x1853_8067;
const ID_SEEKHEAD: u32 = 0x114D_9B74;
const ID_SEEK: u32 = 0x4DBB;
const ID_SEEKID: u32 = 0x53AB;
const ID_SEEKPOS: u32 = 0x53AC;
const ID_TRACKS: u32 = 0x1654_AE6B;
const ID_CLUSTER: u32 = 0x1F43_B675;
const ID_ENTRY: u32 = 0xAE;
const ID_TYPE: u32 = 0x83;
const ID_LANG: u32 = 0x22_B59C;
const ID_LANG_BCP47: u32 = 0x22_B59D;
const ID_NAME: u32 = 0x536E;
const ID_CODEC: u32 = 0x86;
const ID_DEFAULT: u32 = 0x88;
const ID_FORCED: u32 = 0x55AA;
const ID_AUDIO: u32 = 0xE1;
const ID_CHANNELS: u32 = 0x9F;
const ID_UID: u32 = 0x73C5;
const ID_HEARING: u32 = 0x55AB;
const ID_TAGS: u32 = 0x1254_C367;
const ID_TAG: u32 = 0x7373;
const ID_TARGETS: u32 = 0x63C0;
const ID_TARGET_TRACK: u32 = 0x63C5;
const ID_SIMPLE_TAG: u32 = 0x67C8;
const ID_TAG_NAME: u32 = 0x45A3;
const ID_TAG_TEXT: u32 = 0x4487;

/// Identifiant EBML (marqueur de longueur conservé).
fn read_id(f: &mut impl Read) -> Option<u32> {
    let mut b = [0u8; 1];
    f.read_exact(&mut b).ok()?;
    let len = b[0].leading_zeros() as usize + 1;
    if len > 4 {
        return None;
    }
    let mut v = b[0] as u32;
    for _ in 1..len {
        f.read_exact(&mut b).ok()?;
        v = (v << 8) | b[0] as u32;
    }
    Some(v)
}

/// Taille EBML ; None = taille inconnue.
fn read_size(f: &mut impl Read) -> Option<Option<u64>> {
    let mut b = [0u8; 1];
    f.read_exact(&mut b).ok()?;
    let len = b[0].leading_zeros() as usize + 1;
    if len > 8 {
        return None;
    }
    let mut v = (b[0] as u64) & (0xFF >> len);
    let mut all_ones = v == (0xFF >> len);
    for _ in 1..len {
        f.read_exact(&mut b).ok()?;
        all_ones &= b[0] == 0xFF;
        v = (v << 8) | b[0] as u64;
    }
    Some(if all_ones { None } else { Some(v) })
}

fn read_bytes(f: &mut impl Read, n: u64) -> Option<Vec<u8>> {
    if n > 1 << 20 {
        return None;
    }
    let mut buf = vec![0u8; n as usize];
    f.read_exact(&mut buf).ok()?;
    Some(buf)
}

fn uint(b: &[u8]) -> u64 {
    b.iter().fold(0, |a, x| (a << 8) | *x as u64)
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).trim_end_matches('\0').trim().to_string()
}

/// Éléments enfants d'un bloc déjà en mémoire.
fn children(mut data: &[u8]) -> Vec<(u32, &[u8])> {
    let mut out = Vec::new();
    while !data.is_empty() {
        let mut cur = std::io::Cursor::new(data);
        let (Some(id), Some(Some(size))) = (read_id(&mut cur), read_size(&mut cur)) else {
            break;
        };
        let start = cur.position() as usize;
        let end = start.saturating_add(size as usize).min(data.len());
        out.push((id, &data[start..end]));
        data = &data[end..];
    }
    out
}

fn mkv(f: &mut File) -> Option<(Vec<Track>, Vec<Track>)> {
    // En-tête EBML, puis le Segment.
    let id = read_id(f)?;
    if id != 0x1A45_DFA3 {
        return None;
    }
    let size = read_size(f)??;
    f.seek(SeekFrom::Current(size as i64)).ok()?;
    if read_id(f)? != ID_SEGMENT {
        return None;
    }
    let seg_size = read_size(f)?;
    let seg_start = f.stream_position().ok()?;
    let seg_end = seg_size.map(|s| seg_start + s);
    let mut tracks_at: Option<u64> = None;
    let mut tags_at: Option<u64> = None;
    let mut found = None;
    for _ in 0..64 {
        let pos = f.stream_position().ok()?;
        if seg_end.is_some_and(|e| pos >= e) {
            break;
        }
        let Some(id) = read_id(f) else { break };
        let Some(size) = read_size(f)? else { break };
        match id {
            ID_TRACKS => {
                found = Some(mkv_tracks(&read_bytes(f, size)?));
                break;
            }
            ID_SEEKHEAD => {
                for (cid, seek) in children(&read_bytes(f, size)?) {
                    if cid != ID_SEEK {
                        continue;
                    }
                    let parts = children(seek);
                    let target = parts.iter().find(|(i, _)| *i == ID_SEEKID).map(|(_, v)| uint(v));
                    let at = parts.iter().find(|(i, _)| *i == ID_SEEKPOS).map(|(_, v)| uint(v));
                    if target == Some(ID_TRACKS as u64) {
                        tracks_at = at;
                    } else if target == Some(ID_TAGS as u64) {
                        tags_at = at;
                    }
                }
            }
            ID_CLUSTER => break,
            _ => {
                f.seek(SeekFrom::Current(size as i64)).ok()?;
            }
        }
    }
    // Pistes rangées plus loin : on suit l'index du début de fichier.
    let (audio, mut subs) = match found {
        Some(tracks) => tracks,
        None => mkv_tracks(&section(f, seg_start + tracks_at?, ID_TRACKS)?),
    };
    // Statistiques en fin de fichier : seulement s'il faut départager des sous-titres.
    if subs.len() > 1 {
        if let Some(tags) = tags_at.and_then(|at| section(f, seg_start + at, ID_TAGS)) {
            for (uid, lines) in line_counts(&tags) {
                if let Some(t) = subs.iter_mut().find(|t| t.uid == uid) {
                    t.frames = Some(lines);
                }
            }
        }
    }
    Some((audio, subs))
}

/// Contenu d'un bloc MKV situé à cet endroit du fichier.
fn section(f: &mut File, at: u64, id: u32) -> Option<Vec<u8>> {
    f.seek(SeekFrom::Start(at)).ok()?;
    if read_id(f)? != id {
        return None;
    }
    let size = read_size(f)??;
    read_bytes(f, size)
}

/// Piste → nombre de lignes, d'après les statistiques écrites par mkvmerge.
fn line_counts(tags: &[u8]) -> Vec<(u64, u64)> {
    let mut out = Vec::new();
    for (_, tag) in children(tags).into_iter().filter(|(id, _)| *id == ID_TAG) {
        let parts = children(tag);
        let uid = parts
            .iter()
            .filter(|(id, _)| *id == ID_TARGETS)
            .flat_map(|(_, v)| children(v))
            .find(|(id, _)| *id == ID_TARGET_TRACK)
            .map(|(_, v)| uint(v));
        let lines = parts.iter().filter(|(id, _)| *id == ID_SIMPLE_TAG).find_map(|(_, v)| {
            let tag = children(v);
            let value = |id| tag.iter().find(|(i, _)| *i == id).map(|(_, v)| text(v));
            // « NUMBER_OF_FRAMES », ou « NUMBER_OF_FRAMES-eng » dans certains fichiers.
            value(ID_TAG_NAME)?
                .starts_with("NUMBER_OF_FRAMES")
                .then(|| value(ID_TAG_TEXT)?.parse().ok())
                .flatten()
        });
        if let (Some(uid), Some(lines)) = (uid, lines) {
            out.push((uid, lines));
        }
    }
    out
}

fn mkv_tracks(data: &[u8]) -> (Vec<Track>, Vec<Track>) {
    let (mut audio, mut subs) = (Vec::new(), Vec::new());
    for (id, entry) in children(data) {
        if id != ID_ENTRY {
            continue;
        }
        let mut kind = 0;
        let mut t = Track { lang: "eng".into(), default: true, ..Default::default() };
        let mut bcp47 = None;
        for (cid, v) in children(entry) {
            match cid {
                ID_TYPE => kind = uint(v),
                ID_LANG => t.lang = text(v),
                ID_LANG_BCP47 => bcp47 = Some(text(v)),
                ID_NAME => t.name = text(v),
                ID_CODEC => t.codec = text(v),
                ID_DEFAULT => t.default = uint(v) != 0,
                ID_FORCED => t.forced = uint(v) != 0,
                ID_HEARING => t.sdh = uint(v) != 0,
                ID_UID => t.uid = uint(v),
                ID_AUDIO => {
                    for (aid, av) in children(v) {
                        if aid == ID_CHANNELS {
                            t.channels = Some(uint(av) as u32);
                        }
                    }
                }
                _ => {}
            }
        }
        if let Some(l) = bcp47.filter(|l| !l.is_empty()) {
            t.lang = l;
        }
        match kind {
            2 => {
                t.n = audio.len();
                audio.push(t);
            }
            0x11 => {
                t.n = subs.len();
                subs.push(t);
            }
            _ => {}
        }
    }
    (audio, subs)
}

// ---------- MP4 ----------

/// Boîtes d'un bloc en mémoire : (type, contenu).
fn boxes(mut data: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut out = Vec::new();
    while data.len() >= 8 {
        let size = u32::from_be_bytes([data[0], data[1], data[2], data[3]]) as u64;
        let kind = [data[4], data[5], data[6], data[7]];
        let (head, size) = match size {
            1 if data.len() >= 16 => (16, u64::from_be_bytes(data[8..16].try_into().unwrap())),
            0 => (8, data.len() as u64),
            s => (8, s),
        };
        if size < head as u64 {
            break;
        }
        let end = (size as usize).min(data.len());
        out.push((kind, &data[head..end]));
        data = &data[end..];
    }
    out
}

fn find_box<'a>(data: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    boxes(data).into_iter().find(|(k, _)| k == kind).map(|(_, v)| v)
}

fn mp4(f: &mut File) -> Option<(Vec<Track>, Vec<Track>)> {
    let len = f.metadata().ok()?.len();
    let mut pos = 0u64;
    // Parcourt les boîtes du haut jusqu'à « moov » (parfois après les images).
    for _ in 0..64 {
        if pos + 8 > len {
            return None;
        }
        f.seek(SeekFrom::Start(pos)).ok()?;
        let mut head = [0u8; 16];
        f.read_exact(&mut head[..8]).ok()?;
        let mut size = u32::from_be_bytes(head[0..4].try_into().unwrap()) as u64;
        let kind = [head[4], head[5], head[6], head[7]];
        let mut header = 8;
        if size == 1 {
            f.read_exact(&mut head[8..16]).ok()?;
            size = u64::from_be_bytes(head[8..16].try_into().unwrap());
            header = 16;
        } else if size == 0 {
            size = len - pos;
        }
        if &kind == b"moov" {
            let data = read_bytes_big(f, size - header)?;
            return Some(mp4_tracks(&data));
        }
        if size < header {
            return None;
        }
        pos += size;
    }
    None
}

fn read_bytes_big(f: &mut File, n: u64) -> Option<Vec<u8>> {
    if n > 64 << 20 {
        return None;
    }
    let mut buf = vec![0u8; n as usize];
    f.read_exact(&mut buf).ok()?;
    Some(buf)
}

fn mp4_tracks(moov: &[u8]) -> (Vec<Track>, Vec<Track>) {
    let (mut audio, mut subs) = (Vec::new(), Vec::new());
    for (kind, trak) in boxes(moov) {
        if &kind != b"trak" {
            continue;
        }
        let Some(mdia) = find_box(trak, b"mdia") else { continue };
        let handler = find_box(mdia, b"hdlr")
            .filter(|h| h.len() >= 12)
            .map(|h| [h[8], h[9], h[10], h[11]]);
        let mut t = Track::default();
        if let Some(h) = find_box(mdia, b"hdlr").filter(|h| h.len() > 24) {
            let name = text(&h[24..]);
            // Noms génériques posés par les logiciels : ignorés.
            if !name.to_lowercase().contains("handler") {
                t.name = name;
            }
        }
        if let Some(m) = find_box(mdia, b"mdhd") {
            let at = if m.first() == Some(&1) { 32 } else { 20 };
            if m.len() >= at + 2 {
                let code = u16::from_be_bytes([m[at], m[at + 1]]);
                let l: String = [(code >> 10) & 31, (code >> 5) & 31, code & 31]
                    .iter()
                    .map(|c| (*c as u8 + 0x60) as char)
                    .collect();
                if l.chars().all(|c| c.is_ascii_lowercase()) {
                    t.lang = l;
                }
            }
        }
        if let Some(e) = find_box(mdia, b"elng").filter(|e| e.len() > 4) {
            let l = text(&e[4..]);
            if !l.is_empty() {
                t.lang = l;
            }
        }
        if let Some(tkhd) = find_box(trak, b"tkhd").filter(|h| h.len() >= 4) {
            t.default = tkhd[3] & 1 != 0;
        }
        let stsd = find_box(mdia, b"minf")
            .and_then(|m| find_box(m, b"stbl"))
            .and_then(|s| find_box(s, b"stsd"))
            .filter(|s| s.len() > 8);
        if let Some(entry) = stsd.and_then(|s| boxes(&s[8..]).into_iter().next()) {
            t.codec = String::from_utf8_lossy(&entry.0).trim().to_string();
            if entry.1.len() >= 18 {
                t.channels = Some(u16::from_be_bytes([entry.1[16], entry.1[17]]) as u32);
            }
        }
        match handler.as_ref().map(|h| &h[..]) {
            Some(b"soun") => {
                t.n = audio.len();
                audio.push(t);
            }
            Some(b"subt") | Some(b"sbtl") | Some(b"text") => {
                t.channels = None;
                t.n = subs.len();
                subs.push(t);
            }
            _ => {}
        }
    }
    (audio, subs)
}

// ---------- Choix de la langue et des sous-titres ----------

/// Français (« fr ») ou anglais (« en »), d'après le code de la piste, sinon son nom.
fn lang_of(t: &Track) -> Option<&'static str> {
    let code = t.lang.to_lowercase();
    match code.split('-').next().unwrap_or("") {
        "fr" | "fre" | "fra" => return Some("fr"),
        "en" | "eng" => return Some("en"),
        _ => {}
    }
    let name = t.name.to_lowercase();
    let words = words(&name);
    if ["francais", "français", "french"].iter().any(|w| name.contains(w))
        || ["vf", "vff", "vfq"].iter().any(|w| words.contains(w))
    {
        Some("fr")
    } else if name.contains("english") || name.contains("anglais") {
        Some("en")
    } else {
        None
    }
}

fn words(text: &str) -> Vec<&str> {
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect()
}

/// Sous-titres partiels : passages étrangers (« forcés »), panneaux, chansons. Beaucoup de
/// fichiers l'écrivent seulement dans le nom de la piste.
fn is_partial(t: &Track) -> bool {
    let name = t.name.to_lowercase();
    t.forced
        || name.contains("forc")
        || name.contains("partiel")
        || words(&name).iter().any(|w| ["sign", "signs", "song", "songs"].contains(w))
}

fn is_sdh(t: &Track) -> bool {
    let name = t.name.to_lowercase();
    t.sdh || name.contains("malentendant") || words(&name).iter().any(|w| ["sdh", "cc", "sme"].contains(w))
}

/// Les sous-titres complets de cette langue ; ceux pour malentendants en second choix.
/// Même règle que `pickFull` dans src/lib/tracks.ts du site.
fn full_subs<'a>(list: &'a [Track], lang: &str) -> Option<&'a Track> {
    let mine: Vec<&Track> = list.iter().filter(|t| lang_of(t) == Some(lang)).collect();
    // Une piste bien plus courte qu'une autre est partielle, même si rien ne le dit.
    let longest = mine.iter().filter_map(|t| t.frames).max().unwrap_or(0);
    let full: Vec<&Track> = mine
        .into_iter()
        .filter(|t| !is_partial(t) && t.frames.is_none_or(|n| n * 5 >= longest * 2))
        .collect();
    full.iter().find(|t| !is_sdh(t)).or(full.first()).copied()
}

fn partial_subs<'a>(list: &'a [Track], lang: &str) -> Option<&'a Track> {
    let mut mine = list.iter().filter(|t| lang_of(t) == Some(lang) && is_partial(t));
    let first = mine.next()?;
    Some(if first.forced { first } else { mine.find(|t| t.forced).unwrap_or(first) })
}

pub type Pairs = Vec<(String, String)>;

fn value<'a>(choice: &'a Pairs, key: &str) -> Option<&'a str> {
    choice.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

/// Choix « par langue » (« al=en&sl=fr », envoyé pour un épisode ou un film pas encore
/// téléchargé) → pistes précises de ce fichier. VLC prendrait sinon la première piste
/// française venue, souvent celle des seuls passages étrangers.
/// `sl` : « fr » ou « en » (complets), « off » (selon la langue de l'audio), « none » (aucun).
pub fn resolve(info: &Info, choice: &Pairs) -> Pairs {
    let Some(want) = value(choice, "al") else {
        return choice.clone();
    };
    let sl = value(choice, "sl").unwrap_or("off");
    let lang = if sl == "en" { "en" } else { "fr" };
    let full = || {
        full_subs(&info.subs, lang)
            .map(|t| ("s", t.n.to_string()))
            .or_else(|| full_subs(&info.external, lang).map(|t| ("sx", t.n.to_string())))
    };
    let partial = || {
        partial_subs(&info.subs, lang)
            .map(|t| ("s", t.n.to_string()))
            .or_else(|| partial_subs(&info.external, lang).map(|t| ("sx", t.n.to_string())))
    };
    let mut out: Vec<(&str, String)> = Vec::new();
    if info.audio.is_empty() {
        // Format dont les pistes ne se lisent pas : au moins le bon fichier de sous-titres.
        let Some(subs) = full().filter(|_| sl == "fr" || sl == "en") else {
            return choice.clone();
        };
        out.push(("al", want.to_string()));
        out.push(subs);
    } else {
        let audio_in = |lang: &str| info.audio.iter().find(|t| lang_of(t) == Some(lang));
        let other = if want == "fr" { "en" } else { "fr" };
        let known = audio_in(want).or_else(|| audio_in(other));
        let audio = known.or_else(|| info.audio.iter().find(|t| t.default)).or(info.audio.first());
        if let Some(t) = audio {
            out.push(("a", t.n.to_string()));
        }
        let french = known.is_some_and(|t| lang_of(t) == Some("fr"));
        let subs = match (sl, french) {
            ("none", _) => None,
            // Français demandé et trouvé : comme demandé (rien, ou les complets).
            ("off", true) if want == "fr" => None,
            // VO demandée mais absente : seulement les passages étrangers.
            (_, true) if want != "fr" => partial(),
            // VO : les complets, sinon mieux vaut des partiels que rien.
            _ => full().or_else(partial),
        };
        out.push(subs.unwrap_or(("s", "off".to_string())));
    }
    out.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}

/// L'inverse, pour l'épisode suivant dont les pistes peuvent être rangées autrement.
/// `audio`, `subs` : rangs changés à la main pendant l'épisode (-1 : sous-titres coupés).
pub fn by_language(info: &Info, asked: &Pairs, audio: Option<usize>, subs: Option<i64>) -> Pairs {
    let exact = |key: &str| value(asked, key).and_then(|v| v.parse::<usize>().ok());
    let spoken = audio
        .or_else(|| exact("a"))
        .and_then(|n| info.audio.get(n))
        .map(|t| lang_of(t).unwrap_or("en"))
        .or_else(|| value(asked, "al"))
        .unwrap_or("en")
        .to_string();
    let read = match subs {
        Some(n) if n < 0 => Some("none"),
        Some(n) => info.subs.get(n as usize).map(|t| if lang_of(t) == Some("en") { "en" } else { "fr" }),
        // Langue changée sans toucher aux sous-titres : la règle habituelle.
        None if audio.is_some() => None,
        None => value(asked, "sl"),
    };
    let read = read.unwrap_or(if spoken == "fr" { "off" } else { "fr" }).to_string();
    vec![("al".into(), spoken), ("sl".into(), read)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(n: usize, lang: &str, name: &str) -> Track {
        Track { n, lang: lang.into(), name: name.into(), ..Default::default() }
    }
    fn info(audio: Vec<Track>, subs: Vec<Track>) -> Info {
        Info { status: "ok".into(), audio, subs, external: Vec::new() }
    }
    fn pairs(text: &str) -> Pairs {
        text.split('&').filter_map(|p| p.split_once('=')).map(|(k, v)| (k.into(), v.into())).collect()
    }
    fn text(p: &Pairs) -> String {
        p.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&")
    }

    #[test]
    fn episode_en_vo_sous_titres_complets_avant_les_forces() {
        let both = vec![t(0, "fre", ""), t(1, "eng", "")];
        let forced = Track { forced: true, ..t(0, "fre", "") };
        let vo = pairs("al=en&sl=fr");
        let i = info(both.clone(), vec![forced.clone(), t(1, "fre", "")]);
        assert_eq!(text(&resolve(&i, &vo)), "a=1&s=1");
        // « Forcé » écrit seulement dans le nom.
        let i = info(both.clone(), vec![t(0, "fre", "FR Forced"), t(1, "fre", "FR Full")]);
        assert_eq!(text(&resolve(&i, &vo)), "a=1&s=1");
        // Rien ne le dit, mais la première est bien plus courte.
        let lines = |n, frames| Track { frames: Some(frames), ..t(n, "fre", "") };
        let i = info(both.clone(), vec![lines(0, 12), lines(1, 640)]);
        assert_eq!(text(&resolve(&i, &vo)), "a=1&s=1");
        // Malentendants : seulement s'il n'y a pas mieux.
        let i = info(both.clone(), vec![t(0, "fre", "SDH"), t(1, "fre", "")]);
        assert_eq!(text(&resolve(&i, &vo)), "a=1&s=1");
        let i = info(both.clone(), vec![forced.clone(), t(1, "fre", "Malentendants")]);
        assert_eq!(text(&resolve(&i, &vo)), "a=1&s=1");
        // Que des partiels : mieux que rien.
        let i = info(both, vec![forced]);
        assert_eq!(text(&resolve(&i, &vo)), "a=1&s=0");
    }

    #[test]
    fn francais_et_replis() {
        let forced = Track { forced: true, ..t(0, "fre", "") };
        let subs = vec![forced, t(1, "fre", "")];
        let i = info(vec![t(0, "eng", ""), t(1, "fre", "")], subs.clone());
        assert_eq!(text(&resolve(&i, &pairs("al=fr&sl=off"))), "a=1&s=off");
        assert_eq!(text(&resolve(&i, &pairs("al=en&sl=none"))), "a=0&s=off");
        assert_eq!(text(&resolve(&i, &pairs("al=fr&sl=fr"))), "a=1&s=1");
        // Pas de VO : français, passages étrangers seulement.
        let i = info(vec![t(0, "fre", "")], subs.clone());
        assert_eq!(text(&resolve(&i, &pairs("al=en&sl=fr"))), "a=0&s=0");
        // Pas de français : VO sous-titrée. Langue inconnue (japonais) : pareil.
        let i = info(vec![t(0, "jpn", "")], subs);
        assert_eq!(text(&resolve(&i, &pairs("al=fr&sl=off"))), "a=0&s=1");
        // Un choix précis n'est jamais touché ; un format illisible garde la langue.
        assert_eq!(text(&resolve(&i, &pairs("a=0&s=0"))), "a=0&s=0");
        assert_eq!(text(&resolve(&Info::with_status("unknown"), &pairs("al=en&sl=fr"))), "al=en&sl=fr");
        let aside = Info { external: vec![Track { forced: true, ..t(0, "fre", "") }, t(1, "fre", "")], ..Info::with_status("unknown") };
        assert_eq!(text(&resolve(&aside, &pairs("al=en&sl=fr"))), "al=en&sx=1");
    }

    #[test]
    fn langue_gardee_pour_l_episode_suivant() {
        let i = info(vec![t(0, "eng", ""), t(1, "fre", "")], vec![t(0, "fre", ""), t(1, "eng", "")]);
        let asked = pairs("al=en&sl=fr&ep=1");
        assert_eq!(text(&by_language(&i, &asked, None, None)), "al=en&sl=fr");
        assert_eq!(text(&by_language(&i, &asked, Some(1), None)), "al=fr&sl=off");
        assert_eq!(text(&by_language(&i, &asked, None, Some(-1))), "al=en&sl=none");
        assert_eq!(text(&by_language(&i, &asked, None, Some(1))), "al=en&sl=en");
        assert_eq!(text(&by_language(&i, &pairs("a=1&s=off"), None, None)), "al=fr&sl=off");
    }

    /// Bloc MKV : identifiant, taille sur 8 octets, contenu.
    fn block(id: u32, content: &[u8]) -> Vec<u8> {
        let bytes = id.to_be_bytes();
        let mut out = bytes[bytes.iter().position(|b| *b != 0).unwrap()..].to_vec();
        out.extend((0x0100_0000_0000_0000u64 | content.len() as u64).to_be_bytes());
        out.extend(content);
        out
    }

    #[test]
    fn lignes_de_sous_titres_lues_en_fin_de_fichier() {
        let track = |uid: u8, kind: u8, lang: &str| {
            block(ID_ENTRY, &[block(ID_UID, &[uid]), block(ID_TYPE, &[kind]), block(ID_LANG, lang.as_bytes())].concat())
        };
        let stats = |uid: u8, lines: &str| {
            let simple = [block(ID_TAG_NAME, b"NUMBER_OF_FRAMES"), block(ID_TAG_TEXT, lines.as_bytes())].concat();
            block(ID_TAG, &[block(ID_TARGETS, &block(ID_TARGET_TRACK, &[uid])), block(ID_SIMPLE_TAG, &simple)].concat())
        };
        let tracks = block(ID_TRACKS, &[track(7, 2, "eng"), track(8, 0x11, "fre"), track(9, 0x11, "fre")].concat());
        let tags = block(ID_TAGS, &[stats(8, "14"), stats(9, "702")].concat());
        let seek = |at: u64| {
            block(ID_SEEKHEAD, &block(ID_SEEK, &[block(ID_SEEKID, &ID_TAGS.to_be_bytes()), block(ID_SEEKPOS, &at.to_be_bytes())].concat()))
        };
        let filler = block(ID_CLUSTER, &[0; 500]);
        let at = seek(0).len() + tracks.len() + filler.len();
        let film = [block(0x1A45_DFA3, &[]), block(ID_SEGMENT, &[seek(at as u64), tracks, filler, tags].concat())].concat();
        let path = std::env::temp_dir().join(format!("medflix-pistes-{}.mkv", std::process::id()));
        std::fs::write(&path, film).unwrap();
        let read = super::read(&path.to_string_lossy());
        let _ = std::fs::remove_file(&path);
        assert_eq!(read.subs.iter().map(|t| t.frames).collect::<Vec<_>>(), [Some(14), Some(702)]);
        assert_eq!(text(&resolve(&read, &pairs("al=en&sl=fr"))), "a=0&s=1");
    }
}
