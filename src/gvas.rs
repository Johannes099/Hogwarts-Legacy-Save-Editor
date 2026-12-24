//! Minimaler Leser für Unreal-GVAS-Dateien (UE4, SaveGame-Version 2).
//!
//! Statt die Datei komplett zu (de)serialisieren, merken wir uns nur die Position der Felder,
//! die uns interessieren. Beim Schreiben werden ausschließlich diese Bytes und die Längenfelder der
//! umschließenden Strukturen angepasst; alles andere bleibt Byte für Byte erhalten.

use crate::Res;
use std::ops::Range;

pub struct Reader<'a> {
    pub data: &'a [u8],
    pub pos: usize,
    pub end: usize,
}

/// Ein Property-Tag. `value` ist der Bereich des Werts, `size_off` die Position des i32-Längenfelds.
#[derive(Debug, Clone)]
pub struct Tag {
    pub name: String,
    pub kind: String,
    /// Struct-Name, innerer Typ eines Arrays oder Enum-Name.
    pub subtype: String,
    pub bool_value: bool,
    pub size_off: usize,
    pub value: Range<usize>,
}

/// Ersetzt `range` durch `bytes`. `sizes` sind die i32-Längenfelder aller umschließenden Properties.
#[derive(Debug, Clone)]
pub struct Edit {
    pub range: Range<usize>,
    pub bytes: Vec<u8>,
    pub sizes: Vec<usize>,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8], range: Range<usize>) -> Self {
        Reader {
            data,
            pos: range.start,
            end: range.end.min(data.len()),
        }
    }

    pub fn bytes(&mut self, n: usize) -> Res<&'a [u8]> {
        let to = self
            .pos
            .checked_add(n)
            .filter(|&e| e <= self.end)
            .ok_or("Datei ist beschädigt oder abgeschnitten")?;
        let s = &self.data[self.pos..to];
        self.pos = to;
        Ok(s)
    }

    pub fn u8(&mut self) -> Res<u8> {
        Ok(self.bytes(1)?[0])
    }

    pub fn i32(&mut self) -> Res<i32> {
        Ok(i32::from_le_bytes(self.bytes(4)?.try_into().unwrap()))
    }

    pub fn string(&mut self) -> Res<String> {
        let len = self.i32()?;
        if len.unsigned_abs() > 65536 {
            return Err("Unplausible Textlänge in der Datei".into());
        }
        if len >= 0 {
            let raw = self.bytes(len as usize)?;
            let raw = raw.strip_suffix(&[0]).unwrap_or(raw);
            Ok(match std::str::from_utf8(raw) {
                Ok(s) => s.to_owned(),
                Err(_) => raw.iter().map(|&b| b as char).collect(),
            })
        } else {
            let raw = self.bytes(len.unsigned_abs() as usize * 2)?;
            let mut units: Vec<u16> = raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            if units.last() == Some(&0) {
                units.pop();
            }
            String::from_utf16(&units).map_err(|_| "Ungültiger UTF-16-Text in der Datei".into())
        }
    }

    /// Nächstes Property oder `None` am Ende der Liste. Danach steht der Leser hinter dem Wert.
    pub fn tag(&mut self) -> Res<Option<Tag>> {
        let name = self.string()?;
        if name == "None" {
            return Ok(None);
        }
        let kind = self.string()?;
        let size_off = self.pos;
        let size = usize::try_from(self.i32()?).map_err(|_| "Negative Feldgröße")?;
        self.i32()?; // Array-Index
        let mut subtype = String::new();
        let mut bool_value = false;
        match kind.as_str() {
            "StructProperty" => {
                subtype = self.string()?;
                self.bytes(16)?; // Struct-GUID
            }
            "ArrayProperty" | "SetProperty" | "ByteProperty" | "EnumProperty" => subtype = self.string()?,
            "MapProperty" => {
                subtype = self.string()?;
                self.string()?;
            }
            "BoolProperty" => bool_value = self.u8()? != 0,
            _ => {}
        }
        match self.u8()? {
            0 => {}
            1 => {
                self.bytes(16)?;
            }
            _ => return Err(format!("Unbekanntes Format bei Feld „{name}“")),
        }
        let start = self.pos;
        self.bytes(size)?;
        Ok(Some(Tag {
            name,
            kind,
            subtype,
            bool_value,
            size_off,
            value: start..self.pos,
        }))
    }

    pub fn tags(&mut self) -> Res<Vec<Tag>> {
        let mut out = Vec::new();
        while let Some(t) = self.tag()? {
            out.push(t);
        }
        Ok(out)
    }
}

/// Liest den Kopf und liefert (Klassenname, Properties der obersten Ebene).
pub fn open(data: &[u8]) -> Res<(String, Vec<Tag>)> {
    let mut r = Reader::new(data, 0..data.len());
    if r.bytes(4).ok() != Some(b"GVAS".as_slice()) {
        return Err("Das ist kein Spielstand (GVAS-Kennung fehlt)".into());
    }
    if r.i32()? != 2 {
        return Err("Unbekannte Version des Spielstandformats".into());
    }
    r.i32()?; // Paketversion
    r.bytes(10)?; // Engine-Version
    r.string()?; // Engine-Branch
    if r.i32()? != 3 {
        return Err("Unbekannte Version des Spielstandformats".into());
    }
    let n = r.i32()?;
    if !(0..=4096).contains(&n) {
        return Err("Unplausibler Dateikopf".into());
    }
    r.bytes(n as usize * 20)?;
    let class = r.string()?;
    let tags = r.tags()?;
    Ok((class, tags))
}

/// Kodiert einen Text so, wie Unreal es tut: ASCII mit 8 Bit, alles andere als UTF-16.
pub fn fstring(s: &str) -> Vec<u8> {
    let mut out = Vec::new();
    if s.is_ascii() {
        out.extend_from_slice(&(s.len() as i32 + 1).to_le_bytes());
        out.extend_from_slice(s.as_bytes());
        out.push(0);
    } else {
        let units: Vec<u16> = s.encode_utf16().chain([0]).collect();
        out.extend_from_slice(&(-(units.len() as i32)).to_le_bytes());
        out.extend(units.iter().flat_map(|u| u.to_le_bytes()));
    }
    out
}

/// Wendet alle Änderungen an und korrigiert die umschließenden Längenfelder.
pub fn apply(data: &[u8], mut edits: Vec<Edit>) -> Res<Vec<u8>> {
    edits.sort_by_key(|e| e.range.start);
    if edits.windows(2).any(|w| w[0].range.end > w[1].range.start) {
        return Err("Interner Fehler: überlappende Änderungen".into());
    }
    let mut buf = data.to_vec();
    for e in &edits {
        let delta = e.bytes.len() as i64 - e.range.len() as i64;
        for &off in &e.sizes {
            let old = i32::from_le_bytes(buf[off..off + 4].try_into().unwrap()) as i64;
            let new = i32::try_from(old + delta)
                .ok()
                .filter(|v| *v >= 0)
                .ok_or("Interner Fehler: ungültige Feldgröße")?;
            buf[off..off + 4].copy_from_slice(&new.to_le_bytes());
        }
    }
    for e in edits.into_iter().rev() {
        buf.splice(e.range, e.bytes);
    }
    Ok(buf)
}
