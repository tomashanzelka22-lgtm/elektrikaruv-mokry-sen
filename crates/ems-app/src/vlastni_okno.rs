//! Okno „Vlastní součástka“: výběr kategorie, zadání hodnot, kontrola a uložení do `vlastni.ron`.

use eframe::egui::{self, Color32};
use ems_model::vlastni::{self, Chovani, DruhOchrany, Formular, Kategorie, VolbaZnacky, DRUHY_KOMP_FORM};
use ems_model::{SwitchKind, TvarZnacky, VectorGroup};

use crate::symbols;

/// Co se v okně stalo.
pub enum Vysledek {
    Nic,
    Zavrit,
    /// Uloženo (název položky, kategorie).
    Ulozeno(String),
}

/// Textové pole s popiskem v jedné řádce.
fn pole(ui: &mut egui::Ui, popis: &str, text: &mut String) {
    ui.horizontal(|ui| {
        ui.label(popis);
        ui.add(egui::TextEdit::singleline(text).desired_width(90.0));
    });
}

fn trafo_label(v: VectorGroup) -> String {
    format!("{v:?}")
}

/// Náhled značky (jen vlastní kategorie).
fn nahled(ui: &mut egui::Ui, f: &Formular) {
    let z = f.znacka();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(60.0, 34.0), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    let sty = symbols::Sty {
        stroke: egui::Stroke::new(1.8_f32, ui.visuals().text_color()),
        bg: ui.visuals().extreme_bg_color,
        scale: 1.0,
    };
    symbols::znacka(&painter, rect.center(), egui::vec2(15.0, 10.0), &z, &sty);
}

/// Záložka „Moje součástky“: všechny položky z `vlastni.ron` s tlačítky Upravit a Smazat.
fn seznam(ui: &mut egui::Ui, f: &mut Formular, chyba: &mut Option<String>) {
    let radky = vlastni::vypis_uzivatele();
    if let Some(e) = chyba.as_ref() {
        ui.colored_label(Color32::from_rgb(220, 50, 50), e);
    }
    if radky.is_empty() {
        ui.label("Zatím nemáte žádné vlastní součástky.");
        return;
    }
    let mut upravit: Option<(Kategorie, String)> = None;
    let mut smazat: Option<(Kategorie, String)> = None;
    egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
        for r in &radky {
            ui.horizontal(|ui| {
                let kat = if r.podkategorie.is_empty() { r.kategorie.label().to_string() } else { format!("{} – {}", r.kategorie.label(), r.podkategorie) };
                ui.label(egui::RichText::new(&r.nazev).strong());
                ui.weak(kat);
                if !r.vyrobce.is_empty() {
                    ui.weak(&r.vyrobce);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let klic = (r.kategorie, r.nazev.clone());
                    if f.mazani.as_ref() == Some(&klic) {
                        ui.label("Opravdu smazat?");
                        if ui.button("Ano").clicked() {
                            smazat = Some(klic.clone());
                        }
                        if ui.button("Ne").clicked() {
                            f.mazani = None;
                        }
                    } else {
                        if ui.button("Smazat").clicked() {
                            f.mazani = Some(klic.clone());
                        }
                        if ui.button("Upravit").clicked() {
                            upravit = Some(klic);
                        }
                    }
                });
            });
        }
    });
    if let Some((k, n)) = smazat {
        match vlastni::smaz_a_prenacti(k, &n) {
            Ok(()) => {
                *chyba = None;
                if f.uprava.as_ref() == Some(&(k, n)) {
                    f.uprava = None;
                }
            }
            Err(e) => *chyba = Some(e),
        }
        f.mazani = None;
    }
    if let Some((k, n)) = upravit {
        match ems_model::library::user_dir().ok_or("Nelze zjistit domovskou složku (HOME)".to_string()).and_then(|d| vlastni::do_formulare(&d, k, &n)) {
            Ok(nf) => {
                *f = nf;
                *chyba = None;
            }
            Err(e) => *chyba = Some(e),
        }
    }
}

/// Vykreslí okno. `otevrene` = None → zavřeno. Vrací, co se stalo.
pub fn okno(ctx: &egui::Context, otevrene: &mut Option<Formular>, chyba_ulozeni: &mut Option<String>) -> Vysledek {
    let Some(f) = otevrene.as_mut() else {
        return Vysledek::Nic;
    };
    let mut vysledek = Vysledek::Nic;
    let mut open = true;
    egui::Window::new("Vlastní součástka")
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_width(340.0)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut f.seznam, false, if f.uprava.is_some() { "Úprava součástky" } else { "Nová součástka" });
                ui.selectable_value(&mut f.seznam, true, "Moje součástky");
            });
            ui.separator();
            if f.seznam {
                seznam(ui, f, chyba_ulozeni);
                return;
            }
            ui.horizontal(|ui| {
                ui.label("Kategorie");
                egui::ComboBox::from_id_salt("vlastni_kategorie")
                    .selected_text(f.kategorie.label())
                    .show_ui(ui, |ui| {
                        for k in Kategorie::ALL {
                            ui.selectable_value(&mut f.kategorie, k, k.label());
                        }
                    });
            });
            ui.horizontal(|ui| {
                ui.label("Název");
                ui.add(egui::TextEdit::singleline(&mut f.nazev).desired_width(220.0));
            });
            ui.horizontal(|ui| {
                ui.label("Výrobce");
                ui.add(egui::TextEdit::singleline(&mut f.vyrobce).hint_text(vlastni::VYROBCE_VYCHOZI).desired_width(220.0));
            });
            ui.separator();
            match f.kategorie {
                Kategorie::Kabel => {
                    ui.horizontal(|ui| {
                        ui.label("Skupina");
                        egui::ComboBox::from_id_salt("vlastni_skupina").selected_text(f.skupina.clone()).show_ui(ui, |ui| {
                            for g in vlastni::skupiny_kabelu() {
                                ui.selectable_value(&mut f.skupina, g.to_string(), g);
                            }
                        });
                    });
                    pole(ui, "R [Ω/km]", &mut f.r);
                    pole(ui, "X [Ω/km]", &mut f.x);
                    pole(ui, "B [µS/km]", &mut f.b);
                    pole(ui, "Iz [A]", &mut f.iz);
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut f.n, "N");
                        ui.checkbox(&mut f.pe, "PE");
                    });
                    pole(ui, "Un [kV]", &mut f.un);
                }
                Kategorie::Trafo => {
                    pole(ui, "S [MVA]", &mut f.s_mva);
                    pole(ui, "UVN [kV]", &mut f.u_vn);
                    pole(ui, "UNN [kV]", &mut f.u_nn);
                    pole(ui, "uk [%]", &mut f.uk);
                    pole(ui, "Pk [kW]", &mut f.pk);
                    ui.horizontal(|ui| {
                        ui.label("Skupina spojení");
                        egui::ComboBox::from_id_salt("vlastni_vg").selected_text(trafo_label(f.skupina_spojeni)).show_ui(ui, |ui| {
                            for v in VectorGroup::ALL {
                                ui.selectable_value(&mut f.skupina_spojeni, v, trafo_label(v));
                            }
                        });
                    });
                }
                Kategorie::Tlumivka => {
                    pole(ui, "R [Ω]", &mut f.r);
                    pole(ui, "X [Ω]", &mut f.x);
                    pole(ui, "In [A]", &mut f.in_a);
                    pole(ui, "Un [kV]", &mut f.un);
                }
                Kategorie::Spinac => {
                    ui.horizontal(|ui| {
                        ui.label("Druh");
                        egui::ComboBox::from_id_salt("vlastni_spinac").selected_text(f.druh_spinace.label()).show_ui(ui, |ui| {
                            for k in SwitchKind::ALL {
                                ui.selectable_value(&mut f.druh_spinace, k, k.label());
                            }
                        });
                    });
                    pole(ui, "Un [kV]", &mut f.un);
                    pole(ui, "In [A]", &mut f.in_a);
                    pole(ui, "Icw [kA] (0 = neuvedeno)", &mut f.icw);
                    pole(ui, "Icn [kA] (0 = nevypíná zkrat)", &mut f.icn);
                }
                Kategorie::Ochrana => {
                    ui.horizontal(|ui| {
                        ui.label("Druh");
                        egui::ComboBox::from_id_salt("vlastni_ochrana").selected_text(f.druh_ochrany.label()).show_ui(ui, |ui| {
                            for k in DruhOchrany::ALL {
                                ui.selectable_value(&mut f.druh_ochrany, k, k.label());
                            }
                        });
                    });
                    pole(ui, "In [A]", &mut f.in_a);
                    pole(ui, "Icn [kA]", &mut f.icn);
                    pole(ui, "RCD IΔn [mA] (volitelně)", &mut f.rcd_ma);
                }
                Kategorie::Zdroj => {
                    ui.horizontal(|ui| {
                        ui.label("Druh");
                        egui::ComboBox::from_id_salt("vlastni_zdroj").selected_text(f.druh_zdroje.clone()).show_ui(ui, |ui| {
                            for d in ems_model::zdroje_lib::DRUHY_ZDROJU {
                                ui.selectable_value(&mut f.druh_zdroje, d.to_string(), *d);
                            }
                        });
                    });
                    pole(ui, "P [kW]", &mut f.p_kw);
                    pole(ui, "S [kVA]", &mut f.s_kva);
                    pole(ui, "Un [kV]", &mut f.un);
                    ui.horizontal(|ui| {
                        ui.label("Fází");
                        ui.radio_value(&mut f.faze, 1, "1");
                        ui.radio_value(&mut f.faze, 3, "3");
                    });
                }
                Kategorie::Kompenzace => {
                    ui.horizontal(|ui| {
                        ui.label("Druh");
                        egui::ComboBox::from_id_salt("vlastni_komp").selected_text(f.druh_komp.clone()).show_ui(ui, |ui| {
                            for d in DRUHY_KOMP_FORM {
                                ui.selectable_value(&mut f.druh_komp, d.to_string(), d);
                            }
                        });
                    });
                    if f.druh_komp == vlastni::AKTIVNI_FILTR {
                        ui.label("Aktivní filtr: Q = 0 (jalový výkon se nezadává).");
                    } else {
                        pole(ui, "Q [kvar] (kladné = kapacitní dodávka)", &mut f.q_kvar);
                    }
                    pole(ui, "Un [kV]", &mut f.un);
                }
                Kategorie::Vlastni => {
                    ui.horizontal(|ui| {
                        ui.label("Název kategorie");
                        ui.add(egui::TextEdit::singleline(&mut f.kat_nazev).desired_width(180.0));
                    });
                    ui.horizontal(|ui| {
                        ui.label("Chování ve výpočtu");
                        egui::ComboBox::from_id_salt("vlastni_chovani").selected_text(f.chovani.label()).show_ui(ui, |ui| {
                            for c in Chovani::ALL {
                                ui.selectable_value(&mut f.chovani, c, c.label());
                            }
                        });
                    });
                    match f.chovani {
                        Chovani::Seriovy => {
                            pole(ui, "R [Ω]", &mut f.r);
                            pole(ui, "X [Ω]", &mut f.x);
                            pole(ui, "In [A]", &mut f.in_a);
                            pole(ui, "Un [kV]", &mut f.un);
                        }
                        Chovani::Zatez => {
                            pole(ui, "P [kW]", &mut f.p_kw);
                            pole(ui, "Q [kvar]", &mut f.q_kvar);
                        }
                        Chovani::Zdroj => pole(ui, "P [kW]", &mut f.p_kw),
                    }
                    ui.separator();
                    ui.label("Značka ve schématu");
                    ui.radio_value(&mut f.volba_znacky, VolbaZnacky::Univerzalni, "Univerzální značka (obdélník s názvem kategorie)");
                    ui.radio_value(&mut f.volba_znacky, VolbaZnacky::Vlastni, "Vlastní značka");
                    if f.volba_znacky == VolbaZnacky::Vlastni {
                        ui.horizontal(|ui| {
                            ui.label("Tvar");
                            egui::ComboBox::from_id_salt("vlastni_tvar").selected_text(f.tvar.label()).show_ui(ui, |ui| {
                                for t in TvarZnacky::ALL {
                                    ui.selectable_value(&mut f.tvar, t, t.label());
                                }
                            });
                        });
                        ui.horizontal(|ui| {
                            ui.label("Text (max. 4 znaky)");
                            ui.add(egui::TextEdit::singleline(&mut f.text_znacky).char_limit(4).desired_width(50.0));
                        });
                    }
                    ui.horizontal(|ui| {
                        ui.label("Náhled");
                        nahled(ui, f);
                    });
                }
            }
            ui.separator();
            let chyby = f.chyby();
            for c in &chyby {
                ui.colored_label(Color32::from_rgb(220, 50, 50), c);
            }
            if let Some(e) = chyba_ulozeni.as_ref() {
                ui.colored_label(Color32::from_rgb(220, 50, 50), e);
            }
            ui.horizontal(|ui| {
                if ui.add_enabled(chyby.is_empty(), egui::Button::new("Uložit")).clicked() {
                    let nazev = f.nazev.trim().to_string();
                    match vlastni::uloz_formular(f) {
                        Ok(()) => vysledek = Vysledek::Ulozeno(nazev),
                        Err(e) => *chyba_ulozeni = Some(e),
                    }
                }
                if ui.button("Zrušit").clicked() {
                    vysledek = Vysledek::Zavrit;
                }
            });
        });
    if !open {
        vysledek = Vysledek::Zavrit;
    }
    vysledek
}
