//! Spielstände finden, sichern, gemeinsam ändern und wiederherstellen.

use crate::Res;
use crate::save::{self, Identity, Name};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

const LIST: &str = "SaveGameList.sav";
const BACKUPS: &str = "NameChangerBackups";

#[derive(Debug, Clone)]
pub struct Character {
    pub dir: PathBuf,
    /// Nummer aus dem Dateinamen: `HL-<Nummer>-<Platz>.sav`
    pub number: String,
    pub identity: Identity,
    pub name: Name,
    pub menu_name: String,
    pub files: Vec<PathBuf>,
}

/// Mögliche `SaveGames`-Ordner (Steam/Epic schreiben je nach Version mit oder ohne Leerzeichen).
pub fn default_roots() -> Vec<PathBuf> {
    let Some(local) = std::env::var_os("LOCALAPPDATA") else {
        return Vec::new();
    };
    ["Hogwarts Legacy", "HogwartsLegacy"]
        .iter()
        .map(|n| Path::new(&local).join(n).join("Saved").join("SaveGames"))
        .filter(|p| p.is_dir())
        .collect()
}

fn slot(path: &Path) -> Option<(String, String)> {
    let name = path.file_name()?.to_str()?;
    let (number, slot) = name.strip_suffix(".sav")?.strip_prefix("HL-")?.split_once('-')?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    (digits(number) && digits(slot)).then(|| (number.to_owned(), slot.to_owned()))
}

fn modified(p: &Path) -> SystemTime {
    fs::metadata(p).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH)
}

fn entries(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    v.sort();
    v
}

/// Sucht in `root` und dessen direkten Unterordnern. Liefert Charaktere und lesbare Warnungen.
pub fn find(root: &Path) -> (Vec<Character>, Vec<String>) {
    let mut dirs = vec![root.to_path_buf()];
    dirs.extend(entries(root).into_iter().filter(|p| p.is_dir()));
    let (mut found, mut problems) = (Vec::new(), Vec::new());
    for dir in dirs {
        let mut groups: Vec<(String, Vec<PathBuf>)> = Vec::new();
        for file in entries(&dir) {
            let Some((number, _)) = slot(&file) else {
                continue;
            };
            match groups.iter_mut().find(|g| g.0 == number) {
                Some(g) => g.1.push(file),
                None => groups.push((number, vec![file])),
            }
        }
        for (number, files) in groups {
            // Der neueste Spielstand bestimmt, welcher Name angezeigt wird.
            let newest = files.iter().max_by_key(|p| modified(p)).unwrap();
            match read_file(newest).and_then(|d| save::read(&d)) {
                Ok(i) => found.push(Character {
                    dir: dir.clone(),
                    number,
                    identity: i.identity,
                    name: i.name,
                    menu_name: i.menu_name,
                    files,
                }),
                Err(e) => problems.push(format!("{}: {e}", newest.display())),
            }
        }
    }
    (found, problems)
}

fn read_file(p: &Path) -> Res<Vec<u8>> {
    fs::read(p).map_err(|e| format!("{} kann nicht gelesen werden: {e}", p.display()))
}

/// Schreibt erst eine temporäre Datei daneben und tauscht sie dann aus.
fn replace(path: &Path, data: &[u8]) -> Res<()> {
    let tmp = path.with_extension("sav.tmp");
    let write = || -> std::io::Result<()> {
        use std::io::Write;
        let mut f = fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    };
    write().map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("{} kann nicht geschrieben werden: {e}", path.display())
    })
}

/// Tauscht alle Dateien aus; schlägt eine fehl, werden die bereits geänderten zurückgesetzt.
fn replace_all(changes: &[(PathBuf, Vec<u8>, Vec<u8>)]) -> Res<()> {
    for (i, (path, old, new)) in changes.iter().enumerate() {
        let step = match fs::read(path) {
            Ok(now) if now == *old => replace(path, new),
            _ => Err(format!("{} wurde gerade von einem anderen Programm geändert", path.display())),
        };
        if let Err(e) = step {
            let failed: Vec<String> = changes[..i].iter().filter_map(|(p, old, _)| replace(p, old).err()).collect();
            return Err(if failed.is_empty() {
                format!("{e}. Alle Dateien wurden auf den alten Stand zurückgesetzt.")
            } else {
                format!(
                    "{e}. Zurücksetzen fehlgeschlagen, bitte die Sicherung verwenden: {}",
                    failed.join("; ")
                )
            });
        }
    }
    Ok(())
}

fn backup_root(dir: &Path) -> PathBuf {
    // Außerhalb von „SaveGames“, damit weder Spiel noch Cloud-Sync die Kopien sehen.
    let user = dir.file_name().unwrap_or_default();
    match dir
        .ancestors()
        .find(|a| a.file_name().is_some_and(|n| n == "SaveGames"))
        .and_then(Path::parent)
    {
        Some(saved) => saved.join(BACKUPS).join(user),
        None => dir.join(BACKUPS),
    }
}

fn backup(dir: &Path, files: &[(PathBuf, Vec<u8>)]) -> Res<PathBuf> {
    let secs = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let err = |e: std::io::Error| format!("Sicherung fehlgeschlagen, es wurde nichts geändert: {e}");
    let root = backup_root(dir);
    fs::create_dir_all(&root).map_err(err)?;
    let mut n = 0;
    let target = loop {
        let name = if n == 0 { format!("{secs}") } else { format!("{secs}-{n}") };
        match fs::create_dir(root.join(&name)) {
            Ok(()) => break root.join(name),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < 100 => n += 1,
            Err(e) => return Err(err(e)),
        }
    };
    for (path, data) in files {
        let copy = target.join(path.file_name().unwrap_or_default());
        fs::write(&copy, data).map_err(err)?;
        if fs::read(&copy).map_err(err)? != *data {
            return Err("Sicherung fehlgeschlagen, es wurde nichts geändert".into());
        }
    }
    Ok(target)
}

#[derive(Debug)]
pub struct Report {
    pub changed: usize,
    pub backup: PathBuf,
}

/// Ändert den Namen in allen Spielständen des Charakters und in der Liste des Hauptmenüs.
pub fn rename(c: &Character, name: &Name) -> Res<Report> {
    let mut changes = Vec::new();
    // Neu einlesen: Das Spiel kann inzwischen weitere Spielstände angelegt haben.
    for path in entries(&c.dir) {
        if slot(&path).is_none_or(|(n, _)| n != c.number) {
            continue;
        }
        let old = read_file(&path)?;
        let label = |e: String| format!("{}: {e}", path.file_name().unwrap_or_default().to_string_lossy());
        if save::read(&old).map_err(label)?.identity != c.identity {
            return Err(label("gehört zu einem anderen Charakter. Bitte die Liste neu laden.".into()));
        }
        let new = save::rename(&old, name).map_err(label)?;
        changes.push((path, old, new));
    }
    let changed = changes.len();
    if changed == 0 {
        return Err("Es wurden keine Spielstände gefunden. Bitte die Liste neu laden.".into());
    }
    let list = c.dir.join(LIST);
    if list.is_file() {
        let old = read_file(&list)?;
        let new = save::rename_in_list(&old, &c.identity, name)?;
        changes.push((list, old, new));
    }
    let originals: Vec<_> = changes.iter().map(|(p, old, _)| (p.clone(), old.clone())).collect();
    let backup = backup(&c.dir, &originals)?;
    replace_all(&changes)?;
    Ok(Report { changed, backup })
}

/// Neueste Sicherung zu einem Spielstand-Ordner.
pub fn latest_backup(dir: &Path) -> Option<PathBuf> {
    let key = |p: &PathBuf| -> Option<(u64, u32)> {
        let n = p.file_name()?.to_str()?;
        let (a, b) = n.split_once('-').unwrap_or((n, "0"));
        Some((a.parse().ok()?, b.parse().ok()?))
    };
    entries(&backup_root(dir))
        .into_iter()
        .filter(|p| p.is_dir() && key(p).is_some())
        .max_by_key(key)
}

/// Spielt eine Sicherung zurück. Der aktuelle Stand wird vorher selbst gesichert.
pub fn restore(dir: &Path, from: &Path) -> Res<Report> {
    let mut changes = Vec::new();
    for copy in entries(from) {
        let Some(name) = copy.file_name().filter(|_| copy.extension().is_some_and(|e| e == "sav")) else {
            continue;
        };
        let target = dir.join(name);
        let new = read_file(&copy)?;
        let old = if target.exists() { read_file(&target)? } else { new.clone() };
        if !target.exists() {
            replace(&target, &new)?;
        }
        changes.push((target, old, new));
    }
    if changes.is_empty() {
        return Err("Die Sicherung ist leer".into());
    }
    let originals: Vec<_> = changes.iter().map(|(p, old, _)| (p.clone(), old.clone())).collect();
    let backup = backup(dir, &originals)?;
    replace_all(&changes)?;
    Ok(Report {
        changed: changes.len(),
        backup,
    })
}

/// Läuft das Spiel gerade? Es würde die Änderungen sonst wieder überschreiben.
pub fn game_running() -> bool {
    let mut cmd = Command::new("tasklist");
    cmd.args(["/FO", "CSV", "/NH"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // kein Konsolenfenster
    }
    cmd.output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).to_lowercase().contains("hogwartslegacy.exe"))
}
