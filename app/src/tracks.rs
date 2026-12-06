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
    for _ in 0..64 {
        let pos = f.stream_position().ok()?;
        if seg_end.is_some_and(|e| pos >= e) {
            break;
        }
        let Some(id) = read_id(f) else { break };
        let Some(size) = read_size(f)? else { break };
        match id {
            ID_TRACKS => return Some(mkv_tracks(&read_bytes(f, size)?)),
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
    let at = tracks_at?;
    f.seek(SeekFrom::Start(seg_start + at)).ok()?;
    if read_id(f)? != ID_TRACKS {
        return None;
    }
    let size = read_size(f)??;
    Some(mkv_tracks(&read_bytes(f, size)?))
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
