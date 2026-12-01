//! Contrôles des chemins. Le site n'est pas considéré comme fiable :
//! seule une vidéo située dans le dossier choisi sur ce PC peut être ouverte.
//! Les chemins sont traités comme des chemins Windows, quel que soit le système (tests compris).

const VIDEO_EXT: &[&str] = &[
    "mkv", "mp4", "avi", "mov", "wmv", "flv", "webm", "m4v", "mpg", "mpeg", "ts", "m2ts", "vob",
    "divx", "ogm", "rmvb",
];

pub fn is_video(name: &str) -> bool {
    match name.rsplit_once('.') {
        Some((_, ext)) => VIDEO_EXT.iter().any(|e| e.eq_ignore_ascii_case(ext)),
        None => false,
    }
}

/// Décodage « %XX » strict, comme decodeURIComponent : la moindre erreur invalide tout.
fn decode(part: &str) -> Option<String> {
    let bytes = part.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = part.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Ce qui suit « vlc://file:// » (le navigateur peut retirer le « : » après « file »).
fn vlc_body(url: &str) -> Option<&str> {
    let lower = url.to_ascii_lowercase();
    let start = if lower.starts_with("vlc://file:///") || lower.starts_with("vlc://file://") {
        "vlc://file://".len()
    } else if lower.starts_with("vlc://file//") {
        "vlc://file//".len()
    } else {
        return None;
    };
    let body = &url[start..];
    if body.is_empty() {
        None
    } else {
        Some(body)
    }
}

fn is_drive(p: &str) -> bool {
    let b = p.as_bytes();
    b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
}

/// Lien vlc:// vers chemin Windows ; None si le lien est douteux.
pub fn parse_vlc_url(url: &str) -> Option<String> {
    let body = vlc_body(url)?;
    let mut parts = body.split('/').map(decode).collect::<Option<Vec<_>>>()?;
    let local = parts.first().map(|p| p.is_empty()).unwrap_or(false);
    if local {
        parts.remove(0);
    }
    for (i, p) in parts.iter().enumerate() {
        let bad_char = p.chars().any(|c| c == '\\' || c == '/' || c == '\0');
        let bad_colon = p.contains(':') && !(local && i == 0 && is_drive(p));
        if p.is_empty() || p == "." || p == ".." || bad_char || bad_colon {
            return None;
        }
    }
    if local {
        if parts.first().map(|p| is_drive(p)).unwrap_or(false) {
            Some(parts.join("\\"))
        } else {
            None
        }
    } else {
        Some(format!("\\\\{}", parts.join("\\")))
    }
}

/// Dernier élément du lien (le nom du film), même si le début du chemin est faux.
pub fn file_name_from_vlc_url(url: &str) -> Option<String> {
    let body = vlc_body(url)?;
    let name = decode(body.rsplit('/').next()?)?;
    let forbidden = name.chars().any(|c| "\\/:*?\"<>|\0".contains(c));
    if is_video(&name) && !forbidden {
        Some(name)
    } else {
        None
    }
}

/// Chemin Windows absolu découpé : (racine en minuscules, éléments). None si relatif.
fn split_win(path: &str) -> Option<(String, Vec<String>)> {
    let p = path.replace('/', "\\");
    let (root, rest) = if let Some(unc) = p.strip_prefix("\\\\") {
        let mut it = unc.split('\\').filter(|s| !s.is_empty());
        let server = it.next()?;
        let share = it.next()?;
        (
            format!("\\\\{}\\{}", server, share).to_lowercase(),
            it.collect::<Vec<_>>().join("\\"),
        )
    } else if p.len() >= 2 && is_drive(&p[..2]) {
        (p[..2].to_lowercase(), p[2..].to_string())
    } else {
        return None;
    };
    let mut parts: Vec<String> = Vec::new();
    for part in rest.split('\\') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other.to_string()),
        }
    }
    Some((root, parts))
}

/// Vrai si le fichier est une vidéo située à l'intérieur du dossier autorisé.
pub fn is_allowed(root: &str, file: &str) -> bool {
    if root.is_empty() || file.is_empty() || !is_video(file) {
        return false;
    }
    let (Some((r_root, r_parts)), Some((f_root, f_parts))) = (split_win(root), split_win(file))
    else {
        return false;
    };
    r_root == f_root
        && f_parts.len() > r_parts.len()
        && r_parts
            .iter()
            .zip(&f_parts)
            .all(|(a, b)| a.to_lowercase() == b.to_lowercase())
}

/// Le nom seul doit désigner une vidéo du dossier, sans remonter ni descendre.
pub fn is_allowed_name(root: &str, name: &str) -> bool {
    !name.contains(['\\', '/'])
        && is_allowed(
            root,
            &format!("{}\\{}", root.trim_end_matches(['\\', '/']), name),
        )
}

/// Chemin affiché par rapport au dossier choisi.
pub fn relative(root: &str, file: &str) -> String {
    let r = root.trim_end_matches(['\\', '/']);
    match file.get(..r.len()) {
        Some(head) if head.eq_ignore_ascii_case(r) => {
            file[r.len()..].trim_start_matches(['\\', '/']).to_string()
        }
        _ => file.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ROOT: &str = "C:\\Users\\install\\OneDrive - X\\6 - VID";
    const LINK: &str =
        "C:/Users/install/OneDrive%20-%20X/6%20-%20VID/%5B%20FILMS%20%5D/Am%C3%A9lie%20%231.mkv";

    #[test]
    fn liens_avec_et_sans_les_deux_points() {
        let want = format!("{ROOT}\\[ FILMS ]\\Amélie #1.mkv");
        assert_eq!(
            parse_vlc_url(&format!("vlc://file:///{LINK}")),
            Some(want.clone())
        );
        assert_eq!(
            parse_vlc_url(&format!("vlc://file///{LINK}")),
            Some(want.clone())
        );
        assert!(is_allowed(ROOT, &want));
        assert_eq!(
            file_name_from_vlc_url(&format!("vlc://file:///{LINK}")).as_deref(),
            Some("Amélie #1.mkv")
        );
    }

    #[test]
    fn chemin_reseau() {
        let f = parse_vlc_url("vlc://file://nas/films/a.mp4").unwrap();
        assert_eq!(f, "\\\\nas\\films\\a.mp4");
        assert!(is_allowed("\\\\nas\\films", &f));
        assert!(!is_allowed(ROOT, &f));
    }

    #[test]
    fn refus() {
        assert!(!is_allowed(ROOT, &format!("{ROOT}\\virus.exe")));
        assert!(!is_allowed(ROOT, &format!("{ROOT}\\film.mkv.lnk")));
        assert!(!is_allowed(ROOT, "C:\\Autre\\a.mkv"));
        assert!(!is_allowed(ROOT, &format!("{ROOT} bis\\a.mkv")));
        assert!(!is_allowed(ROOT, "D:\\a.mkv"));
        assert!(!is_allowed(ROOT, &format!("{ROOT}\\..\\a.mkv")));
        for bad in [
            "vlc://https://x.com/a.mkv",
            "vlc://file:///C:/a/%2E%2E/b.mkv",
            "vlc://file:///C:/a%5C..%5Cb.mkv",
            "vlc://file:///C:/virus.exe%3Ax.mkv",
            "vlc://file:///C:/%ZZ.mkv",
        ] {
            assert_eq!(parse_vlc_url(bad), None, "{bad}");
        }
    }

    #[test]
    fn majuscules_et_noms() {
        assert!(is_allowed("c:\\films", "C:\\FILMS\\Sous\\a.MKV"));
        assert!(is_allowed_name(ROOT, "a.mkv"));
        assert!(!is_allowed_name(ROOT, "..\\a.mkv"));
        assert_eq!(relative(ROOT, &format!("{ROOT}\\x\\a.mkv")), "x\\a.mkv");
    }
}
