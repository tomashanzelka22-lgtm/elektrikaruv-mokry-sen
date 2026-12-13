//! Ochrana dat: atomický zápis a dotazy před přepsáním nebo zahozením práce.

use eframe::egui;
use std::path::Path;

/// Akce čekající na potvrzení uživatelem.
#[derive(Clone, Copy, PartialEq)]
pub enum Akce {
    Novy,
    Otevrit,
    Zavrit,
    Prepsat,
}

pub enum Volba {
    Nic,
    Ulozit,
    Pokracovat,
    Zrusit,
}

/// Zápis přes dočasný soubor, aby pád nebo plný disk nezničil původní.
pub fn zapis(cesta: &str, obsah: &str) -> std::io::Result<()> {
    let tmp = format!("{cesta}.tmp");
    std::fs::write(&tmp, obsah)?;
    std::fs::rename(&tmp, cesta)
}

/// Zápis na `cesta` by přepsal soubor, který nemáme otevřený.
pub fn prepise_cizi(cesta: &str, otevreny: Option<&str>) -> bool {
    otevreny != Some(cesta) && Path::new(cesta).exists()
}

/// Kam se při ukončení odloží neuložená práce.
pub fn zaloha(cesta: &str) -> String {
    format!("{cesta}.neulozeno")
}

/// Text upozornění, když existuje záloha novější než soubor.
pub fn upozorneni(cesta: &str) -> Option<String> {
    let cas = |p: &str| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let z = zaloha(cesta);
    let novejsi = cas(&z).is_some_and(|z| cas(cesta).is_none_or(|s| z > s));
    novejsi.then(|| format!("Neuložené změny z minula jsou v {z}"))
}

/// Systémový dialog otevření (`ulozit` = false) nebo uložení; None = zrušeno.
pub fn vyber_soubor(cesta: &str, ulozit: bool) -> Option<String> {
    let p = Path::new(cesta);
    let mut d = rfd::FileDialog::new().add_filter("Síť (RON)", &["ron"]);
    if let Some(dir) = p.parent().filter(|d| d.is_dir()) {
        d = d.set_directory(dir);
    }
    let vybrano = if ulozit {
        if let Some(jmeno) = p.file_name() {
            d = d.set_file_name(jmeno.to_string_lossy());
        }
        d.save_file()
    } else {
        d.pick_file()
    };
    vybrano?.into_os_string().into_string().ok()
}

pub fn dialog(ctx: &egui::Context, akce: Akce, cesta: &str, lze_ulozit: bool) -> Volba {
    let mut volba = Volba::Nic;
    let m = egui::Modal::new(egui::Id::new("potvrzeni")).show(ctx, |ui| {
        let pokracovat = if akce == Akce::Prepsat {
            ui.label(format!("Soubor {cesta} už existuje a není to ten otevřený."));
            "Přepsat"
        } else {
            ui.label("Síť má neuložené změny.");
            "Zahodit změny"
        };
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if lze_ulozit && akce != Akce::Prepsat && ui.button("Uložit").clicked() {
                volba = Volba::Ulozit;
            }
            if ui.button(pokracovat).clicked() {
                volba = Volba::Pokracovat;
            }
            if ui.button("Zrušit").clicked() {
                volba = Volba::Zrusit;
            }
        });
    });
    if m.should_close() {
        volba = Volba::Zrusit;
    }
    volba
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zapis_a_ochrana_prepsani() {
        let p = std::env::temp_dir().join(format!("ems-{}.ron", std::process::id()));
        let p = p.to_str().unwrap();
        assert!(!prepise_cizi(p, None));
        zapis(p, "a").unwrap();
        assert_eq!(std::fs::read_to_string(p).unwrap(), "a");
        assert!(prepise_cizi(p, None));
        assert!(!prepise_cizi(p, Some(p)));
        std::fs::remove_file(p).unwrap();
    }
}
