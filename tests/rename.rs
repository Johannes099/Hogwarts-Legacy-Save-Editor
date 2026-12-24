//! Tests mit künstlich erzeugten Spielständen. Echte Spielstände gehören nicht ins Repository.

use hl_name_changer::{
    gvas, profile,
    save::{self, Name},
};
use rusqlite::{Connection, MAIN_DB};
use std::fs;
use std::path::{Path, PathBuf};

fn prop(name: &str, kind: &str, extra: &[u8], value: &[u8]) -> Vec<u8> {
    let mut v = [gvas::fstring(name), gvas::fstring(kind)].concat();
    v.extend((value.len() as i32).to_le_bytes());
    v.extend(0i32.to_le_bytes());
    v.extend(extra);
    v.push(0);
    v.extend(value);
    v
}

fn strukt(name: &str, ty: &str, value: &[u8]) -> Vec<u8> {
    prop(name, "StructProperty", &[gvas::fstring(ty), vec![0; 16]].concat(), value)
}

fn bytes(name: &str, value: &[u8]) -> Vec<u8> {
    prop(
        name,
        "ArrayProperty",
        &gvas::fstring("ByteProperty"),
        &[&(value.len() as i32).to_le_bytes(), value].concat(),
    )
}

fn none() -> Vec<u8> {
    gvas::fstring("None")
}

fn header(class: &str) -> Vec<u8> {
    let mut v = b"GVAS".to_vec();
    v.extend(2i32.to_le_bytes());
    v.extend(522i32.to_le_bytes());
    v.extend([4, 0, 27, 0, 2, 0, 0, 0, 0, 0]);
    v.extend(gvas::fstring("++Phoenix"));
    v.extend(3i32.to_le_bytes());
    v.extend(1i32.to_le_bytes());
    v.extend([7; 20]);
    v.extend(gvas::fstring(class));
    v
}

fn character(id: Option<i32>, uid: &str, name: &str) -> Vec<u8> {
    let mut v = Vec::new();
    if let Some(id) = id {
        v.extend(prop("CharacterID", "IntProperty", &[], &id.to_le_bytes()));
    }
    v.extend(prop("CharacterUID", "StrProperty", &[], &gvas::fstring(uid)));
    v.extend(prop("CharacterName", "StrProperty", &[], &gvas::fstring(name)));
    let raw = if name.is_empty() {
        vec![]
    } else {
        [name.as_bytes(), &[0]].concat()
    };
    v.extend(bytes("CharacterNameBytes", &raw));
    v.extend(prop("bIsUsed", "BoolProperty", &[!name.is_empty() as u8], &[]));
    v.extend(prop("CharacterLevel", "IntProperty", &[], &40i32.to_le_bytes()));
    v.extend(none());
    v
}

fn database(first: &str, last: &str) -> Vec<u8> {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE Filler(x BLOB); INSERT INTO Filler VALUES (zeroblob(400000));
         CREATE TABLE MiscDataDynamic(DataOwner TEXT, DataName TEXT, DataValue TEXT, PRIMARY KEY(DataOwner, DataName));
         INSERT INTO MiscDataDynamic VALUES ('Player','HouseID','Ravenclaw'), ('Npc','PlayerFirstName','Fremd');",
    )
    .unwrap();
    db.execute(
        "INSERT INTO MiscDataDynamic VALUES ('Player','PlayerFirstName',?1), ('Player','PlayerLastName',?2)",
        [first, last],
    )
    .unwrap();
    db.serialize(MAIN_DB).unwrap().to_vec()
}

fn pack(sqlite: &[u8]) -> Vec<u8> {
    let mut raw = (sqlite.len() as i32 + 4).to_le_bytes().to_vec();
    raw.extend((sqlite.len() as i32).to_le_bytes());
    raw.extend(sqlite);
    let mut out = Vec::new();
    for piece in raw.chunks(0x20000) {
        let (c, u) = (piece.len() as u64 + 2, piece.len() as u64);
        for v in [0x9E2A83C1, 0x20000, c, u, c, u] {
            out.extend(v.to_le_bytes());
        }
        out.extend([0xCC, 6]);
        out.extend(piece);
    }
    out
}

fn save_file(id: i32, uid: &str, first: &str, last: &str, mirror: bool) -> Vec<u8> {
    let db = database(first, last);
    let mut v = header("/Script/PersistentData.PersistentGameData");
    v.extend(bytes("RawDatabaseImage", &pack(&db)));
    v.extend(bytes("RawExclusiveImage", &if mirror { pack(&db) } else { vec![] }));
    v.extend(strukt(
        "CharacterSaveGameInfo",
        "CharacterSaveGameInfo",
        &character(Some(id), uid, &format!("{first} {last}")),
    ));
    v.extend(strukt("SaveTime", "DateTime", &[9; 8]));
    v.extend(none());
    v.extend([0; 4]);
    v
}

fn list_file(chars: &[(i32, &str, &str)], current: (&str, &str)) -> Vec<u8> {
    let elems: Vec<u8> = chars.iter().flat_map(|c| character(Some(c.0), c.1, c.2)).collect();
    let array = [
        (chars.len() as i32).to_le_bytes().to_vec(),
        strukt("CharacterList", "CharacterSaveGameInfo", &elems),
    ]
    .concat();
    let info = [
        prop("CharacterList", "ArrayProperty", &gvas::fstring("StructProperty"), &array),
        strukt("CurrentCharacter", "CharacterSaveGameInfo", &character(None, current.0, current.1)),
        prop("bIsValid", "BoolProperty", &[1], &[]),
        none(),
    ]
    .concat();
    let mut v = header("/Script/PersistentData.PersistentGameDataList");
    v.extend(strukt("Info", "PersistentGameDataListInfo", &info));
    v.extend(none());
    v.extend([0; 4]);
    v
}

fn name(a: &str, b: &str) -> Name {
    Name::new(a, b).unwrap()
}

/// `SaveGames/<Nutzer>` mit zwei Charakteren in einem frischen temporären Ordner.
fn setup(test: &str) -> (PathBuf, PathBuf) {
    let base = std::env::temp_dir().join(format!("hlnc-{}-{test}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let root = base.join("Saved").join("SaveGames");
    let dir = root.join("user");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("HL-00-00.sav"), save_file(0, "A", "Ada", "Quill", true)).unwrap();
    fs::write(dir.join("HL-00-10.sav"), save_file(0, "A", "Ada", "Quill", false)).unwrap();
    fs::write(dir.join("HL-01-00.sav"), save_file(1, "B", "Ada", "Quill", true)).unwrap();
    fs::write(
        dir.join("SaveGameList.sav"),
        list_file(&[(0, "A", "Ada Quill"), (1, "B", "Ada Quill"), (2, "", "")], ("A", "Ada Quill")),
    )
    .unwrap();
    fs::write(dir.join("SavedUserOptions.sav"), b"egal").unwrap();
    (root, dir)
}

fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut v: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .map(|p| (p.clone(), fs::read(p).unwrap()))
        .collect();
    v.sort();
    v
}

#[test]
fn renames_to_shorter_longer_and_non_ascii() {
    for mirror in [false, true] {
        let old = save_file(0, "A", "Ada", "Quill", mirror);
        for n in [
            name("Al", "Bo"),
            name("Maximiliane-Theodora", "von der Hohen Wiese"),
            name("Jörg", "Müßig"),
            name("Łucja", "Żak"),
        ] {
            let new = save::rename(&old, &n).unwrap();
            let info = save::read(&new).unwrap();
            assert_eq!((info.name, info.menu_name), (n.clone(), n.full()));
            // Zurück zum alten Namen: Klartext-Metadaten sind wieder identisch.
            assert_eq!(
                save::read(&save::rename(&new, &name("Ada", "Quill")).unwrap()).unwrap(),
                save::read(&old).unwrap()
            );
        }
    }
}

#[test]
fn keeps_untouched_blocks_and_tail() {
    let old = save_file(0, "A", "Ada", "Quill", false);
    let new = save::rename(&old, &name("Eva", "Quirl")).unwrap();
    assert_eq!(old.len(), new.len());
    let changed = old.iter().zip(&new).filter(|(a, b)| a != b).count();
    assert!(changed < 200, "{changed} Bytes geändert");
}

#[test]
fn list_changes_only_the_matching_character() {
    let list = list_file(&[(0, "A", "Ada Quill"), (1, "B", "Ada Quill"), (2, "", "")], ("A", "Ada Quill"));
    let id = |i, u: &str| save::Identity {
        id: i,
        uid: Some(gvas::fstring(u)),
    };
    let new = save::rename_in_list(&list, &id(0, "A"), &name("Zoë", "Nachtigall")).unwrap();
    assert_eq!(
        save::names_in_list(&new, &id(0, "A")).unwrap(),
        ["Zoë Nachtigall", "Zoë Nachtigall"]
    );
    assert_eq!(save::names_in_list(&new, &id(1, "B")).unwrap(), ["Ada Quill"]);
}

#[test]
fn renames_profile_with_backup_and_restores_it() {
    let (root, dir) = setup("restore");
    let before = snapshot(&dir);
    let (found, problems) = profile::find(&root);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(found.iter().map(|c| c.files.len()).collect::<Vec<_>>(), [2, 1]);

    let report = profile::rename(&found[0], &name("Nora", "Feld")).unwrap();
    assert_eq!(report.changed, 2);
    assert!(!report.backup.starts_with(&root));
    let names: Vec<_> = profile::find(&root).0.iter().map(|c| c.name.full()).collect();
    assert_eq!(names, ["Nora Feld", "Ada Quill"]);
    let after = snapshot(&dir);
    assert_eq!(before.len(), after.len(), "keine Reste im Spielstand-Ordner");
    for (b, a) in before.iter().zip(&after) {
        let file = b.0.file_name().unwrap().to_str().unwrap();
        assert_eq!(b.1 == a.1, matches!(file, "HL-01-00.sav" | "SavedUserOptions.sav"), "{file}");
    }

    let latest = profile::latest_backup(&dir).unwrap();
    assert_eq!(latest, report.backup);
    profile::restore(&dir, &latest).unwrap();
    assert_eq!(before, snapshot(&dir));
    fs::remove_dir_all(root.ancestors().nth(2).unwrap()).unwrap();
}

#[test]
fn one_broken_file_means_no_change_at_all() {
    let (root, dir) = setup("broken");
    let c = profile::find(&root).0.remove(0);
    let mut broken = save_file(0, "A", "Ada", "Quill", true);
    broken.truncate(300_000);
    fs::write(dir.join("HL-00-11.sav"), broken).unwrap();
    let before = snapshot(&dir);
    assert!(profile::rename(&c, &name("Nora", "Feld")).is_err());
    assert_eq!(before, snapshot(&dir));
    assert!(profile::latest_backup(&dir).is_none());
    fs::remove_dir_all(root.ancestors().nth(2).unwrap()).unwrap();
}

#[test]
fn damaged_input_never_panics() {
    let good = save_file(0, "A", "Ada", "Quill", false);
    for cut in (0..good.len()).step_by(4999) {
        assert!(save::read(&good[..cut]).is_err());
    }
    // Einzelne Bytes in Kopf und Metadaten kippen
    let tail = good.len() - 700;
    for i in (0..400).chain(tail..good.len()) {
        let mut bad = good.clone();
        bad[i] ^= 0xFF;
        let _ = save::rename(&bad, &name("Nora", "Feld"));
    }
}

#[test]
fn validates_names() {
    assert_eq!(name("  Anna   Lena ", "O'Neil").full(), "Anna Lena O'Neil");
    for (a, b) in [("", "X"), ("X", " "), ("A1", "B"), ("A", "B\n;"), ("A", &"x".repeat(25))] {
        assert!(Name::new(a, b).is_err(), "{a} {b}");
    }
}
