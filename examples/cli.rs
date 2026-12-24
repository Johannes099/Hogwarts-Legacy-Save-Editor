//! Entwicklerwerkzeug: `cargo run --example cli -- <Ordner> [Vorname Nachname]`
use hl_name_changer::{profile, save::Name};

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = args.first().ok_or("Ordner fehlt")?;
    let (found, problems) = profile::find(root.as_ref());
    for p in problems {
        println!("Problem: {p}");
    }
    for c in &found {
        println!(
            "HL-{}: {} (Menü: {}), {} Spielstände",
            c.number,
            c.name.full(),
            c.menu_name,
            c.files.len()
        );
        if let [_, first, last] = args.as_slice() {
            println!("{:?}", profile::rename(c, &Name::new(first, last)?)?);
        }
    }
    Ok(())
}
