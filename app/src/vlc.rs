//! Lecteur vidéo : le VLC installé sur le PC s'il existe, sinon une copie « portable »
//! que Medflix prend sur le site officiel de VideoLAN et garde à jour tout seul.
//!
//! Une version = un dossier (`3.0.24/`) : la nouvelle s'installe à côté de l'ancienne,
//! qui reste utilisable tant que tout n'est pas vérifié et déplié.

use crate::net;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64};

/// Dépôt officiel. `last/win64/` montre toujours la dernière version publiée.
pub const SOURCE: &str = "https://download.videolan.org/pub/videolan/vlc/";
/// Seule la branche 3 est suivie : les options de lancement peuvent changer dans VLC 4.
const BRANCH: u32 = 3;
const MAX_ZIP: u64 = 400 * 1_048_576;
const MAX_UNPACKED: u64 = 1_500 * 1_048_576;
/// Notre copie ne pose aucune question et ne propose pas ses mises à jour : on s'en charge.
pub const OWN_ARGS: [&str; 3] = [
    "--no-qt-privacy-ask",
    "--no-qt-updates-notif",
    "--no-metadata-network-access",
];

/// Avancement de la préparation, lu par la lecture d'un film qui attend le lecteur.
#[derive(Default)]
pub struct Progress {
    pub running: AtomicBool,
    pub bytes: AtomicU64,
    pub total: AtomicU64,
}

/// VLC déjà installé sur le PC : on l'utilise sans jamais y toucher.
pub fn system() -> Option<PathBuf> {
    ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"]
        .iter()
        .filter_map(|v| std::env::var(v).ok())
        .map(|dir| PathBuf::from(dir).join("VideoLAN").join("VLC").join("vlc.exe"))
        .find(|exe| exe.exists())
}

/// Moteur de lecture utilisable par Medflix : une DLL 64 bits comme lui. Un VLC 32 bits
/// (fréquent sur les vieux PC) s'ouvre très bien tout seul, mais pas à l'intérieur.
pub fn has_engine(dir: &Path) -> bool {
    use std::io::Read;
    let mut head = Vec::new();
    let read = std::fs::File::open(dir.join("libvlc.dll")).and_then(|f| f.take(4096).read_to_end(&mut head));
    read.is_ok() && is_64_bits(&head)
}

/// En-tête d'un programme Windows : « MZ », puis à l'adresse 0x3C celle de « PE », puis la machine.
fn is_64_bits(head: &[u8]) -> bool {
    let Some(at) = head.get(0x3c..0x40).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize) else {
        return false;
    };
    head.starts_with(b"MZ") && head.get(at..at.saturating_add(6)) == Some(b"PE\0\0\x64\x86")
}

/// « 3.0.24 » → [3, 0, 24] ; None si ce n'est pas un numéro de version.
fn version(text: &str) -> Option<Vec<u32>> {
    let parts: Option<Vec<u32>> = text.split('.').map(|p| p.parse().ok()).collect();
    parts.filter(|p| p.len() >= 2)
}

/// Notre copie la plus récente : numéro de version et programme.
pub fn own(dir: &Path) -> Option<(String, PathBuf)> {
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let exe = e.path().join("vlc.exe");
            Some((version(&name)?, name, exe))
        })
        .filter(|(_, _, exe)| exe.is_file())
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, name, exe)| (name, exe))
}

/// Dernière version annoncée par la page du dépôt (« vlc-3.0.24-win64.zip »).
fn latest(page: &str) -> Option<String> {
    page.split("vlc-")
        .filter_map(|rest| rest.split_once("-win64.zip\"").map(|(v, _)| v))
        .filter_map(|v| version(v).map(|n| (n, v)))
        .filter(|(n, _)| n[0] == BRANCH)
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, v)| v.to_string())
}

/// Empreinte officielle du fichier : « <64 chiffres hexadécimaux> *vlc-….zip ».
fn checksum(text: &str, file: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let mut words = line.split_whitespace();
        let sum = words.next()?.to_ascii_lowercase();
        let name = words.next()?.trim_start_matches('*');
        (name == file && sum.len() == 64 && sum.bytes().all(|b| b.is_ascii_hexdigit())).then_some(sum)
    })
}

/// Déplie l'archive dans `dest`, sans son dossier de tête (« vlc-3.0.24/ »).
fn unpack(zip: &Path, dest: &Path) -> Result<(), String> {
    let file = std::fs::File::open(zip).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    let mut size = 0u64;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        // Refuse tout chemin qui sortirait du dossier.
        let inside = entry.enclosed_name().ok_or("archive inattendue")?;
        let inside: PathBuf = inside.components().skip(1).collect();
        if inside.as_os_str().is_empty() {
            continue;
        }
        let target = dest.join(inside);
        if entry.is_dir() {
            std::fs::create_dir_all(&target).map_err(|e| e.to_string())?;
            continue;
        }
        size += entry.size();
        if size > MAX_UNPACKED {
            return Err("archive trop grosse".into());
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut out = std::fs::File::create(&target).map_err(|e| e.to_string())?;
        std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn hidden(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(command, 0x0800_0000); // sans fenêtre noire
    command
}

/// Supprime les restes : téléchargements coupés et versions dépassées. Un VLC encore ouvert
/// bloque le changement de nom de son dossier : on le laisse alors entier pour la prochaine fois.
pub fn clean(dir: &Path) {
    let keep = own(dir).map(|(v, _)| v);
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if Some(&name) == keep.as_ref() {
            continue;
        }
        let path = entry.path();
        if version(&name).is_some() {
            let old = dir.join(format!("{name}.ancien"));
            if std::fs::rename(&path, &old).is_ok() {
                let _ = std::fs::remove_dir_all(&old);
            }
        } else if name.ends_with(".ancien") || name.ends_with(".tmp") {
            let _ = std::fs::remove_dir_all(&path);
        } else if name.ends_with(".part") {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// Prend la dernière version si elle est plus récente que la nôtre. Vrai si une copie a été posée.
pub async fn refresh(source: &str, dir: &Path, progress: &Progress) -> Result<bool, String> {
    let client = net::client(source.starts_with("https://"))?;
    let page = net::text(&client, &format!("{source}last/win64/")).await?;
    let wanted = latest(&page).ok_or("aucune version de VLC trouvée")?;
    if own(dir).is_some_and(|(have, _)| version(&have) >= version(&wanted)) {
        return Ok(false);
    }

    let file = format!("vlc-{wanted}-win64.zip");
    let base = format!("{source}{wanted}/win64/{file}");
    let sums = net::text(&client, &format!("{base}.sha256")).await?;
    let expected = checksum(&sums, &file).ok_or("empreinte de VLC introuvable")?;

    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let part = dir.join(format!("{file}.part"));
    let result = async {
        let got = net::download(&client, &base, &part, MAX_ZIP, &progress.bytes, &progress.total).await?;
        if got != expected {
            return Err("le fichier de VLC reçu est abîmé".to_string());
        }
        install(&part, dir, &wanted)
    }
    .await;
    let _ = std::fs::remove_file(&part);
    result.map(|()| true)
}

/// Déplie à part puis met en place d'un coup : jamais de copie à moitié prête.
fn install(zip: &Path, dir: &Path, wanted: &str) -> Result<(), String> {
    let work = dir.join(format!("{wanted}.tmp"));
    let _ = std::fs::remove_dir_all(&work);
    let done = unpack(zip, &work).and_then(|()| {
        if !work.join("vlc.exe").is_file() {
            return Err("vlc.exe absent de l'archive".into());
        }
        // Liste des modules préparée d'avance, comme le fait l'installateur de VLC :
        // sans elle, chaque lancement est plus lent. Facultatif.
        let tool = work.join("vlc-cache-gen.exe");
        if cfg!(windows) && tool.is_file() {
            let _ = hidden(Command::new(tool).arg(work.join("plugins"))).status();
        }
        let target = dir.join(wanted);
        let _ = std::fs::remove_dir_all(&target); // reste sans vlc.exe d'une copie abîmée
        std::fs::rename(&work, &target).map_err(|e| e.to_string())
    });
    if done.is_err() {
        let _ = std::fs::remove_dir_all(&work);
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("medflix-vlc-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn archive(files: &[&str]) -> Vec<u8> {
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        for f in files {
            z.start_file(*f, options).unwrap();
            z.write_all(f.as_bytes()).unwrap();
        }
        z.finish().unwrap().into_inner()
    }

    fn sum(data: &[u8]) -> String {
        Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
    }

    type Pages = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

    /// Petit serveur local qui imite le dépôt de VideoLAN.
    fn serve(pages: Pages) -> String {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/vlc/", server.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in server.incoming().flatten() {
                let mut reader = BufReader::new(stream);
                let mut first = String::new();
                let _ = reader.read_line(&mut first);
                let mut line = String::new();
                while reader.read_line(&mut line).is_ok_and(|n| n > 2) {
                    line.clear();
                }
                let path = first.split(' ').nth(1).unwrap_or("").to_string();
                let body = pages.lock().unwrap().iter().find(|(p, _)| *p == path).map(|(_, b)| b.clone());
                let (status, body) = match body {
                    Some(b) => ("200 OK", b),
                    None => ("404 Not Found", Vec::new()),
                };
                let mut out = reader.into_inner();
                let _ = write!(out, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = out.write_all(&body);
            }
        });
        base
    }

    fn publish(pages: &Pages, v: &str, zip: Vec<u8>, sha: String) {
        *pages.lock().unwrap() = vec![
            ("/vlc/last/win64/".into(), format!("<a href=\"vlc-{v}-win64.zip\">vlc-{v}-win64.zip</a> <a href=\"vlc-{v}-win64.zip.sha256\">").into_bytes()),
            (format!("/vlc/{v}/win64/vlc-{v}-win64.zip"), zip),
            (format!("/vlc/{v}/win64/vlc-{v}-win64.zip.sha256"), format!("{sha} *vlc-{v}-win64.zip\n").into_bytes()),
        ];
    }

    fn run(base: &str, dir: &Path) -> Result<bool, String> {
        tauri::async_runtime::block_on(refresh(base, dir, &Progress::default()))
    }

    #[test]
    fn versions_et_empreintes() {
        let page = r#"<a href="vlc-3.0.9-win64.zip">a</a><a href="vlc-3.0.24-win64.zip">b</a>
            <a href="vlc-3.0.99-win64-debugsym.7z">c</a><a href="vlc-4.0.0-win64.zip">d</a>"#;
        assert_eq!(latest(page).as_deref(), Some("3.0.24"), "24 > 9, et pas VLC 4");
        assert_eq!(latest("rien"), None);
        let s = "a".repeat(64);
        assert_eq!(checksum(&format!("{s} *x.zip"), "x.zip"), Some(s.clone()));
        assert_eq!(checksum(&format!("{s}  x.zip"), "x.zip"), Some(s.clone()));
        assert_eq!(checksum(&format!("{s} *y.zip"), "x.zip"), None);
        assert_eq!(checksum("abc *x.zip", "x.zip"), None);
    }

    #[test]
    fn premiere_pose_puis_mise_a_jour() {
        let dir = scratch("maj");
        let pages = Pages::default();
        let base = serve(pages.clone());
        let zip = archive(&["vlc-3.0.24/vlc.exe", "vlc-3.0.24/plugins/a.dll"]);
        publish(&pages, "3.0.24", zip.clone(), sum(&zip));
        assert_eq!(own(&dir), None);
        assert_eq!(run(&base, &dir), Ok(true));
        assert_eq!(own(&dir), Some(("3.0.24".into(), dir.join("3.0.24").join("vlc.exe"))));
        assert!(dir.join("3.0.24").join("plugins").join("a.dll").is_file());
        assert_eq!(run(&base, &dir), Ok(false), "déjà à jour");

        // Fichier abîmé, puis archive sans vlc.exe : l'ancienne copie reste en service.
        let zip = archive(&["vlc-3.0.25/vlc.exe"]);
        publish(&pages, "3.0.25", zip.clone(), "0".repeat(64));
        assert!(run(&base, &dir).is_err());
        let empty = archive(&["vlc-3.0.25/lisez-moi.txt"]);
        publish(&pages, "3.0.25", empty.clone(), sum(&empty));
        assert!(run(&base, &dir).is_err());
        assert_eq!(own(&dir).unwrap().0, "3.0.24");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "aucun reste");

        publish(&pages, "3.0.25", zip.clone(), sum(&zip));
        assert_eq!(run(&base, &dir), Ok(true));
        assert_eq!(own(&dir).unwrap().0, "3.0.25");
        clean(&dir);
        assert!(!dir.join("3.0.24").exists() && dir.join("3.0.25").join("vlc.exe").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn moteur_64_bits_reconnu() {
        let dll = |machine: [u8; 2]| {
            let mut d = vec![0u8; 0x100];
            d[..2].copy_from_slice(b"MZ");
            d[0x3c] = 0x80;
            d[0x80..0x84].copy_from_slice(b"PE\0\0");
            d[0x84..0x86].copy_from_slice(&machine);
            d
        };
        assert!(is_64_bits(&dll([0x64, 0x86])));
        assert!(!is_64_bits(&dll([0x4c, 0x01])), "32 bits");
        assert!(!is_64_bits(b"MZ") && !is_64_bits(b"") && !is_64_bits(&[0xff; 0x100]));
        assert!(!has_engine(Path::new("/nulle/part")));
    }

    #[test]
    fn archive_piegee_refusee() {
        let dir = scratch("piege");
        let zip = dir.join("x.zip");
        std::fs::write(&zip, archive(&["vlc/vlc.exe", "../../dehors.txt"])).unwrap();
        assert!(unpack(&zip, &dir.join("sortie")).is_err());
        assert!(!dir.join("dehors.txt").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Vrai VLC, vrai site, vrai Windows : lancé par GitHub (`cargo test -- --ignored`).
    #[test]
    #[ignore = "télécharge VLC"]
    #[cfg(windows)]
    fn vrai_vlc_lit_un_fichier() {
        use std::sync::atomic::Ordering;
        use std::time::Duration;
        let dir = scratch("reel");
        let progress = Progress::default();
        assert_eq!(tauri::async_runtime::block_on(refresh(SOURCE, &dir, &progress)), Ok(true));
        let (v, exe) = own(&dir).unwrap();
        // « ::notice:: » : lisible dans le résumé du robot GitHub.
        let list = dir.join(&v).join("plugins").join("plugins.dat").is_file();
        println!("::notice::VLC {v} posé, {} Mo, liste des modules : {list}", progress.bytes.load(Ordering::Relaxed) / 1_048_576);
        // Une seconde de silence (WAV, 8 kHz mono 8 bits).
        let sound = dir.join("essai.wav");
        let mut wav = b"RIFF".to_vec();
        wav.extend((36u32 + 8000).to_le_bytes());
        wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        wav.extend(8000u32.to_le_bytes());
        wav.extend(8000u32.to_le_bytes());
        wav.extend(b"\x01\0\x08\0data");
        wav.extend(8000u32.to_le_bytes());
        wav.extend(vec![128u8; 8000]);
        std::fs::write(&sound, wav).unwrap();
        // Rend le code de sortie, ou None si VLC tourne encore après 60 s.
        let play = |extra: &[&str]| {
            let mut child = Command::new(&exe)
                .args(["--no-one-instance", "--fullscreen", "--play-and-exit"])
                .args(OWN_ARGS)
                .args(["--intf", "dummy", "--dummy-quiet", "--aout", "dummy"])
                .args(extra)
                .arg(&sound)
                .spawn()
                .unwrap();
            for _ in 0..120 {
                if let Some(status) = child.try_wait().unwrap() {
                    return Some(status.success());
                }
                std::thread::sleep(Duration::from_millis(500));
            }
            let _ = child.kill();
            None
        };
        let (normal, wrong) = (play(&[]), play(&["--medflix-option-bidon"]));
        println!("::notice::lecture : {normal:?}, avec une option inconnue : {wrong:?}");
        assert_eq!(normal, Some(true), "lit le fichier puis se ferme");
        let _ = std::fs::remove_dir_all(dir);
    }
}
