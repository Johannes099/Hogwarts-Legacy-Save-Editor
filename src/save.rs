//! Name in einer einzelnen Datei (`HL-xx-yy.sav` oder `SaveGameList.sav`).

use crate::gvas::{self, Edit, Reader, Tag};
use crate::{Res, oodle};
use rusqlite::{Connection, MAIN_DB, params};
use std::ops::Range;

const CLASS_SAVE: &str = "/Script/PersistentData.PersistentGameData";
const CLASS_LIST: &str = "/Script/PersistentData.PersistentGameDataList";
const DATABASES: [&str; 2] = ["RawDatabaseImage", "RawExclusiveImage"];
const SQLITE_MAGIC: &[u8] = b"SQLite format 3\0";
pub const MAX_LEN: usize = 24;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Name {
    pub first: String,
    pub last: String,
}

impl Name {
    /// Entfernt überflüssige Leerzeichen und prüft den Namen.
    pub fn new(first: &str, last: &str) -> Res<Name> {
        let clean = |s: &str, what: &str| -> Res<String> {
            let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
            if s.is_empty() {
                return Err(format!("Bitte einen {what} eingeben."));
            }
            if s.chars().count() > MAX_LEN {
                return Err(format!("Der {what} darf höchstens {MAX_LEN} Zeichen lang sein."));
            }
            if let Some(c) = s
                .chars()
                .find(|c| !(c.is_alphabetic() || matches!(c, ' ' | '-' | '\'' | '’' | '.')))
            {
                return Err(format!("Das Zeichen „{c}“ ist im {what}n nicht erlaubt.")
                    .replace("Vornamenn", "Vornamen")
                    .replace("Nachnamenn", "Nachnamen"));
            }
            Ok(s)
        };
        Ok(Name {
            first: clean(first, "Vorname")?,
            last: clean(last, "Nachname")?,
        })
    }

    pub fn full(&self) -> String {
        format!("{} {}", self.first, self.last)
    }
}

/// Ein `CharacterSaveGameInfo`-Eintrag samt Fundstellen.
#[derive(Debug, Clone, Default)]
struct Character {
    id: Option<i32>,
    uid: Option<Vec<u8>>,
    name: String,
    used: bool,
    name_at: Option<(Range<usize>, Vec<usize>)>,
    /// Zähler + Inhalt des Byte-Arrays `CharacterNameBytes`
    bytes_at: Option<(Range<usize>, Vec<usize>)>,
}

fn read_character(data: &[u8], tags: &[Tag], outer: &[usize]) -> Res<Character> {
    let mut c = Character::default();
    for t in tags {
        let mut r = Reader::new(data, t.value.clone());
        let sizes = || outer.iter().copied().chain([t.size_off]).collect::<Vec<_>>();
        match (t.name.as_str(), t.kind.as_str()) {
            ("CharacterID", "IntProperty") => c.id = Some(r.i32()?),
            ("CharacterUID", _) => c.uid = Some(data[t.value.clone()].to_vec()),
            ("CharacterName", "StrProperty") => {
                c.name = r.string()?;
                c.name_at = Some((t.value.clone(), sizes()));
            }
            ("CharacterNameBytes", "ArrayProperty") if t.subtype == "ByteProperty" => {
                if r.i32()? as usize + 4 != t.value.len() {
                    return Err("CharacterNameBytes hat ein unbekanntes Format".into());
                }
                c.bytes_at = Some((t.value.clone(), sizes()));
            }
            ("bIsUsed", "BoolProperty") => c.used = t.bool_value,
            _ => {}
        }
    }
    Ok(c)
}

fn is_character(t: &Tag) -> bool {
    t.kind == "StructProperty" && t.subtype == "CharacterSaveGameInfo"
}

fn rename_edits(c: &Character, name: &Name) -> Vec<Edit> {
    let full = name.full();
    let mut edits = Vec::new();
    if let Some((range, sizes)) = &c.name_at {
        edits.push(Edit {
            range: range.clone(),
            bytes: gvas::fstring(&full),
            sizes: sizes.clone(),
        });
    }
    if let Some((range, sizes)) = &c.bytes_at {
        // UTF-8 mit abschließender Null; ein leeres Array bleibt leer.
        if range.len() > 4 {
            let mut bytes = (full.len() as i32 + 1).to_le_bytes().to_vec();
            bytes.extend_from_slice(full.as_bytes());
            bytes.push(0);
            edits.push(Edit {
                range: range.clone(),
                bytes,
                sizes: sizes.clone(),
            });
        }
    }
    edits
}

/// Womit ein Charakter in `SaveGameList.sav` wiedergefunden wird.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub id: i32,
    pub uid: Option<Vec<u8>>,
}

impl Identity {
    fn matches(&self, c: &Character) -> bool {
        match (&self.uid, &c.uid) {
            (Some(a), Some(b)) => a == b && c.id.is_none_or(|id| id == self.id),
            _ => c.id == Some(self.id),
        }
    }
}

// ---------------------------------------------------------------- Datenbank

struct Database {
    property: Tag,
    blob: Range<usize>,
    /// `None`: alte, unkomprimierte Spielstände
    image: Option<oodle::Image>,
    sqlite: Vec<u8>,
}

fn sql(e: rusqlite::Error) -> String {
    format!("Fehler in der Spielstand-Datenbank: {e}")
}

fn read_database(data: &[u8], property: &Tag) -> Res<Option<Database>> {
    if property.kind != "ArrayProperty" || property.subtype != "ByteProperty" {
        return Err(format!("{} hat ein unbekanntes Format", property.name));
    }
    let mut r = Reader::new(data, property.value.clone());
    let n = r.i32()? as usize;
    if n + 4 != property.value.len() {
        return Err(format!("{} hat ein unbekanntes Format", property.name));
    }
    if n == 0 {
        return Ok(None);
    }
    let blob = r.pos..r.pos + n;
    let packed = &data[blob.clone()];
    if packed.starts_with(SQLITE_MAGIC) {
        return Ok(Some(Database {
            property: property.clone(),
            blob: blob.clone(),
            image: None,
            sqlite: packed.to_vec(),
        }));
    }
    let image = oodle::decompress(packed)?;
    let mut h = Reader::new(&image.raw, 0..image.raw.len());
    let (outer, inner) = (h.i32()? as usize, h.i32()? as usize);
    if inner == 0 && image.raw.len() == 8 {
        return Ok(None);
    }
    if outer != inner + 4 || image.raw.len() != inner + 8 || !image.raw[8..].starts_with(SQLITE_MAGIC) {
        return Err("Die eingebettete Datenbank hat ein unbekanntes Format".into());
    }
    let sqlite = image.raw[8..].to_vec();
    Ok(Some(Database {
        property: property.clone(),
        blob,
        image: Some(image),
        sqlite,
    }))
}

fn connect(sqlite: &[u8]) -> Res<Connection> {
    let mut db = Connection::open_in_memory().map_err(sql)?;
    db.deserialize_read_exact(MAIN_DB, sqlite, sqlite.len(), false).map_err(sql)?;
    Ok(db)
}

fn has_name_table(db: &Connection) -> Res<bool> {
    db.query_row(
        "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='MiscDataDynamic'",
        [],
        |r| r.get::<_, i64>(0),
    )
    .map(|n| n > 0)
    .map_err(sql)
}

fn read_value(db: &Connection, key: &str) -> Res<Option<String>> {
    let mut st = db
        .prepare("SELECT DataValue FROM MiscDataDynamic WHERE DataOwner='Player' AND DataName=?1")
        .map_err(sql)?;
    let rows: Vec<String> = st
        .query_map([key], |r| r.get(0))
        .map_err(sql)?
        .collect::<Result<_, _>>()
        .map_err(sql)?;
    match rows.len() {
        0 => Ok(None),
        1 => Ok(rows.into_iter().next()),
        _ => Err(format!("{key} ist im Spielstand mehrfach vorhanden")),
    }
}

fn read_name(db: &Connection) -> Res<Option<Name>> {
    if !has_name_table(db)? {
        return Ok(None);
    }
    match (read_value(db, "PlayerFirstName")?, read_value(db, "PlayerLastName")?) {
        (Some(first), Some(last)) => Ok(Some(Name { first, last })),
        (None, None) => Ok(None),
        _ => Err("Vor- oder Nachname fehlt in der Datenbank".into()),
    }
}

fn integrity(db: &Connection) -> Res<()> {
    let r: String = db.query_row("PRAGMA integrity_check", [], |r| r.get(0)).map_err(sql)?;
    if r == "ok" {
        Ok(())
    } else {
        Err("Die Spielstand-Datenbank ist beschädigt".into())
    }
}

fn write_name(sqlite: &[u8], name: &Name) -> Res<Vec<u8>> {
    let mut db = connect(sqlite)?;
    integrity(&db)?;
    let tx = db.transaction().map_err(sql)?;
    for (key, value) in [("PlayerFirstName", &name.first), ("PlayerLastName", &name.last)] {
        let n = tx
            .execute(
                "UPDATE MiscDataDynamic SET DataValue=?1 WHERE DataOwner='Player' AND DataName=?2",
                params![value, key],
            )
            .map_err(sql)?;
        if n != 1 {
            return Err(format!("{key} konnte nicht geändert werden"));
        }
    }
    tx.commit().map_err(sql)?;
    integrity(&db)?;
    Ok(db.serialize(MAIN_DB).map_err(sql)?.to_vec())
}

// ---------------------------------------------------------------- Spielstand

struct Parsed {
    character: Character,
    databases: Vec<(Database, Option<Name>)>,
}

/// Was die Oberfläche über einen Spielstand wissen muss.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Info {
    pub identity: Identity,
    pub name: Name,
    /// Name im Lademenü; kann nach alten Editoren vom echten Namen abweichen.
    pub menu_name: String,
}

fn parse(data: &[u8]) -> Res<Parsed> {
    let (class, tags) = gvas::open(data)?;
    if class != CLASS_SAVE {
        return Err("Das ist kein Charakter-Spielstand".into());
    }
    let mut character = None;
    let mut databases = Vec::new();
    for t in &tags {
        if DATABASES.contains(&t.name.as_str()) {
            if let Some(db) = read_database(data, t)? {
                let name = read_name(&connect(&db.sqlite)?)?;
                databases.push((db, name));
            }
        } else if t.name == "CharacterSaveGameInfo" && is_character(t) {
            let inner = Reader::new(data, t.value.clone()).tags()?;
            character = Some(read_character(data, &inner, &[t.size_off])?);
        }
    }
    let character = character
        .filter(|c| c.name_at.is_some())
        .ok_or("Charakterinformationen fehlen im Spielstand")?;
    match databases.first() {
        Some((db, Some(_))) if db.property.name == DATABASES[0] => {}
        _ => return Err("Der Charaktername wurde in der Datenbank nicht gefunden".into()),
    }
    Ok(Parsed { character, databases })
}

fn info(p: &Parsed) -> Res<Info> {
    let name = p.databases[0].1.clone().ok_or("Der Charaktername wurde nicht gefunden")?;
    let id = p.character.id.unwrap_or(0);
    Ok(Info {
        identity: Identity {
            id,
            uid: p.character.uid.clone(),
        },
        name,
        menu_name: p.character.name.clone(),
    })
}

pub fn read(data: &[u8]) -> Res<Info> {
    info(&parse(data)?)
}

/// Liefert den Spielstand mit neuem Namen. Das Ergebnis wird vor der Rückgabe erneut gelesen und geprüft.
pub fn rename(data: &[u8], name: &Name) -> Res<Vec<u8>> {
    let p = parse(data)?;
    let before = info(&p)?;
    let mut edits = rename_edits(&p.character, name);
    let mut expected = Vec::new();
    for (db, current) in &p.databases {
        if current.is_none() {
            expected.push(db.sqlite.clone());
            continue;
        }
        let sqlite = write_name(&db.sqlite, name)?;
        let blob = match &db.image {
            None => sqlite.clone(),
            Some(image) => {
                let mut raw = Vec::with_capacity(sqlite.len() + 8);
                raw.extend_from_slice(&(sqlite.len() as i32 + 4).to_le_bytes());
                raw.extend_from_slice(&(sqlite.len() as i32).to_le_bytes());
                raw.extend_from_slice(&sqlite);
                oodle::recompress(&data[db.blob.clone()], image, &raw)
            }
        };
        let mut bytes = (blob.len() as i32).to_le_bytes().to_vec();
        bytes.extend_from_slice(&blob);
        edits.push(Edit {
            range: db.property.value.clone(),
            bytes,
            sizes: vec![db.property.size_off],
        });
        expected.push(sqlite);
    }
    let out = gvas::apply(data, edits)?;

    let check = parse(&out)?;
    let after = info(&check)?;
    let same_dbs = check.databases.len() == expected.len() && check.databases.iter().zip(&expected).all(|((d, _), e)| d.sqlite == *e);
    if after.name != *name || after.menu_name != name.full() || after.identity != before.identity || !same_dbs {
        return Err("Selbstprüfung fehlgeschlagen, es wurde nichts geändert".into());
    }
    Ok(out)
}

// ---------------------------------------------------------------- SaveGameList.sav

fn list_characters(data: &[u8]) -> Res<Vec<Character>> {
    let (class, tags) = gvas::open(data)?;
    if class != CLASS_LIST {
        return Err("SaveGameList.sav hat ein unbekanntes Format".into());
    }
    let info = tags
        .iter()
        .find(|t| t.name == "Info" && t.kind == "StructProperty")
        .ok_or("SaveGameList.sav hat ein unbekanntes Format")?;
    let mut out = Vec::new();
    for t in Reader::new(data, info.value.clone()).tags()? {
        if is_character(&t) {
            let inner = Reader::new(data, t.value.clone()).tags()?;
            out.push(read_character(data, &inner, &[info.size_off, t.size_off])?);
        } else if t.kind == "ArrayProperty" && t.subtype == "StructProperty" {
            // Array von Structs: Anzahl, dann ein gemeinsames Tag, dann die Elemente.
            let mut r = Reader::new(data, t.value.clone());
            let count = r.i32()?;
            let Some(inner) = r.tag()?.filter(is_character) else {
                continue;
            };
            let mut r = Reader::new(data, inner.value.clone());
            for _ in 0..count {
                let tags = r.tags()?;
                out.push(read_character(data, &tags, &[info.size_off, t.size_off, inner.size_off])?);
            }
        }
    }
    Ok(out)
}

/// Ändert den Namen eines Charakters in `SaveGameList.sav` (Liste im Hauptmenü).
pub fn rename_in_list(data: &[u8], who: &Identity, name: &Name) -> Res<Vec<u8>> {
    let before = list_characters(data)?;
    // Unbenutzte Plätze haben keinen Namen und dürfen keinen bekommen.
    let hit = |c: &Character| who.matches(c) && !c.name.is_empty();
    let edits = before.iter().filter(|c| hit(c)).flat_map(|c| rename_edits(c, name)).collect();
    let out = gvas::apply(data, edits)?;
    let after = list_characters(&out)?;
    let ok = before.len() == after.len()
        && before.iter().zip(&after).all(|(b, a)| {
            b.id == a.id && b.uid == a.uid && b.used == a.used && if hit(b) { a.name == name.full() } else { a.name == b.name }
        });
    if ok {
        Ok(out)
    } else {
        Err("Selbstprüfung der SaveGameList.sav fehlgeschlagen, es wurde nichts geändert".into())
    }
}

/// Alle Namen in `SaveGameList.sav`, die zu diesem Charakter gehören (für Tests und Diagnose).
pub fn names_in_list(data: &[u8], who: &Identity) -> Res<Vec<String>> {
    Ok(list_characters(data)?
        .into_iter()
        .filter(|c| who.matches(c))
        .map(|c| c.name)
        .collect())
}
