//! Export kusovníku (CSV) a protokolu (PDF).

use crate::dxf::{self, Kreslic};
use ems_model::{library, ochrany_lib, prvky_lib, BranchKind, Network};
use ems_solver::{PhaseLfResult, ScResult};
use printpdf::{Color, IndirectFontRef, Line, Mm, PdfDocument, PdfLayerReference, Point, Rgb};
use std::collections::BTreeMap;

/// Jeden řádek kusovníku.
#[derive(Debug, Clone, PartialEq)]
pub struct Radek {
    pub typ: String,
    pub nazev: String,
    pub vyrobce: String,
    pub typ_knihovny: String,
    pub parametry: String,
    pub mnozstvi: f64,
    pub jednotka: &'static str,
}

fn radek(typ: &str, nazev: &str, vyrobce: &str, knih: &str, par: String, mn: f64, j: &'static str) -> Radek {
    Radek {
        typ: typ.into(),
        nazev: nazev.into(),
        vyrobce: vyrobce.into(),
        typ_knihovny: knih.into(),
        parametry: par,
        mnozstvi: mn,
        jednotka: j,
    }
}

fn blizko(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6 * a.abs().max(b.abs()).max(1e-9)
}

/// Kusovník sítě: kabely sečtené po typech v metrech, ostatní prvky po kusech.
pub fn kusovnik(net: &Network) -> Vec<Radek> {
    let mut kabely: BTreeMap<String, (String, String, String, f64)> = BTreeMap::new();
    let mut trafa = vec![];
    let mut tlumivky = vec![];
    let mut spinace = vec![];
    let mut ochrany = vec![];
    for b in &net.branches {
        match &b.kind {
            BranchKind::Line(l) => {
                let t = library::cables()
                    .iter()
                    .find(|c| b.name.contains(c.name))
                    .or_else(|| library::cables().iter().find(|c| blizko(c.r_ohm_km, l.r_ohm_km) && blizko(c.x_ohm_km, l.x_ohm_km)));
                let (klic, vyr, knih) = match t {
                    Some(c) => (c.name.to_string(), c.vyrobce.to_string(), c.name.to_string()),
                    None => (
                        format!("Neurčený kabel R={} X={} Ω/km", l.r_ohm_km, l.x_ohm_km),
                        String::new(),
                        String::new(),
                    ),
                };
                let e = kabely.entry(klic).or_insert((vyr, knih, String::new(), 0.0));
                e.3 += l.length_km * 1000.0;
                if !e.2.is_empty() {
                    e.2.push_str(", ");
                }
                e.2.push_str(&b.name);
            }
            BranchKind::Transformer(t) => {
                let k = library::trafos().iter().find(|x| {
                    b.name.contains(x.name)
                        || (blizko(x.params.s_mva, t.s_mva)
                            && blizko(x.params.u_hv_kv, t.u_hv_kv)
                            && blizko(x.params.u_lv_kv, t.u_lv_kv)
                            && blizko(x.params.uk_pct, t.uk_pct))
                });
                trafa.push(radek(
                    "Transformátor",
                    &b.name,
                    k.map_or("", |k| k.vyrobce),
                    k.map_or("", |k| k.name),
                    format!("{} kVA; {}/{} kV; uk {} %", t.s_mva * 1000.0, t.u_hv_kv, t.u_lv_kv, t.uk_pct),
                    1.0,
                    "ks",
                ));
            }
            BranchKind::Reactor(r) => {
                let k = prvky_lib::tlumivky()
                    .iter()
                    .find(|x| b.name.contains(x.name) || (blizko(x.params.x_ohm, r.x_ohm) && blizko(x.params.in_a, r.in_a)));
                tlumivky.push(radek(
                    "Tlumivka",
                    &b.name,
                    k.map_or("", |k| k.vyrobce),
                    k.map_or("", |k| k.name),
                    format!("{} Ω; {} A; {} kV", r.x_ohm, r.in_a, r.un_kv),
                    1.0,
                    "ks",
                ));
            }
            BranchKind::Switch(s) => {
                let k = prvky_lib::spinace().iter().find(|x| {
                    b.name.contains(x.name)
                        || (x.params.kind == s.kind && blizko(x.params.un_kv, s.un_kv) && blizko(x.params.in_a, s.in_a))
                });
                spinace.push(radek(
                    s.kind.label(),
                    &b.name,
                    k.map_or("", |k| k.vyrobce),
                    k.map_or("", |k| k.name),
                    format!("{} kV; {} A", s.un_kv, s.in_a),
                    1.0,
                    "ks",
                ));
            }
        }
        if let Some(p) = &b.protection {
            let k = ochrany_lib::ochrany().iter().find(|x| x.protection == *p);
            ochrany.push(radek(
                "Ochrana",
                &format!("{} ({})", p.label(), b.name),
                k.map_or("", |k| k.vyrobce),
                k.map_or("", |k| k.name),
                format!("In {} A; Icn {} kA", p.in_a, p.icn_ka),
                1.0,
                "ks",
            ));
        }
    }
    let mut v: Vec<Radek> = kabely
        .into_iter()
        .map(|(klic, (vyr, knih, nazvy, m))| radek("Kabel", &format!("{klic} [{nazvy}]"), &vyr, &knih, String::new(), m, "m"))
        .collect();
    v.extend(trafa);
    v.extend(tlumivky);
    v.extend(spinace);
    v.extend(ochrany);
    for l in &net.loads {
        v.push(radek("Zátěž", &l.name, "", "", format!("{} kW; {} kvar", l.p_mw * 1e3, l.q_mvar * 1e3), 1.0, "ks"));
    }
    for m in &net.motory {
        v.push(radek("Motor", &m.name, "", "", format!("{} kW; Ia/In {}", m.p_kw, m.ia_in), 1.0, "ks"));
    }
    for g in &net.gens {
        v.push(radek("Zdroj", &g.name, "", "", format!("{} kW", g.p_mw * 1e3), 1.0, "ks"));
    }
    v
}

fn cz(x: f64) -> String {
    let s = format!("{}", (x * 1000.0).round() / 1000.0);
    s.replace('.', ",")
}

fn pole(s: &str) -> String {
    if s.contains([';', '"', '\n']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// CSV s oddělovačem `;`, UTF-8 s BOM (kvůli Excelu).
pub fn to_csv(radky: &[Radek]) -> String {
    let mut s = String::from("\u{feff}Typ prvku;Název;Výrobce;Typ z knihovny;Parametry;Množství;Jednotka\r\n");
    for r in radky {
        let m = if r.jednotka == "m" { cz((r.mnozstvi * 10.0).round() / 10.0) } else { cz(r.mnozstvi) };
        s.push_str(&format!(
            "{};{};{};{};{};{};{}\r\n",
            pole(&r.typ),
            pole(&r.nazev),
            pole(&r.vyrobce),
            pole(&r.typ_knihovny),
            pole(&r.parametry),
            m,
            r.jednotka
        ));
    }
    s
}

/// Cesta projektu s jinou příponou.
pub fn cesta_s_priponou(path: &str, ext: &str) -> String {
    std::path::Path::new(path).with_extension(ext).to_string_lossy().into_owned()
}

pub fn uloz_csv(net: &Network, path: &str) -> Result<(), String> {
    std::fs::write(path, to_csv(&kusovnik(net))).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- PDF

const FONTY: [&str; 3] = [
    "/System/Library/Fonts/Supplemental/Arial.ttf",
    "/Library/Fonts/Arial Unicode.ttf",
    "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
];

/// Cesta k nalezenému TTF fontu s češtinou.
pub fn najdi_font() -> Option<&'static str> {
    FONTY.iter().copied().find(|p| std::path::Path::new(p).exists())
}

fn datum() -> String {
    let dny = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() / 86400) as i64;
    let z = dny + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{d}. {m}. {y}")
}

const W: f32 = 297.0;
const H: f32 = 210.0;

struct Pisar<'a> {
    doc: &'a printpdf::PdfDocumentReference,
    font: &'a IndirectFontRef,
    vrstva: PdfLayerReference,
    y: f32,
}

impl Pisar<'_> {
    fn nova_stranka(&mut self) {
        let (p, l) = self.doc.add_page(Mm(W), Mm(H), "Strana");
        self.vrstva = self.doc.get_page(p).get_layer(l);
        self.y = H - 15.0;
    }
    fn text(&self, s: &str, x: f32, y: f32, pt: f32) {
        self.vrstva.use_text(s, pt, Mm(x), Mm(y), self.font);
    }
    fn nadpis(&mut self, s: &str) {
        if self.y < 40.0 {
            self.nova_stranka();
        }
        self.y -= 4.0;
        self.text(s, 12.0, self.y, 13.0);
        self.y -= 7.0;
    }
    fn radek(&mut self, bunky: &[String], sloupce: &[f32], pt: f32) {
        if self.y < 14.0 {
            self.nova_stranka();
        }
        for (b, x) in bunky.iter().zip(sloupce) {
            self.text(b, *x, self.y, pt);
        }
        self.y -= 4.6;
    }
    fn tabulka(&mut self, hlavicka: &[&str], sloupce: &[f32], radky: Vec<Vec<String>>) {
        let h: Vec<String> = hlavicka.iter().map(|s| s.to_string()).collect();
        self.radek(&h, sloupce, 8.5);
        for r in radky {
            self.radek(&r, sloupce, 8.0);
        }
        self.y -= 3.0;
    }
}

/// Primitivum schématu v editorových souřadnicích (mm na výkresu DXF).
enum Tvar {
    Cara(Vec<[f32; 2]>, f32),
    Text([f32; 2], f32, String),
}

#[derive(Default)]
struct Zaznam(Vec<Tvar>);

impl Kreslic for Zaznam {
    fn line(&mut self, _: &str, a: [f32; 2], b: [f32; 2]) {
        self.0.push(Tvar::Cara(vec![a, b], 0.0));
    }
    fn circle(&mut self, l: &str, c: [f32; 2], r: f32) {
        self.arc(l, c, r, 0.0, 360.0);
    }
    fn arc(&mut self, _: &str, c: [f32; 2], r: f32, a0: f32, a1: f32) {
        let body = (0..=24).map(|i| {
            let t = (a0 + (a1 - a0) * i as f32 / 24.0).to_radians();
            [c[0] + r * t.cos(), c[1] + r * t.sin()]
        });
        self.0.push(Tvar::Cara(body.collect(), 0.0));
    }
    fn text(&mut self, _: &str, at: [f32; 2], h: f32, s: &str) {
        self.0.push(Tvar::Text(at, h, s.to_string()));
    }
    fn thick(&mut self, _: &str, a: [f32; 2], b: [f32; 2], w: f32) {
        self.0.push(Tvar::Cara(vec![a, b], w));
    }
}

/// Plocha schématu na stránce [mm]: x0, y0, x1, y1 (nad ní je hlavička).
const PLOCHA: [f32; 4] = [12.0, 12.0, W - 12.0, H - 33.0];

/// Schéma z geometrie `dxf::kresli`, zmenšené a vystředěné do `PLOCHA` (PDF: Y nahoru).
fn schema_na_stranku(net: &Network) -> Vec<Tvar> {
    let mut z = Zaznam::default();
    dxf::kresli(net, &mut z);
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    let mut zahrn = |p: [f32; 2]| {
        x0 = x0.min(p[0]);
        y0 = y0.min(p[1]);
        x1 = x1.max(p[0]);
        y1 = y1.max(p[1]);
    };
    for t in &z.0 {
        match t {
            Tvar::Cara(body, _) => body.iter().for_each(|&p| zahrn(p)),
            // šířka textu je odhad (0,9 výšky na znak)
            Tvar::Text(p, h, s) => {
                zahrn([p[0], p[1] - h]);
                zahrn([p[0] + 0.9 * h * s.chars().count() as f32, p[1]]);
            }
        }
    }
    let (aw, ah) = (PLOCHA[2] - PLOCHA[0], PLOCHA[3] - PLOCHA[1]);
    let (sx, sy) = ((x1 - x0).max(1.0), (y1 - y0).max(1.0));
    // malá síť se nezvětšuje víc než 2×
    let k = (aw / sx).min(ah / sy).min(2.0);
    let (ox, oy) = (PLOCHA[0] + (aw - sx * k) / 2.0, PLOCHA[1] + (ah - sy * k) / 2.0);
    let m = |p: [f32; 2]| [ox + (p[0] - x0) * k, oy + (y1 - p[1]) * k];
    z.0.into_iter()
        .map(|t| match t {
            Tvar::Cara(body, w) => Tvar::Cara(body.into_iter().map(m).collect(), w * k),
            Tvar::Text(p, h, s) => Tvar::Text(m(p), h * k, s),
        })
        .collect()
}

fn schema(p: &Pisar, net: &Network) {
    if net.buses.is_empty() {
        return;
    }
    p.vrstva.set_outline_color(Color::Rgb(Rgb::new(0.2, 0.2, 0.2, None)));
    for t in schema_na_stranku(net) {
        match t {
            Tvar::Cara(body, w) => {
                // tloušťka v bodech (1 mm = 2,835 pt)
                p.vrstva.set_outline_thickness((w * 2.835).max(0.4));
                let points = body.iter().map(|q| (Point::new(Mm(q[0]), Mm(q[1])), false)).collect();
                p.vrstva.add_line(Line { points, is_closed: false });
            }
            // výška verzálek ≈ 0,7 velikosti písma
            Tvar::Text(q, h, s) => p.text(&s, q[0], q[1], h * 2.835 / 0.7),
        }
    }
}

fn stav(v: Option<bool>) -> String {
    match v {
        Some(true) => "vyhovuje",
        Some(false) => "NEVYHOVUJE",
        None => "-",
    }
    .into()
}

/// Vytvoří protokol v PDF.
pub fn uloz_pdf(net: &Network, lf: Option<&PhaseLfResult>, sc: Option<&ScResult>, path: &str) -> Result<(), String> {
    let font_cesta = najdi_font().ok_or_else(|| {
        "Nenalezen font s češtinou (Arial.ttf ani Arial Unicode.ttf v systému), PDF nelze vytvořit.".to_string()
    })?;
    let (doc, p1, l1) = PdfDocument::new(format!("Protokol {}", net.name), Mm(W), Mm(H), "Schéma");
    let f = std::fs::File::open(font_cesta).map_err(|e| format!("Font {font_cesta}: {e}"))?;
    let font = doc.add_external_font(f).map_err(|e| format!("Font {font_cesta}: {e}"))?;
    let mut p = Pisar { doc: &doc, font: &font, vrstva: doc.get_page(p1).get_layer(l1), y: H - 15.0 };

    p.text(&format!("Protokol: {}", net.name), 12.0, H - 14.0, 18.0);
    p.text(&format!("Datum: {}", datum()), 12.0, H - 21.0, 10.0);
    p.text("Jednopólové schéma", 12.0, H - 28.0, 10.0);
    schema(&p, net);

    p.nova_stranka();
    p.nadpis("Přípojnice");
    let rows = net
        .buses
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let (u, du) = match lf.and_then(|r| r.buses.get(i)) {
                Some(r) => (format!("{:.1}", r.u_ll_v.iter().sum::<f64>() / 3.0), format!("{:.2}", r.worst_drop_pct())),
                None => ("-".into(), "-".into()),
            };
            vec![b.name.clone(), format!("{}", b.v_nom_kv), u, du]
        })
        .collect();
    p.tabulka(&["Název", "Un [kV]", "U [V]", "ΔU [%]"], &[12.0, 70.0, 100.0, 130.0], rows);

    p.nadpis("Větve");
    let rows = net
        .branches
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let (typ, dl) = match &b.kind {
                BranchKind::Line(l) => ("Vedení", format!("{:.0} m", l.length_km * 1000.0)),
                BranchKind::Transformer(_) => ("Transformátor", "-".into()),
                BranchKind::Reactor(_) => ("Tlumivka", "-".into()),
                BranchKind::Switch(s) => (s.kind.label(), "-".into()),
            };
            let z = lf
                .and_then(|r| r.branches.get(i))
                .and_then(|r| r.loading_pct)
                .map_or("-".into(), |v| format!("{v:.1}"));
            vec![b.name.clone(), typ.into(), dl, z]
        })
        .collect();
    p.tabulka(&["Název", "Typ", "Délka", "Zatížení [%]"], &[12.0, 70.0, 110.0, 140.0], rows);

    if let Some(sc) = sc {
        p.nadpis("Zkraty");
        let rows = net
            .buses
            .iter()
            .zip(&sc.buses)
            .map(|(b, r)| vec![b.name.clone(), format!("{:.3}", r.ik3_max_ka), format!("{:.3}", r.ik1_min_ka)])
            .collect();
        p.tabulka(&["Přípojnice", "Ik3 max [kA]", "Ik1 min [kA]"], &[12.0, 70.0, 110.0], rows);
        let jmeno = |k: usize| net.branches.get(k).map_or("?".to_string(), |b| b.name.clone());
        let rows = sc
            .checks
            .iter()
            .map(|c| {
                vec![
                    jmeno(c.branch).chars().take(32).collect(),
                    format!("{:.0}", c.ik1_min_a),
                    format!("{:.0}", c.ia_a),
                    (if c.disconnects { "vypne" } else { "NEVYPNE" }).into(),
                    stav(Some(c.icn_ok)),
                    stav(c.in_le_iz),
                    c.thermal_ok.map_or("neověřeno".into(), |v| stav(Some(v))),
                    stav(c.rcd_ok),
                    stav(Some(c.ok())),
                ]
            })
            .collect();
        p.tabulka(
            &["Ochrana ve větvi", "Ik1 min [A]", "Ia [A]", "Vypnutí", "Icn", "Přetížení", "I²t kabelu", "RCD", "Celkem"],
            &[12.0, 75.0, 98.0, 117.0, 140.0, 165.0, 192.0, 220.0, 248.0],
            rows,
        );
        for c in &sc.checks {
            for pozn in c.note.split("; ").filter(|s| !s.is_empty()) {
                p.radek(&[format!("{}: {pozn}", jmeno(c.branch))], &[12.0], 8.0);
            }
        }
    }

    p.nadpis("Kusovník");
    let rows = kusovnik(net)
        .into_iter()
        .map(|r| {
            let m = if r.jednotka == "m" { format!("{:.1} m", r.mnozstvi) } else { format!("{} ks", r.mnozstvi) };
            vec![r.typ, r.nazev.chars().take(60).collect(), r.vyrobce, r.typ_knihovny.chars().take(40).collect(), m]
        })
        .collect();
    p.tabulka(&["Typ", "Název", "Výrobce", "Typ z knihovny", "Množství"], &[12.0, 45.0, 140.0, 170.0, 250.0], rows);

    let ne = library::cables().iter().any(|c| !c.overeno) || library::trafos().iter().any(|t| !t.overeno);
    if ne {
        p.radek(
            &["Poznámka: hodnoty z knihovny jsou typické a nemusí být ověřené v katalogu výrobce.".to_string()],
            &[12.0],
            8.5,
        );
    }
    let out = std::fs::File::create(path).map_err(|e| e.to_string())?;
    doc.save(&mut std::io::BufWriter::new(out)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ems_model::{Branch, Bus, BusKind, LineParams};

    fn sit() -> Network {
        let bus = |n: &str, x: f32| Bus {
            list: String::new(),
            name: n.into(),
            v_nom_kv: 0.4,
            kind: if x == 0.0 { BusKind::Slack { v_pu: 1.0, angle_deg: 0.0 } } else { BusKind::Pq },
            pos: [x, 0.0],
            earth_ohm: None,
            bond_n_pe: false,
            sk_mva: None,
            rx: None,
            earthing: None,
        };
        let vedeni = |n: &str, l: f64, a, b| Branch {
            name: n.into(),
            from: a,
            to: b,
            kind: BranchKind::Line(LineParams { length_km: l, r_ohm_km: 0.123456, x_ohm_km: 0.08, ..Default::default() }),
            protection: Some(ems_model::Protection::fuse_gg(16.0)),
            from_port: None,
            to_port: None,
            znacka: None,
        };
        Network {
            name: "Test; síť".into(),
            base_mva: 1.0,
            f_hz: 50.0,
            buses: vec![bus("A", 0.0), bus("B", 100.0), bus("C", 200.0)],
            branches: vec![vedeni("L1", 0.1, 0, 1), vedeni("L2", 0.25, 1, 2)],
            loads: vec![],
            gens: vec![],
            motory: vec![],
            podklad: None,
        }
    }

    #[test]
    fn scitani_delek() {
        let k = kusovnik(&sit());
        let kabely: Vec<_> = k.iter().filter(|r| r.typ == "Kabel").collect();
        assert_eq!(kabely.len(), 1);
        assert!((kabely[0].mnozstvi - 350.0).abs() < 1e-9);
        assert_eq!(k.iter().filter(|r| r.typ == "Ochrana").count(), 2);
    }

    #[test]
    fn csv_format() {
        let c = to_csv(&kusovnik(&sit()));
        assert!(c.starts_with('\u{feff}'));
        assert!(c.lines().next().unwrap().contains("Typ prvku;Název"));
        assert!(c.contains(";350;m"));
    }

    #[test]
    fn schema_se_vejde_na_stranku() {
        let [x0, y0, x1, y1] = PLOCHA;
        let t = schema_na_stranku(&sit());
        assert!(!t.is_empty());
        for q in t.iter().flat_map(|t| match t {
            Tvar::Cara(body, _) => body.clone(),
            Tvar::Text(q, ..) => vec![*q],
        }) {
            assert!(q[0] >= x0 - 0.01 && q[0] <= x1 + 0.01 && q[1] >= y0 - 0.01 && q[1] <= y1 + 0.01, "{q:?}");
        }
    }

    #[test]
    fn pdf_se_vygeneruje() {
        if najdi_font().is_none() {
            return;
        }
        let p = std::env::temp_dir().join("ems_test_protokol.pdf");
        let sc = ems_solver::solve_short_circuit(&sit(), Default::default()).unwrap();
        assert!(!sc.checks.is_empty());
        uloz_pdf(&sit(), None, Some(&sc), p.to_str().unwrap()).unwrap();
        assert!(std::fs::metadata(&p).unwrap().len() > 0);
        let _ = std::fs::remove_file(p);
    }
}
