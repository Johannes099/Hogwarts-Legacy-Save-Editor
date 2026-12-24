# Hogwarts Legacy – Charakternamen ändern

Kleines Windows-Programm, das den Vor- und Nachnamen deines Charakters in den PC-Spielständen (Steam/Epic) ändert. Keine Mod: Es bearbeitet nur die Spielstanddateien, das Spiel selbst bleibt unverändert.

## Benutzung

1. Hogwarts Legacy **ganz beenden**.
2. `HogwartsLegacyNameChanger.exe` starten. Die Spielstände werden automatisch gefunden.
3. Charakter auswählen, neuen Namen eintragen, **Namen ändern** klicken und bestätigen.
4. Spiel starten. Meldet Epic oder Steam einen Cloud-Konflikt, die **lokalen** Dateien behalten.

Die EXE ist nicht signiert. Zeigt Windows „Der Computer wurde durch Windows geschützt“, auf **Weitere Informationen → Trotzdem ausführen** klicken.

Der Name wird in allen Spielständen (manuell und automatisch) des gewählten Charakters und in der Liste des Hauptmenüs geändert. Andere Charaktere bleiben unberührt.

## Sicherung

Vor jeder Änderung werden die betroffenen Dateien nach `%LOCALAPPDATA%\HogwartsLegacy\Saved\NameChangerBackups` kopiert (je nach Installation `Hogwarts Legacy` mit Leerzeichen). **Letzte Sicherung wiederherstellen** spielt sie zurück; Fortschritt seit der Sicherung geht dabei verloren, der vorherige Stand wird aber ebenfalls gesichert.

## Grenzen

- Umlaute und andere Sonderzeichen werden geschrieben, sind im Spiel aber noch nicht bestätigt. Das Programm weist darauf hin.
- Spielstände aus dem Xbox Game Pass und von Konsolen werden nicht unterstützt.

## Technik

Ein Spielstand ist eine Unreal-GVAS-Datei mit einer Oodle-komprimierten SQLite-Datenbank. Geändert werden:

| Datei | Feld |
|---|---|
| `HL-xx-yy.sav` | `PlayerFirstName` / `PlayerLastName` in `MiscDataDynamic` (`RawDatabaseImage`, falls vorhanden auch `RawExclusiveImage`) |
| `HL-xx-yy.sav` | `CharacterName` und `CharacterNameBytes` in `CharacterSaveGameInfo` |
| `SaveGameList.sav` | dieselben Felder in jedem Eintrag des Charakters, zugeordnet über `CharacterUID` |

Geänderte Datenbankblöcke werden unkomprimiert gespeichert (Oodle-Kopf `CC 06`), deshalb wird eine Datei etwas größer. Jedes Ergebnis wird vor dem Schreiben erneut gelesen und geprüft.

### Bauen

```sh
cargo test
cargo build --release                                     # unter Windows
cargo build --release --target x86_64-pc-windows-gnu      # unter Linux mit mingw-w64
```

Niemals echte Spielstände einchecken; die Tests erzeugen ihre Dateien selbst.

Die Formatkenntnisse stützen sich auf [hl-savetools](https://github.com/producedbytmsh/hl-savetools), [hl-fig-fix](https://github.com/kream0/hl-fig-fix) und [HogwartsLegacy-SaveEditor](https://github.com/falker47/HogwartsLegacy-SaveEditor). Kein offizielles Produkt von Warner Bros. oder Portkey Games.
