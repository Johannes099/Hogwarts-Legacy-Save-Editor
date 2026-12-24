//! Liest und ändert den Charakternamen in Hogwarts-Legacy-Spielständen.
//!
//! * [`gvas`]    – Unreal-GVAS-Container: Felder finden und ersetzen
//! * [`oodle`]   – komprimierte Datenbank-Blöcke lesen und schreiben
//! * [`save`]    – Name in einer einzelnen Datei lesen/ändern
//! * [`profile`] – Spielstände finden, sichern, gemeinsam ändern, wiederherstellen

pub mod gvas;
pub mod oodle;
pub mod profile;
pub mod save;

pub type Res<T> = Result<T, String>;
