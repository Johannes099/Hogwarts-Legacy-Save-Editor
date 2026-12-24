#![cfg_attr(windows, windows_subsystem = "windows")]

use eframe::egui::{self, Color32, RichText};
use hl_name_changer::{
    profile::{self, Character},
    save::{MAX_LEN, Name},
};
use std::path::PathBuf;

const GOOD: Color32 = Color32::from_rgb(110, 200, 130);
const WARN: Color32 = Color32::from_rgb(230, 180, 90);
const BAD: Color32 = Color32::from_rgb(240, 120, 110);

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([560.0, 500.0])
            .with_min_inner_size([460.0, 420.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Hogwarts Legacy – Namen ändern",
        options,
        Box::new(|cc| {
            cc.egui_ctx.set_theme(egui::Theme::Dark);
            cc.egui_ctx.set_zoom_factor(1.15);
            Ok(Box::new(App::new()))
        }),
    )
}

#[derive(Clone)]
enum Confirm {
    Rename(Name),
    Restore(PathBuf),
}

#[derive(Default)]
struct App {
    folder: String,
    characters: Vec<Character>,
    problems: Vec<String>,
    selected: usize,
    first: String,
    last: String,
    confirm: Option<Confirm>,
    status: Option<(Color32, String)>,
}

impl App {
    fn new() -> Self {
        let mut app = App::default();
        // Ein auf die EXE gezogener Ordner hat Vorrang vor der automatischen Suche.
        if let Some(arg) = std::env::args().nth(1) {
            app.folder = arg;
        }
        app.reload();
        app
    }

    fn reload(&mut self) {
        let folder = self.folder.trim().trim_matches('"');
        let roots = if folder.is_empty() {
            profile::default_roots()
        } else {
            vec![PathBuf::from(folder)]
        };
        self.characters.clear();
        self.problems.clear();
        for root in roots {
            let (found, problems) = profile::find(&root);
            self.characters.extend(found);
            self.problems.extend(problems);
        }
        self.selected = self.selected.min(self.characters.len().saturating_sub(1));
        self.fill();
    }

    fn fill(&mut self) {
        let name = self.characters.get(self.selected).map(|c| c.name.clone());
        (self.first, self.last) = name.map_or_else(Default::default, |n| (n.first, n.last));
    }

    fn run(&mut self, action: Confirm) {
        let Some(c) = self.characters.get(self.selected).cloned() else {
            return;
        };
        let result = if profile::game_running() {
            Err("Hogwarts Legacy läuft noch. Bitte das Spiel zuerst ganz beenden.".to_owned())
        } else {
            match &action {
                Confirm::Rename(name) => profile::rename(&c, name).map(|r| {
                    format!(
                        "Fertig! Dein Charakter heißt jetzt {} ({} geändert).\nSicherung: {}",
                        name.full(),
                        saves(r.changed),
                        r.backup.display()
                    )
                }),
                Confirm::Restore(from) => profile::restore(&c.dir, from).map(|r| {
                    format!(
                        "Sicherung wiederhergestellt ({} Dateien).\nDer vorherige Stand liegt in: {}",
                        r.changed,
                        r.backup.display()
                    )
                }),
            }
        };
        self.status = Some(match result {
            Ok(text) => (GOOD, text),
            Err(text) => (BAD, text),
        });
        self.reload();
    }

    fn form(&mut self, ui: &mut egui::Ui) {
        let label = |c: &Character| {
            format!(
                "{}  (Charakter {}, {})",
                c.name.full(),
                c.number.parse::<u32>().map_or(0, |n| n + 1),
                saves(c.files.len())
            )
        };
        let before = self.selected;
        ui.label("Charakter");
        egui::ComboBox::from_id_salt("character")
            .width(ui.available_width())
            .selected_text(label(&self.characters[self.selected]))
            .show_ui(ui, |ui| {
                for (i, c) in self.characters.iter().enumerate() {
                    ui.selectable_value(&mut self.selected, i, label(c))
                        .on_hover_text(c.dir.display().to_string());
                }
            });
        if self.selected != before {
            self.fill();
            self.status = None;
        }
        ui.add_space(10.0);
        for (text, value) in [("Vorname", &mut self.first), ("Nachname", &mut self.last)] {
            let l = ui.label(text);
            ui.add(egui::TextEdit::singleline(value).char_limit(MAX_LEN).desired_width(f32::INFINITY))
                .labelled_by(l.id);
            ui.add_space(6.0);
        }

        let current = &self.characters[self.selected];
        let name = Name::new(&self.first, &self.last);
        if let Err(e) = &name {
            ui.colored_label(BAD, e);
        } else if !(self.first.is_ascii() && self.last.is_ascii()) {
            ui.colored_label(
                WARN,
                "Umlaute und Sonderzeichen sind im Spiel noch nicht getestet. Prüfe den Namen danach im Hauptmenü.",
            );
        }
        let changed = name.as_ref().is_ok_and(|n| *n != current.name || n.full() != current.menu_name);
        let backup = profile::latest_backup(&current.dir);
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui
                .add_enabled(changed, egui::Button::new(RichText::new("Namen ändern").strong()))
                .clicked()
            {
                self.confirm = name.ok().map(Confirm::Rename);
            }
            if ui
                .add_enabled(backup.is_some(), egui::Button::new("Letzte Sicherung wiederherstellen"))
                .clicked()
            {
                self.confirm = backup.map(Confirm::Restore);
            }
        });
    }

    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some(action) = self.confirm.clone() else {
            return;
        };
        let old = self.characters.get(self.selected).map(|c| c.name.full()).unwrap_or_default();
        let (text, button) = match &action {
            Confirm::Rename(n) => (
                format!("„{old}“ in „{}“ umbenennen?\n\nDas Spiel muss beendet sein. Vorher wird automatisch eine Sicherung angelegt.", n.full()),
                "Umbenennen",
            ),
            Confirm::Restore(_) => (
                "Die letzte Sicherung zurückspielen?\n\nSie enthält alle Charaktere, die damals geändert wurden. Spielfortschritt seit der Sicherung wird durch den alten Stand ersetzt. Der aktuelle Stand wird vorher ebenfalls gesichert.".to_owned(),
                "Wiederherstellen",
            ),
        };
        let mut decision = None;
        let modal = egui::Modal::new(egui::Id::unique("confirm")).show(ctx, |ui| {
            ui.set_width(340.0);
            ui.label(text);
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if ui.button(RichText::new(button).strong()).clicked() {
                    decision = Some(true);
                }
                if ui.button("Abbrechen").clicked() {
                    decision = Some(false);
                }
            });
        });
        if decision.is_some() || modal.should_close() {
            self.confirm = None;
        }
        if decision == Some(true) {
            self.run(action);
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let dropped = ui.ctx().input(|i| i.raw.dropped_files.first().map(|f| f.path().to_path_buf()));
        if let Some(path) = dropped {
            let dir = if path.is_dir() { Some(path) } else { path.parent().map(Into::into) };
            self.folder = dir.unwrap_or_default().display().to_string();
            self.status = None;
            self.reload();
        }
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.heading("Charakternamen ändern");
                ui.label(RichText::new("Beende Hogwarts Legacy, bevor du den Namen änderst.").weak());
                ui.add_space(12.0);
                if self.characters.is_empty() {
                    ui.colored_label(
                        WARN,
                        "Keine Spielstände gefunden. Gib unten den Ordner an oder ziehe ihn in dieses Fenster.",
                    );
                } else {
                    self.form(ui);
                }
                if let Some((color, text)) = &self.status {
                    ui.add_space(10.0);
                    ui.colored_label(*color, text);
                }
                for p in &self.problems {
                    ui.colored_label(WARN, p);
                }
                ui.add_space(12.0);
                ui.separator();
                let l = ui.label(RichText::new("Anderer Spielstand-Ordner (leer = automatisch suchen)").weak());
                ui.horizontal(|ui| {
                    let edit = ui
                        .add(egui::TextEdit::singleline(&mut self.folder).desired_width(ui.available_width() - 90.0))
                        .labelled_by(l.id);
                    let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if ui.button("Neu laden").clicked() || enter {
                        self.status = None;
                        self.reload();
                    }
                });
            });
        });
        self.confirm_dialog(&ui.ctx().clone());
    }
}

fn saves(n: usize) -> String {
    if n == 1 {
        "1 Spielstand".to_owned()
    } else {
        format!("{n} Spielstände")
    }
}
