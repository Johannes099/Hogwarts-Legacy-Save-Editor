//! Die Datenbank im Spielstand liegt in Unreal-Kompressionsblöcken:
//!
//! ```text
//! u64 Kennung 0x9E2A83C1, u64 Blockgröße, u64 komprimiert gesamt, u64 unkomprimiert gesamt,
//! (u64 komprimiert, u64 unkomprimiert) je Block, danach die Oodle-Daten
//! ```
//!
//! Zum Schreiben brauchen wir keinen Oodle-Kompressor: Das Format kennt „gespeicherte“ Blöcke
//! (Kopf `CC 06`, dann Rohdaten). Unveränderte Blöcke werden im Original übernommen.

use crate::Res;
use oozextract::Extractor;
use std::ops::Range;

const TAG: u64 = 0x9E2A83C1;
const MAX_IMAGE: usize = 512 << 20;

pub struct Image {
    pub raw: Vec<u8>,
    /// Je Einheit: (Bereich in der Datei, Bereich in `raw`, Blockgröße)
    units: Vec<(Range<usize>, Range<usize>, usize)>,
}

fn u64_at(b: &[u8], o: usize) -> Res<usize> {
    let s = b.get(o..o + 8).ok_or("Komprimierte Datenbank ist abgeschnitten")?;
    let v = u64::from_le_bytes(s.try_into().unwrap());
    usize::try_from(v)
        .ok()
        .filter(|v| *v < u32::MAX as usize)
        .ok_or_else(|| "Unplausible Blockgröße".into())
}

pub fn decompress(blob: &[u8]) -> Res<Image> {
    let mut raw = Vec::new();
    let mut units = Vec::new();
    let mut o = 0;
    while o < blob.len() {
        let (start, raw_start) = (o, raw.len());
        if u64_at(blob, o)? as u64 != TAG {
            return Err("Unbekannte Kompression in der Datenbank".into());
        }
        let block = u64_at(blob, o + 8)?;
        let total = u64_at(blob, o + 24)?;
        if block == 0 || raw.len() + total > MAX_IMAGE {
            return Err("Unplausible Blockgröße".into());
        }
        let table = o + 32;
        let n = total.div_ceil(block);
        o = table + n * 16;
        for i in 0..n {
            let (c, u) = (u64_at(blob, table + i * 16)?, u64_at(blob, table + i * 16 + 8)?);
            let src = blob.get(o..o + c).ok_or("Komprimierte Datenbank ist abgeschnitten")?;
            if u > block {
                return Err("Unplausible Blockgröße".into());
            }
            let mut buf = vec![0u8; u];
            let got = Extractor::new()
                .read_from_slice(src, &mut buf)
                .map_err(|e| format!("Datenbank konnte nicht entpackt werden: {e:?}"))?;
            if got != u {
                return Err("Datenbank konnte nicht vollständig entpackt werden".into());
            }
            raw.extend_from_slice(&buf);
            o += c;
        }
        if raw.len() - raw_start != total {
            return Err("Datenbank konnte nicht vollständig entpackt werden".into());
        }
        units.push((start..o, raw_start..raw.len(), block));
    }
    Ok(Image { raw, units })
}

fn store(out: &mut Vec<u8>, piece: &[u8], block: usize) {
    let sizes: Vec<usize> = piece.chunks(block).map(<[u8]>::len).collect();
    // Oodle-Blöcke fassen höchstens 256 KiB und brauchen je einen eigenen Kopf.
    let packed = |u: usize| u + 2 * u.div_ceil(0x40000);
    let total: usize = sizes.iter().map(|&u| packed(u)).sum();
    for v in [TAG as usize, block, total, piece.len()] {
        out.extend_from_slice(&(v as u64).to_le_bytes());
    }
    for &u in &sizes {
        out.extend_from_slice(&(packed(u) as u64).to_le_bytes());
        out.extend_from_slice(&(u as u64).to_le_bytes());
    }
    for chunk in piece.chunks(block) {
        for part in chunk.chunks(0x40000) {
            out.extend_from_slice(&[0xCC, 0x06]);
            out.extend_from_slice(part);
        }
    }
}

/// Packt `new` wieder ein. `blob`/`old` sind die ursprünglichen Daten.
pub fn recompress(blob: &[u8], old: &Image, new: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(blob.len() + 0x80000);
    if new.len() == old.raw.len() {
        for (packed, raw, block) in &old.units {
            if new[raw.clone()] == old.raw[raw.clone()] {
                out.extend_from_slice(&blob[packed.clone()]);
            } else {
                store(&mut out, &new[raw.clone()], *block);
            }
        }
    } else {
        for piece in new.chunks(0x20000) {
            store(&mut out, piece, 0x20000);
        }
    }
    out
}
