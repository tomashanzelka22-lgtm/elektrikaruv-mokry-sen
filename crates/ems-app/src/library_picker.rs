//! Výběr prvku z knihovny (vyhledávání, filtr podle napětí a výrobce).

use eframe::egui;
use ems_model::library::{self, CableType, TrafoType};
use ems_model::prvky_lib::{self, ReactorType, SwitchType};
use ems_model::ochrany_lib::{self, ProtType};
use ems_model::motory_lib::{self, MotorType};
use ems_model::zdroje_lib::{self, KompenzaceType, ZdrojType};
use ems_model::vlastni::{self, VlastniType};

#[derive(Debug, Clone, Copy)]
pub enum Pick {
    Cable(&'static CableType),
    Trafo(&'static TrafoType),
    Reactor(&'static ReactorType),
    Switch(&'static SwitchType),
    Ochrana(&'static ProtType),
    Zdroj(&'static ZdrojType),
    Kompenzace(&'static KompenzaceType),
    Motor(&'static MotorType),
    /// Položka vlastní kategorie.
    Vlastni(&'static VlastniType),
}

/// Stav výběru (držený v App).
#[derive(Debug, Default)]
pub struct PickerState {
    pub search: String,
    /// Filtr napěťové hladiny [kV]; None = vše.
    pub filter_kv: Option<f64>,
    /// Filtr výrobce; None = všichni.
    pub maker: Option<&'static str>,
}

/// Napěťové pásmo: 0 = NN (≤1 kV), 1 = VN (≤52), 2 = VVN (≤150), 3 = ZVN (>150).
fn band(kv: f64) -> u8 {
    if kv <= 1.0 {
        0
    } else if kv <= 52.0 {
        1
    } else if kv <= 150.0 {
        2
    } else {
        3
    }
}

/// Číslo s desetinnou čárkou, nejvýše `max_dec` desetinných míst, bez zbytečných nul.
fn num(v: f64, max_dec: usize) -> String {
    let mut s = format!("{:.*}", max_dec, v);
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    s.replace('.', ",")
}

fn strip_diacritics(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'á' | 'ä' => 'a',
            'č' => 'c',
            'ď' => 'd',
            'é' | 'ě' => 'e',
            'í' => 'i',
            'ň' => 'n',
            'ó' | 'ö' => 'o',
            'ř' => 'r',
            'š' => 's',
            'ť' => 't',
            'ú' | 'ů' | 'ü' => 'u',
            'ý' => 'y',
            'ž' => 'z',
            c => c,
        })
        .collect()
}

fn norm(s: &str) -> String {
    strip_diacritics(&s.to_lowercase())
}

fn matches_search(needle: &str, fields: &[&str]) -> bool {
    needle.is_empty() || fields.iter().any(|f| norm(f).contains(needle))
}

fn same(a: Option<Pick>, b: Pick) -> bool {
    match (a, b) {
        (Some(Pick::Cable(x)), Pick::Cable(y)) => x.name == y.name,
        (Some(Pick::Trafo(x)), Pick::Trafo(y)) => x.name == y.name,
        (Some(Pick::Reactor(x)), Pick::Reactor(y)) => x.name == y.name,
        (Some(Pick::Switch(x)), Pick::Switch(y)) => x.name == y.name,
        (Some(Pick::Ochrana(x)), Pick::Ochrana(y)) => x.name == y.name,
        (Some(Pick::Zdroj(x)), Pick::Zdroj(y)) => x.name == y.name,
        (Some(Pick::Kompenzace(x)), Pick::Kompenzace(y)) => x.name == y.name,
        (Some(Pick::Motor(x)), Pick::Motor(y)) => x.name == y.name,
        (Some(Pick::Vlastni(x)), Pick::Vlastni(y)) => x.name == y.name,
        _ => false,
    }
}

/// Výrobci v knihovně (kabely, trafa, tlumivky, spínací prvky), v pořadí prvního výskytu.
fn makers() -> Vec<&'static str> {
    let mut v: Vec<&'static str> = Vec::new();
    let all = library::cables()
        .iter()
        .map(|c| c.vyrobce)
        .chain(library::trafos().iter().map(|t| t.vyrobce))
        .chain(prvky_lib::tlumivky().iter().map(|t| t.vyrobce))
        .chain(prvky_lib::spinace().iter().map(|t| t.vyrobce))
        .chain(ochrany_lib::ochrany().iter().map(|t| t.vyrobce))
        .chain(zdroje_lib::zdroje().iter().map(|t| t.vyrobce))
        .chain(zdroje_lib::kompenzace().iter().map(|t| t.vyrobce))
        .chain(motory_lib::motory().iter().map(|t| t.vyrobce));
    for m in all {
        if !v.contains(&m) {
            v.push(m);
        }
    }
    v
}

/// Položka seznamu: klik ji vybere, tahem jde přetáhnout na plátno.
fn item(ui: &mut egui::Ui, current: Option<Pick>, p: Pick, label: impl Into<egui::WidgetText>) -> egui::Response {
    let resp = ui.selectable_label(same(current, p), label).interact(egui::Sense::click_and_drag());
    resp.dnd_set_drag_payload(p);
    resp.on_hover_text(hover(p))
}

/// Seznam kabelů a trafa z knihovny s vyhledáváním a filtrem.
/// `current` = právě zvolená položka (zvýrazní se). Vrací novou volbu při kliknutí.
pub fn picker(ui: &mut egui::Ui, state: &mut PickerState, current: Option<Pick>) -> Option<Pick> {
    let mut result = None;

    ui.add(
        egui::TextEdit::singleline(&mut state.search)
            .hint_text("hledat… (např. cyky 5×2,5, nkt, 630 kVA, vypínač, tlumivka)")
            .desired_width(f32::INFINITY),
    );

    ui.horizontal_wrapped(|ui| {
        let chips: [(&str, Option<f64>); 5] = [
            ("Vše", None),
            ("NN", Some(0.4)),
            ("VN", Some(22.0)),
            ("VVN", Some(110.0)),
            ("ZVN", Some(400.0)),
        ];
        for (label, kv) in chips {
            let on = state.filter_kv.map(band) == kv.map(band);
            if ui.selectable_label(on, label).clicked() {
                state.filter_kv = kv;
            }
        }
    });
    ui.horizontal(|ui| {
        ui.label("Výrobce");
        egui::ComboBox::from_id_salt("library_picker_maker")
            .selected_text(state.maker.unwrap_or("Všichni"))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut state.maker, None, "Všichni");
                for m in makers() {
                    ui.selectable_value(&mut state.maker, Some(m), m);
                }
            });
    });

    let needle = norm(state.search.trim());
    let want_band = state.filter_kv.map(band);
    let maker = state.maker;
    // při hledání rozbalit vše, jinak nechat na uživateli
    let force_open = (!needle.is_empty()).then_some(true);

    egui::ScrollArea::vertical()
        .id_salt("library_picker_scroll")
        .max_height(420.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            let cables: Vec<&'static CableType> = library::cables()
                .iter()
                .filter(|c| want_band.is_none_or(|b| band(c.u_nom_kv) == b))
                .filter(|c| maker.is_none_or(|m| c.vyrobce == m))
                .filter(|c| matches_search(&needle, &[c.name, c.group, c.vyrobce, c.rada]))
                .collect();
            egui::CollapsingHeader::new(format!("Kabely a vedení ({})", cables.len()))
                .id_salt("library_picker_cables")
                .default_open(true)
                .show(ui, |ui| {
                    let mut groups: Vec<&'static str> = Vec::new();
                    for c in &cables {
                        if !groups.contains(&c.group) {
                            groups.push(c.group);
                        }
                    }
                    for g in groups {
                        ui.label(egui::RichText::new(g).strong());
                        // podskupiny: výrobce + řada (u jednotlivých položek jen výrobce)
                        let mut series: Vec<(&'static str, &'static str)> = Vec::new();
                        for c in cables.iter().filter(|c| c.group == g) {
                            if !series.contains(&(c.vyrobce, c.rada)) {
                                series.push((c.vyrobce, c.rada));
                            }
                        }
                        for (m, r) in series {
                            let items: Vec<&'static CableType> =
                                cables.iter().copied().filter(|c| c.group == g && c.vyrobce == m && c.rada == r).collect();
                            let title = if r.is_empty() { m.to_string() } else { format!("{m} {r}") };
                            egui::CollapsingHeader::new(format!("{title} ({})", items.len()))
                                .id_salt(("library_series", g, m, r))
                                .open(force_open)
                                .show(ui, |ui| {
                                    let prefix = format!("{title} ");
                                    for c in items {
                                        let p = Pick::Cable(c);
                                        let label = c.name.strip_prefix(prefix.as_str()).unwrap_or(c.name);
                                        let resp = item(ui, current, p, label);
                                        if resp.clicked() {
                                            result = Some(p);
                                        }
                                    }
                                });
                        }
                    }
                });
            let trafos: Vec<&'static TrafoType> = library::trafos()
                .iter()
                .filter(|t| want_band.is_none_or(|b| band(t.params.u_hv_kv) == b))
                .filter(|t| maker.is_none_or(|m| t.vyrobce == m))
                .filter(|t| matches_search(&needle, &[t.name, t.vyrobce]))
                .collect();
            egui::CollapsingHeader::new(format!("Transformátory ({})", trafos.len()))
                .id_salt("library_picker_trafos")
                .default_open(true)
                .show(ui, |ui| {
                    for t in trafos {
                        let p = Pick::Trafo(t);
                        let r = item(ui, current, p, t.name);
                        if r.clicked() {
                            result = Some(p);
                        }
                    }
                });
            let reactors: Vec<&'static ReactorType> = prvky_lib::tlumivky()
                .iter()
                .filter(|t| want_band.is_none_or(|b| band(t.params.un_kv) == b))
                .filter(|t| maker.is_none_or(|m| t.vyrobce == m))
                .filter(|t| matches_search(&needle, &[t.name, t.vyrobce, t.rada]))
                .collect();
            egui::CollapsingHeader::new(format!("Tlumivky ({})", reactors.len()))
                .id_salt("library_picker_reactors")
                .default_open(false)
                .open(force_open)
                .show(ui, |ui| {
                    for t in reactors {
                        let p = Pick::Reactor(t);
                        if item(ui, current, p, t.name).clicked() {
                            result = Some(p);
                        }
                    }
                });
            let switches: Vec<&'static SwitchType> = prvky_lib::spinace()
                .iter()
                .filter(|t| want_band.is_none_or(|b| band(t.params.un_kv) == b))
                .filter(|t| maker.is_none_or(|m| t.vyrobce == m))
                .filter(|t| matches_search(&needle, &[t.name, t.vyrobce, t.rada, t.params.kind.label()]))
                .collect();
            egui::CollapsingHeader::new(format!("Spínací prvky ({})", switches.len()))
                .id_salt("library_picker_switches")
                .default_open(false)
                .open(force_open)
                .show(ui, |ui| {
                    for t in switches {
                        let p = Pick::Switch(t);
                        let label = format!("{} · {}", t.params.kind.label(), t.name);
                        if item(ui, current, p, label).clicked() {
                            result = Some(p);
                        }
                    }
                });

            // ochrany jsou jen NN
            let ochrany: Vec<Row> = ochrany_lib::ochrany()
                .iter()
                .filter(|_| want_band.is_none_or(|b| b == 0))
                .filter(|t| maker.is_none_or(|m| t.vyrobce == m))
                .filter(|t| matches_search(&needle, &[t.name, t.vyrobce, t.rada, t.druh]))
                .map(|t| Row { group: t.druh, series: series_title(t.vyrobce, t.rada), name: t.name, pick: Pick::Ochrana(t) })
                .collect();
            grouped_section(ui, "Jističe a pojistky", "library_picker_prot", ochrany, current, force_open, &mut result);
            let zdroje: Vec<Row> = zdroje_lib::zdroje()
                .iter()
                .filter(|t| want_band.is_none_or(|b| band(t.un_kv) == b))
                .filter(|t| maker.is_none_or(|m| t.vyrobce == m))
                .filter(|t| matches_search(&needle, &[t.name, t.vyrobce, t.rada, t.druh]))
                .map(|t| Row { group: t.druh, series: series_title(t.vyrobce, t.rada), name: t.name, pick: Pick::Zdroj(t) })
                .collect();
            grouped_section(ui, "Zdroje", "library_picker_gen", zdroje, current, force_open, &mut result);
            let komp: Vec<Row> = zdroje_lib::kompenzace()
                .iter()
                .filter(|t| want_band.is_none_or(|b| band(t.un_kv) == b))
                .filter(|t| maker.is_none_or(|m| t.vyrobce == m))
                .filter(|t| matches_search(&needle, &[t.name, t.vyrobce, t.rada, t.druh]))
                .map(|t| Row { group: t.druh, series: series_title(t.vyrobce, t.rada), name: t.name, pick: Pick::Kompenzace(t) })
                .collect();
            grouped_section(ui, "Kompenzace a filtry", "library_picker_comp", komp, current, force_open, &mut result);
            let motory: Vec<Row> = motory_lib::motory()
                .iter()
                .filter(|t| want_band.is_none_or(|b| band(t.un_kv) == b))
                .filter(|t| maker.is_none_or(|m| t.vyrobce == m))
                .filter(|t| matches_search(&needle, &[t.name, t.vyrobce, t.rada]))
                .map(|t| Row { group: "Asynchronní motor", series: series_title(t.vyrobce, t.rada), name: t.name, pick: Pick::Motor(t) })
                .collect();
            grouped_section(ui, "Motory", "library_picker_motory", motory, current, force_open, &mut result);
            let vlastni_rows: Vec<Row> = vlastni::vlastni()
                .iter()
                .filter(|t| t.chovani != vlastni::Chovani::Seriovy || want_band.is_none_or(|b| band(t.hodnoty.un_kv) == b))
                .filter(|t| matches_search(&needle, &[t.name, t.kategorie]))
                .map(|t| Row { group: t.kategorie, series: t.chovani.label().to_string(), name: t.name, pick: Pick::Vlastni(t) })
                .collect();
            grouped_section(ui, "Vlastní", "library_picker_vlastni", vlastni_rows, current, force_open, &mut result);
        });

    let warns: Vec<&String> = library::warnings()
        .iter()
        .chain(prvky_lib::warnings())
        .chain(ochrany_lib::warnings())
        .chain(zdroje_lib::warnings())
        .chain(motory_lib::warnings())
        .collect();
    if !warns.is_empty() {
        ui.colored_label(egui::Color32::from_rgb(220, 140, 40), format!("Knihovna: {} chyb při načítání", warns.len()))
            .on_hover_text(warns.iter().map(|w| w.as_str()).collect::<Vec<_>>().join("\n"));
    }
    if let Some(d) = library::user_dir() {
        ui.small(format!("Vlastní položky: soubory .ron ve složce {}", d.display()));
    }

    result
}

/// Řádek seskupeného seznamu: skupina (druh) → řada → položka.
struct Row {
    group: &'static str,
    series: String,
    name: &'static str,
    pick: Pick,
}

fn series_title(vyrobce: &str, rada: &str) -> String {
    if rada.is_empty() { vyrobce.to_string() } else { format!("{vyrobce} {rada}") }
}

/// Sbalitelná sekce: druh (tučně) → řady (sbalitelné) → položky (bez opakování názvu řady).
fn grouped_section(
    ui: &mut egui::Ui,
    title: &str,
    id: &'static str,
    rows: Vec<Row>,
    current: Option<Pick>,
    force_open: Option<bool>,
    result: &mut Option<Pick>,
) {
    egui::CollapsingHeader::new(format!("{title} ({})", rows.len()))
        .id_salt(id)
        .default_open(false)
        .open(force_open)
        .show(ui, |ui| {
            let mut groups: Vec<&'static str> = Vec::new();
            for r in &rows {
                if !groups.contains(&r.group) {
                    groups.push(r.group);
                }
            }
            for g in groups {
                ui.label(egui::RichText::new(g).strong());
                let mut series: Vec<&str> = Vec::new();
                for r in rows.iter().filter(|r| r.group == g) {
                    if !series.contains(&r.series.as_str()) {
                        series.push(r.series.as_str());
                    }
                }
                for se in series {
                    let items: Vec<&Row> = rows.iter().filter(|r| r.group == g && r.series == se).collect();
                    egui::CollapsingHeader::new(format!("{se} ({})", items.len()))
                        .id_salt((id, g, se))
                        .open(force_open)
                        .show(ui, |ui| {
                            let prefix = format!("{se} ");
                            for r in items {
                                let label = r.name.strip_prefix(prefix.as_str()).unwrap_or(r.name);
                                if item(ui, current, r.pick, label).clicked() {
                                    *result = Some(r.pick);
                                }
                            }
                        });
                }
            }
        });
}

/// Tooltip: popis + výrobce a zdroj hodnot.
fn hover(p: Pick) -> String {
    let (vyrobce, zdroj) = match p {
        Pick::Cable(c) => (c.vyrobce, c.zdroj),
        Pick::Trafo(t) => (t.vyrobce, t.zdroj),
        Pick::Reactor(t) => (t.vyrobce, t.zdroj),
        Pick::Switch(t) => (t.vyrobce, t.zdroj),
        Pick::Ochrana(t) => (t.vyrobce, t.zdroj),
        Pick::Zdroj(t) => (t.vyrobce, t.zdroj),
        Pick::Kompenzace(t) => (t.vyrobce, t.zdroj),
        Pick::Motor(t) => (t.vyrobce, t.zdroj),
        Pick::Vlastni(_) => (vlastni::VYROBCE_VYCHOZI, vlastni::ZDROJ_TEXT),
    };
    let mut s = format!("{}\nVýrobce: {vyrobce}", describe(p));
    if !zdroj.is_empty() {
        s.push_str(&format!("\nZdroj: {zdroj}"));
    }
    s
}

/// Krátký popis položky pro tooltip/stavový řádek, např. "CYKY 5×2,5 · R 7,41 Ω/km · X 0,08 · Iz 27 A · N+PE".
pub fn describe(p: Pick) -> String {
    match p {
        Pick::Cable(c) => {
            let mut s = format!(
                "{} · R {} Ω/km · X {} · Iz {} A",
                c.name,
                num(c.r_ohm_km, 3),
                num(c.x_ohm_km, 3),
                num(c.iz_a, 0)
            );
            if c.b_us_km > 0.0 {
                s.push_str(&format!(" · B {} µS/km", num(c.b_us_km, 1)));
            }
            let flags = match (c.has_neutral, c.has_pe) {
                (true, true) => Some("N+PE"),
                (true, false) => Some("PEN"),
                (false, true) => Some("PE"),
                (false, false) => None,
            };
            if let Some(f) = flags {
                s.push_str(" · ");
                s.push_str(f);
            }
            s.push_str(if c.overeno { " · ověřeno" } else { " · typické hodnoty" });
            s
        }
        Pick::Trafo(t) => {
            let q = &t.params;
            // Velká trafa v MVA, distribuční v kVA.
            let s = if q.s_mva >= 10.0 { format!("{} MVA", num(q.s_mva, 1)) } else { format!("{} kVA", num(q.s_mva * 1000.0, 0)) };
            format!(
                "{} · {}/{} kV · uk {} % · Pk {} kW · {:?}",
                s,
                num(q.u_hv_kv, 2),
                num(q.u_lv_kv, 2),
                num(q.uk_pct, 2),
                num(q.pk_kw, 2),
                q.vector_group
            )
        }
        Pick::Reactor(t) => {
            let q = &t.params;
            format!(
                "{} · R {} Ω · X {} Ω · In {} A · Un {} kV{}",
                t.name,
                num(q.r_ohm, 4),
                num(q.x_ohm, 3),
                num(q.in_a, 0),
                num(q.un_kv, 1),
                if t.overeno { " · ověřeno" } else { " · typické hodnoty" }
            )
        }
        Pick::Switch(t) => {
            let q = &t.params;
            let mut s = format!("{} · {} · Un {} kV · In {} A", q.kind.label(), t.name, num(q.un_kv, 2), num(q.in_a, 0));
            if q.icw_ka > 0.0 {
                s.push_str(&format!(" · Icw {} kA", num(q.icw_ka, 1)));
            }
            if q.icn_ka > 0.0 {
                s.push_str(&format!(" · Icn {} kA", num(q.icn_ka, 1)));
            }
            s.push_str(if t.overeno { " · ověřeno" } else { " · typické hodnoty" });
            s
        }
        Pick::Ochrana(t) => {
            let q = &t.protection;
            let mut s = format!("{} · {} · In {} A · Icn {} kA", t.druh, t.name, num(q.in_a, 0), num(q.icn_ka, 0));
            if let Some(ma) = q.rcd_ma {
                s.push_str(&format!(" · IΔn {} mA", num(ma, 0)));
            }
            s
        }
        Pick::Zdroj(t) => format!(
            "{} · {} · P {} kW · S {} kVA · {} kV · {}f",
            t.druh,
            t.name,
            num(t.p_mw * 1e3, 1),
            num(t.s_mva * 1e3, 1),
            num(t.un_kv, 2),
            t.faze
        ),
        Pick::Motor(t) => format!(
            "Motor · {} · P {} kW · cos φ {} · η {} % · Ia/In {} · {} kV",
            t.name,
            num(t.p_kw, 2),
            num(t.cos_phi, 2),
            num(t.ucinnost * 100.0, 1),
            num(t.ia_in, 1),
            num(t.un_kv, 2)
        ),
        Pick::Kompenzace(t) => format!("{} · {} · Q {} kvar · {} kV", t.druh, t.name, num(t.q_mvar * 1e3, 1), num(t.un_kv, 2)),
        Pick::Vlastni(t) => {
            let h = &t.hodnoty;
            let v = match t.chovani {
                vlastni::Chovani::Seriovy => format!(
                    "R {} Ω · X {} Ω · In {} A · Un {} kV",
                    num(h.r_ohm, 4),
                    num(h.x_ohm, 3),
                    num(h.in_a, 0),
                    num(h.un_kv, 2)
                ),
                vlastni::Chovani::Zatez => format!("P {} kW · Q {} kvar", num(h.p_kw, 2), num(h.q_kvar, 2)),
                vlastni::Chovani::Zdroj => format!("P {} kW", num(h.p_kw, 2)),
            };
            format!("{} · {} ({}) · {v}", t.kategorie, t.name, t.chovani.label())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn band_boundaries() {
        assert_eq!(band(0.4), 0);
        assert_eq!(band(1.0), 0);
        assert_eq!(band(1.01), 1);
        assert_eq!(band(22.0), 1);
        assert_eq!(band(52.0), 1);
        assert_eq!(band(52.1), 2);
        assert_eq!(band(110.0), 2);
        assert_eq!(band(150.0), 2);
        assert_eq!(band(150.1), 3);
        assert_eq!(band(400.0), 3);
    }

    #[test]
    fn decimal_comma() {
        assert_eq!(num(7.41, 3), "7,41");
        assert_eq!(num(27.0, 0), "27");
        assert_eq!(num(0.4, 2), "0,4");
        assert_eq!(num(6.5, 2), "6,5");
        assert_eq!(num(630.0, 0), "630");
    }

    #[test]
    fn describe_reactor_and_switch() {
        let t = prvky_lib::tlumivky().first().unwrap();
        let d = describe(Pick::Reactor(t));
        assert!(d.contains("Ω") && d.contains("In") && d.contains("typické"), "{d}");
        let q = prvky_lib::spinace().iter().find(|s| s.params.icn_ka > 0.0).unwrap();
        let d = describe(Pick::Switch(q));
        assert!(d.contains("Icn") && d.contains("kA"), "{d}");
        assert!(same(Some(Pick::Switch(q)), Pick::Switch(q)));
        assert!(!same(Some(Pick::Switch(q)), Pick::Reactor(t)));
        assert!(makers().contains(&t.vyrobce));
    }

    #[test]
    fn diacritics() {
        assert_eq!(norm("Transformátory ŘŽ"), "transformatory rz");
    }
}
