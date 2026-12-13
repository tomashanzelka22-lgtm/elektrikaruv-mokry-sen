//! Knihovna prvků: kabely, venkovní vedení, transformátory.
//!
//! Data nejsou v kódu, ale v souborech RON:
//! - vestavěné: `crates/ems-model/data/*.ron` (zabalené do programu),
//! - uživatelské: `~/.ems/knihovna/*.ron` (načtou se při startu, přidají se na konec).
//!
//! Soubor má tři (nepovinné) seznamy:
//! - `rady`: řady kabelů výrobce (výrobce, řada, typ, materiál, žíly × průřezy).
//!   Parametry se dopočítají z tabulek níže: R z ČSN EN 60228, Iz z ČSN 33 2000-5-52
//!   (způsob C, 3 zatížené vodiče, 30 °C), X a C typické. Takové položky mají `overeno: false`.
//! - `kabely`: jednotlivé kabely s ručně zadanými parametry.
//! - `trafa`: transformátory.
//!
//! POZOR: hodnoty jsou TYPICKÉ a slouží pro prototypování. Před reálným
//! použitím je nutné je ověřit proti katalogu výrobce a ČSN 33 2000-5-52
//! (způsob uložení, seskupení, teplota okolí/půdy, korekční součinitele).
//! Odpory jsou při 20 °C.
//!
//! 3žilové kabely (jednofázové okruhy L+N+PE) jsou v modelu vedeny jako
//! třífázový kabel s N a PE, tj. jako by měly tři stejné fázové vodiče;
//! je to zjednodušení pro 4×4 model.

use std::sync::RwLock;

use serde::Deserialize;

use crate::{LineParams, NeutralParams, TrafoParams};

/// Typ kabelu nebo venkovního vedení (parametry na fázi, 50 Hz, 20 °C).
#[derive(Debug, Clone)]
pub struct CableType {
    /// Plný název, jedinečný v knihovně, např. "NKT 1-CYKY-J 5×2,5".
    pub name: &'static str,
    /// Výrobce, např. "NKT"; u obecných hodnot "Obecné (typické)".
    pub vyrobce: &'static str,
    /// Řada výrobce, např. "1-CYKY-J"; u jednotlivých položek prázdné.
    pub rada: &'static str,
    /// Skupina pro výběr, např. "NN Cu kabel", "NN Al kabel", "VN 22 kV kabel", "VN venkovní", "VVN 110 kV", "ZVN 400 kV".
    pub group: &'static str,
    pub r_ohm_km: f64,
    pub x_ohm_km: f64,
    pub b_us_km: f64,
    /// Dovolený proud Iz [A] (referenční způsob uložení, viz poznámka u dat).
    pub iz_a: f64,
    /// Má vodič N (u NN: PEN nebo N).
    pub has_neutral: bool,
    /// Má samostatný PE (TN-S, např. CYKY 5×).
    pub has_pe: bool,
    /// Jmenovité napětí soustavy, pro kterou je určen [kV].
    pub u_nom_kv: f64,
    /// Odkud hodnoty jsou.
    pub zdroj: &'static str,
    /// Hodnoty ověřené v katalogu výrobce.
    pub overeno: bool,
    /// Průřez fáze [mm²]; None u ručně zadaných položek.
    pub s_mm2: Option<f64>,
    /// Součinitel k pro I²t ≤ k²S²; None = neznámá izolace.
    pub k_zkrat: Option<f64>,
}

impl CableType {
    /// Parametry vedení dané délky. N a PE mají stejné r/x jako fáze (stejný průřez).
    pub fn to_line(&self, length_km: f64) -> LineParams {
        let cond = NeutralParams {
            r_ohm_km: self.r_ohm_km,
            x_ohm_km: self.x_ohm_km,
        };
        LineParams {
            length_km,
            r_ohm_km: self.r_ohm_km,
            x_ohm_km: self.x_ohm_km,
            b_us_km: self.b_us_km,
            i_max_a: Some(self.iz_a),
            r0_ohm_km: None,
            x0_ohm_km: None,
            b0_us_km: None,
            neutral: self.has_neutral.then_some(cond),
            pe: self.has_pe.then_some(cond),
            overhead: matches!(self.group, "NN venkovní" | "VN venkovní" | "VVN 110 kV" | "ZVN 400 kV"),
            s_mm2: self.s_mm2,
            k_zkrat: self.k_zkrat,
        }
    }
}

#[derive(Debug, Clone)]
pub struct TrafoType {
    pub name: &'static str,
    pub vyrobce: &'static str,
    pub zdroj: &'static str,
    pub overeno: bool,
    pub params: TrafoParams,
}

pub const OBECNE: &str = "Obecné (typické)";

// ---------------------------------------------------------------- formát souborů

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum Material {
    Cu,
    Al,
}

/// Konstrukce kabelu: podle ní se vybere tabulka Iz, X a C.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum Konstrukce {
    /// NN 0,6/1 kV, izolace PVC (70 °C).
    NnPvc,
    /// NN 0,6/1 kV, izolace XLPE / EPR (90 °C).
    NnXlpe,
    /// NN venkovní izolovaný svazek (AES), nosný vodič = PEN.
    NnSvazek,
    /// VN 12/20 kV, jednožilový XLPE, trojlístek v zemi.
    Vn20Xlpe,
}

#[derive(Debug, Deserialize)]
struct Rada {
    vyrobce: String,
    rada: String,
    konstrukce: Konstrukce,
    material: Material,
    /// (počet žil, průřezy [mm²]). 3 = L+N+PE, 4 = 3L+PEN, 5 = 3L+N+PE, 1 = jednožilový VN.
    varianty: Vec<(u8, Vec<f64>)>,
    #[serde(default)]
    zdroj: String,
    /// Řada ověřená v katalogu výrobce (R a konstrukce; Iz zůstává podle normy).
    #[serde(default)]
    overeno: bool,
}

#[derive(Debug, Deserialize)]
struct Kabel {
    vyrobce: String,
    nazev: String,
    skupina: String,
    r: f64,
    x: f64,
    #[serde(default)]
    b: f64,
    iz: f64,
    #[serde(default)]
    n: bool,
    #[serde(default)]
    pe: bool,
    un_kv: f64,
    #[serde(default)]
    zdroj: String,
    #[serde(default)]
    overeno: bool,
}

#[derive(Debug, Deserialize)]
struct Trafo {
    vyrobce: String,
    nazev: String,
    params: TrafoParams,
    #[serde(default)]
    zdroj: String,
    #[serde(default)]
    overeno: bool,
}

#[derive(Debug, Default, Deserialize)]
struct Soubor {
    #[serde(default)]
    rady: Vec<Rada>,
    #[serde(default)]
    kabely: Vec<Kabel>,
    #[serde(default)]
    trafa: Vec<Trafo>,
}

// ---------------------------------------------------------------- normové tabulky

/// Max. odpor vodiče při 20 °C [Ω/km], ČSN EN 60228 (třída 1/2).
fn r20(m: Material, s: f64) -> Option<f64> {
    const CU: &[(f64, f64)] = &[
        (1.5, 12.1), (2.5, 7.41), (4.0, 4.61), (6.0, 3.08), (10.0, 1.83), (16.0, 1.15), (25.0, 0.727),
        (35.0, 0.524), (50.0, 0.387), (70.0, 0.268), (95.0, 0.193), (120.0, 0.153), (150.0, 0.124),
        (185.0, 0.0991), (240.0, 0.0754), (300.0, 0.0601), (400.0, 0.0470), (500.0, 0.0366), (630.0, 0.0283),
    ];
    const AL: &[(f64, f64)] = &[
        (16.0, 1.91), (25.0, 1.20), (35.0, 0.868), (50.0, 0.641), (70.0, 0.443), (95.0, 0.320),
        (120.0, 0.253), (150.0, 0.206), (185.0, 0.164), (240.0, 0.125), (300.0, 0.100), (400.0, 0.0778),
        (500.0, 0.0605), (630.0, 0.0469),
    ];
    lookup(if m == Material::Cu { CU } else { AL }, s)
}

/// Dovolený proud [A], způsob C, 3 zatížené vodiče, 30 °C (ČSN 33 2000-5-52, tab. B.52.4/B.52.5).
fn iz_nn(k: Konstrukce, m: Material, s: f64) -> Option<f64> {
    const CU_PVC: &[(f64, f64)] = &[
        (1.5, 17.5), (2.5, 24.0), (4.0, 32.0), (6.0, 41.0), (10.0, 57.0), (16.0, 76.0), (25.0, 96.0),
        (35.0, 119.0), (50.0, 144.0), (70.0, 184.0), (95.0, 223.0), (120.0, 259.0), (150.0, 299.0),
        (185.0, 341.0), (240.0, 403.0), (300.0, 464.0),
    ];
    const CU_XLPE: &[(f64, f64)] = &[
        (1.5, 22.0), (2.5, 30.0), (4.0, 40.0), (6.0, 52.0), (10.0, 71.0), (16.0, 96.0), (25.0, 119.0),
        (35.0, 147.0), (50.0, 179.0), (70.0, 229.0), (95.0, 278.0), (120.0, 322.0), (150.0, 371.0),
        (185.0, 424.0), (240.0, 500.0), (300.0, 576.0),
    ];
    const AL_PVC: &[(f64, f64)] = &[
        (16.0, 59.0), (25.0, 73.0), (35.0, 90.0), (50.0, 110.0), (70.0, 140.0), (95.0, 170.0),
        (120.0, 197.0), (150.0, 227.0), (185.0, 259.0), (240.0, 305.0), (300.0, 351.0),
    ];
    const AL_XLPE: &[(f64, f64)] = &[
        (16.0, 73.0), (25.0, 89.0), (35.0, 111.0), (50.0, 135.0), (70.0, 173.0), (95.0, 210.0),
        (120.0, 244.0), (150.0, 282.0), (185.0, 322.0), (240.0, 380.0), (300.0, 439.0),
    ];
    // AES: typické hodnoty výrobců pro svazek na podpěrách, 35 °C
    const AES: &[(f64, f64)] = &[
        (16.0, 75.0), (25.0, 100.0), (35.0, 125.0), (50.0, 155.0), (70.0, 190.0), (95.0, 235.0),
        (120.0, 270.0), (150.0, 310.0),
    ];
    let t = match (k, m) {
        (Konstrukce::NnPvc, Material::Cu) => CU_PVC,
        (Konstrukce::NnPvc, Material::Al) => AL_PVC,
        (Konstrukce::NnXlpe, Material::Cu) => CU_XLPE,
        (Konstrukce::NnXlpe, Material::Al) => AL_XLPE,
        (Konstrukce::NnSvazek, Material::Al) => AES,
        _ => return None,
    };
    lookup(t, s)
}

/// Typická reaktance vícežilového NN kabelu [Ω/km].
fn x_nn(s: f64) -> f64 {
    const T: &[(f64, f64)] = &[
        (1.5, 0.100), (2.5, 0.094), (4.0, 0.090), (6.0, 0.086), (10.0, 0.082), (16.0, 0.080), (25.0, 0.079),
        (35.0, 0.078), (50.0, 0.077), (70.0, 0.076), (95.0, 0.075), (120.0, 0.075), (150.0, 0.074),
        (185.0, 0.074), (240.0, 0.073), (300.0, 0.073),
    ];
    lookup(T, s).unwrap_or(0.08)
}

/// VN 12/20 kV jednožilový XLPE, trojlístek v zemi: (X [Ω/km], C [µF/km], Iz [A] pro Al).
fn vn20(s: f64) -> Option<(f64, f64, f64)> {
    const T: &[(f64, (f64, f64, f64))] = &[
        (50.0, (0.130, 0.17, 165.0)),
        (70.0, (0.125, 0.19, 200.0)),
        (95.0, (0.120, 0.21, 240.0)),
        (120.0, (0.110, 0.23, 270.0)),
        (150.0, (0.110, 0.25, 300.0)),
        (185.0, (0.105, 0.27, 340.0)),
        (240.0, (0.100, 0.30, 400.0)),
        (300.0, (0.097, 0.33, 450.0)),
        (400.0, (0.094, 0.37, 510.0)),
        (500.0, (0.091, 0.41, 580.0)),
        (630.0, (0.088, 0.46, 660.0)),
    ];
    T.iter().find(|(k, _)| (k - s).abs() < 1e-9).map(|(_, v)| *v)
}

fn lookup(t: &[(f64, f64)], s: f64) -> Option<f64> {
    t.iter().find(|(k, _)| (k - s).abs() < 1e-9).map(|(_, v)| *v)
}

/// Průřez s desetinnou čárkou: 2.5 → "2,5", 16 → "16".
fn fmt_mm2(s: f64) -> String {
    if s.fract().abs() < 1e-9 {
        format!("{}", s as i64)
    } else {
        format!("{s}").replace('.', ",")
    }
}

// ---------------------------------------------------------------- načtení

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

struct Knihovna {
    cables: Vec<CableType>,
    trafos: Vec<TrafoType>,
    warnings: Vec<String>,
}

/// Rozvine řadu na jednotlivé kabely.
fn expand(r: &Rada, out: &mut Vec<CableType>, warn: &mut Vec<String>) {
    let norm_zdroj = "R: ČSN EN 60228; Iz: ČSN 33 2000-5-52 způsob C; X, C typické";
    let zdroj = if r.zdroj.is_empty() { norm_zdroj.to_string() } else { format!("{}; {norm_zdroj}", r.zdroj) };
    let zdroj = leak(zdroj);
    let vyrobce = leak(r.vyrobce.clone());
    let rada = leak(r.rada.clone());
    let mat = if r.material == Material::Cu { "Cu" } else { "Al" };
    // k podle IEC 60364-5-54 / BS 7671 (S ≤ 300 mm²): PVC 70 °C 115/76, XLPE 90 °C 143/94 (Cu/Al).
    // https://mycableengineering.com/the-adiabatic-equation/
    let k_zkrat = match (r.konstrukce, r.material) {
        (Konstrukce::NnPvc, Material::Cu) => Some(115.0),
        (Konstrukce::NnPvc, Material::Al) => Some(76.0),
        (Konstrukce::NnXlpe | Konstrukce::Vn20Xlpe, Material::Cu) => Some(143.0),
        (Konstrukce::NnXlpe | Konstrukce::Vn20Xlpe, Material::Al) => Some(94.0),
        (Konstrukce::NnSvazek, _) => None,
    };
    let group = match r.konstrukce {
        Konstrukce::NnPvc | Konstrukce::NnXlpe => if r.material == Material::Cu { "NN Cu kabel" } else { "NN Al kabel" },
        Konstrukce::NnSvazek => "NN venkovní",
        Konstrukce::Vn20Xlpe => "VN 22 kV kabel",
    };
    for (zily, prurezy) in &r.varianty {
        for &s in prurezy {
            let name = format!("{} {} {}×{}", r.vyrobce, r.rada, zily, fmt_mm2(s));
            let Some(rr) = r20(r.material, s) else {
                warn.push(format!("{name}: průřez {s} mm² {mat} není v tabulce odporů"));
                continue;
            };
            let c = if r.konstrukce == Konstrukce::Vn20Xlpe {
                let Some((x, c_uf, iz)) = vn20(s) else {
                    warn.push(format!("{name}: průřez {s} mm² není v tabulce VN"));
                    continue;
                };
                // Cu vede ~1,28× víc než Al
                let iz = if r.material == Material::Cu { (iz * 1.28_f64).round() } else { iz };
                let b = (2.0 * std::f64::consts::PI * 50.0 * c_uf * 10.0).round() / 10.0;
                CableType {
                    name: leak(name),
                    vyrobce,
                    rada,
                    group,
                    r_ohm_km: rr,
                    x_ohm_km: x,
                    b_us_km: b,
                    iz_a: iz,
                    has_neutral: false,
                    has_pe: false,
                    u_nom_kv: 22.0,
                    zdroj,
                    overeno: r.overeno,
                    s_mm2: Some(s),
                    k_zkrat,
                }
            } else {
                let Some(iz) = iz_nn(r.konstrukce, r.material, s) else {
                    warn.push(format!("{name}: průřez {s} mm² není v tabulce Iz"));
                    continue;
                };
                let (n, pe) = match (r.konstrukce, zily) {
                    (Konstrukce::NnSvazek, _) => (true, false),
                    (_, 3 | 5) => (true, true),
                    (_, 4) => (true, false),
                    _ => {
                        warn.push(format!("{name}: NN kabel musí mít 3, 4 nebo 5 žil"));
                        continue;
                    }
                };
                let x = if r.konstrukce == Konstrukce::NnSvazek { 0.100 } else { x_nn(s) };
                CableType {
                    name: leak(name),
                    vyrobce,
                    rada,
                    group,
                    r_ohm_km: rr,
                    x_ohm_km: x,
                    b_us_km: 0.0,
                    iz_a: iz,
                    has_neutral: n,
                    has_pe: pe,
                    u_nom_kv: 0.4,
                    zdroj,
                    overeno: r.overeno,
                    s_mm2: Some(s),
                    k_zkrat,
                }
            };
            out.push(c);
        }
    }
}

fn add_file(k: &mut Knihovna, label: &str, text: &str) {
    let f: Soubor = match ron::from_str(text) {
        Ok(f) => f,
        Err(e) => {
            k.warnings.push(format!("{label}: {e}"));
            return;
        }
    };
    for c in f.kabely {
        k.cables.push(CableType {
            name: leak(c.nazev),
            vyrobce: leak(c.vyrobce),
            rada: "",
            group: leak(c.skupina),
            r_ohm_km: c.r,
            x_ohm_km: c.x,
            b_us_km: c.b,
            iz_a: c.iz,
            has_neutral: c.n,
            has_pe: c.pe,
            u_nom_kv: c.un_kv,
            zdroj: leak(c.zdroj),
            overeno: c.overeno,
            s_mm2: None,
            k_zkrat: None,
        });
    }
    for r in &f.rady {
        expand(r, &mut k.cables, &mut k.warnings);
    }
    for t in f.trafa {
        k.trafos.push(TrafoType {
            name: leak(t.nazev),
            vyrobce: leak(t.vyrobce),
            zdroj: leak(t.zdroj),
            overeno: t.overeno,
            params: t.params,
        });
    }
}

/// Vestavěné soubory (zabalené do programu).
const VESTAVENE: &[(&str, &str)] = &[
    ("kabely.ron", include_str!("../data/kabely.ron")),
    ("trafa.ron", include_str!("../data/trafa.ron")),
];

/// Složka s uživatelskými soubory: `~/.ems/knihovna`.
pub fn user_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".ems").join("knihovna"))
}

fn load() -> Knihovna {
    let mut k = Knihovna { cables: Vec::new(), trafos: Vec::new(), warnings: Vec::new() };
    for (label, text) in VESTAVENE {
        add_file(&mut k, label, text);
    }
    if let Some(dir) = user_dir() {
        if let Ok(rd) = std::fs::read_dir(&dir) {
            let mut paths: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "ron")).collect();
            paths.sort();
            for p in paths {
                match std::fs::read_to_string(&p) {
                    Ok(t) => add_file(&mut k, &p.display().to_string(), &t),
                    Err(e) => k.warnings.push(format!("{}: {e}", p.display())),
                }
            }
        }
    }
    // jedinečné názvy: pozdější duplicitu zahodit s varováním
    let mut seen = std::collections::HashSet::new();
    let mut dup = Vec::new();
    k.cables.retain(|c| seen.insert(c.name) || {
        dup.push(format!("Duplicitní kabel {} (vynechán)", c.name));
        false
    });
    let mut seen = std::collections::HashSet::new();
    k.trafos.retain(|t| seen.insert(t.name) || {
        dup.push(format!("Duplicitní trafo {} (vynecháno)", t.name));
        false
    });
    k.warnings.extend(dup);
    k
}

static LIB: RwLock<Option<&'static Knihovna>> = RwLock::new(None);

fn lib() -> &'static Knihovna {
    if let Some(k) = *LIB.read().unwrap_or_else(|e| e.into_inner()) {
        return k;
    }
    let mut w = LIB.write().unwrap_or_else(|e| e.into_inner());
    *w.get_or_insert_with(|| Box::leak(Box::new(load())))
}

/// Znovu načte knihovnu ze souborů (např. po uložení vlastní součástky).
/// Starý obsah zůstane v paměti (leak), dříve vydané reference platí dál.
pub fn reload() {
    let k: &'static Knihovna = Box::leak(Box::new(load()));
    *LIB.write().unwrap_or_else(|e| e.into_inner()) = Some(k);
}

pub fn cables() -> &'static [CableType] {
    &lib().cables
}

pub fn trafos() -> &'static [TrafoType] {
    &lib().trafos
}

/// Chyby a varování při načítání knihovny (prázdné = vše OK).
pub fn warnings() -> &'static [String] {
    &lib().warnings
}

pub fn find_cable(name: &str) -> Option<&'static CableType> {
    cables().iter().find(|c| c.name == name)
}

pub fn find_trafo(name: &str) -> Option<&'static TrafoType> {
    trafos().iter().find(|t| t.name == name)
}

/// Jen pro testy: naparsuje text a vrátí (počet kabelů, počet trafa, varování).
#[cfg(test)]
pub(crate) fn test_parse(text: &str) -> (usize, usize, Vec<String>) {
    let mut k = Knihovna { cables: Vec::new(), trafos: Vec::new(), warnings: Vec::new() };
    add_file(&mut k, "t", text);
    (k.cables.len(), k.trafos.len(), k.warnings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn builtin_loads_without_warnings() {
        let mut k = Knihovna { cables: Vec::new(), trafos: Vec::new(), warnings: Vec::new() };
        for (label, text) in VESTAVENE {
            add_file(&mut k, label, text);
        }
        assert!(k.warnings.is_empty(), "{:#?}", k.warnings);
        assert!(k.cables.len() > 300, "{}", k.cables.len());
    }

    #[test]
    fn names_unique() {
        let c: HashSet<_> = cables().iter().map(|c| c.name).collect();
        assert_eq!(c.len(), cables().len());
        let t: HashSet<_> = trafos().iter().map(|t| t.name).collect();
        assert_eq!(t.len(), trafos().len());
    }

    #[test]
    fn cable_values_plausible() {
        for c in cables() {
            assert!(c.r_ohm_km > 0.0, "{}", c.name);
            assert!(c.x_ohm_km > 0.0, "{}", c.name);
            assert!(c.iz_a > 0.0, "{}", c.name);
            assert!(!c.vyrobce.is_empty(), "{}", c.name);
            if c.u_nom_kv <= 1.0 {
                assert!(c.b_us_km < 1e-6, "{}", c.name);
            }
            if c.u_nom_kv > 1.0 {
                assert!(!c.has_neutral && !c.has_pe, "{}", c.name);
            }
        }
    }

    fn r(name: &str) -> f64 {
        find_cable(name).unwrap_or_else(|| panic!("{name}")).r_ohm_km
    }

    #[test]
    fn r_decreases_with_cross_section() {
        let cu5 = ["CYKY 5×1,5", "CYKY 5×2,5", "CYKY 5×4", "CYKY 5×6", "CYKY 5×10", "CYKY 5×16"];
        for w in cu5.windows(2) {
            assert!(r(w[0]) > r(w[1]), "{} vs {}", w[0], w[1]);
        }
        // každá řada (výrobce + řada + počet žil) je seřazená podle průřezu
        let mut series: std::collections::HashMap<String, Vec<&CableType>> = Default::default();
        for c in cables().iter().filter(|c| !c.rada.is_empty()) {
            let zily = c.name.rsplit_once('×').unwrap().0;
            series.entry(zily.to_string()).or_default().push(c);
        }
        assert!(series.len() > 20);
        for (k, v) in series {
            for w in v.windows(2) {
                assert!(w[0].r_ohm_km > w[1].r_ohm_km, "{k}");
                assert!(w[0].iz_a < w[1].iz_a, "{k}");
            }
        }
    }

    #[test]
    fn generated_values() {
        let c = find_cable("NKT 1-CYKY-J 5×2,5").unwrap();
        assert_eq!((c.r_ohm_km, c.iz_a, c.has_neutral, c.has_pe), (7.41, 24.0, true, true));
        assert_eq!(c.group, "NN Cu kabel");
        assert!(!c.overeno);
        let pen = find_cable("NKT 1-AYKY-J 4×240").unwrap();
        assert_eq!((pen.has_neutral, pen.has_pe), (true, false));
        assert_eq!(pen.group, "NN Al kabel");
        let mv = find_cable("NKT 22-AXEKVCEY 1×240").unwrap();
        assert_eq!(mv.group, "VN 22 kV kabel");
        assert!((mv.b_us_km - 94.2).abs() < 0.1);
        assert!(find_cable("Nexans NA2XS(F)2Y 1×150").is_some());
        // XLPE vede víc než PVC
        assert!(find_cable("Prakab 1-CXKH-R-J 5×10").unwrap().iz_a > find_cable("Prakab 1-CYKY-J 5×10").unwrap().iz_a);
    }

    #[test]
    fn bad_rows_warn() {
        let mut k = Knihovna { cables: Vec::new(), trafos: Vec::new(), warnings: Vec::new() };
        add_file(&mut k, "t", r#"(rady: [(vyrobce: "X", rada: "Y", konstrukce: NnPvc, material: Al, varianty: [(4, [1.5, 16.0])])])"#);
        assert_eq!(k.cables.len(), 1);
        assert_eq!(k.warnings.len(), 1);
        add_file(&mut k, "zly", "(rady: [");
        assert_eq!(k.warnings.len(), 2);
    }

    #[test]
    fn to_line_neutral_pe() {
        let c = find_cable("CYKY 5×10").unwrap();
        let l = c.to_line(0.25);
        assert_eq!(l.length_km, 0.25);
        assert_eq!(l.i_max_a, Some(c.iz_a));
        let n = l.neutral.unwrap();
        assert_eq!(n.r_ohm_km, c.r_ohm_km);
        assert_eq!(n.x_ohm_km, c.x_ohm_km);
        assert!(l.pe.is_some());
        assert!(l.r0_ohm_km.is_none() && l.x0_ohm_km.is_none() && l.b0_us_km.is_none());

        let pen = find_cable("CYKY 4×50").unwrap().to_line(1.0);
        assert!(pen.neutral.is_some() && pen.pe.is_none());

        let mv = find_cable("22-AXEKVCEY 1×240").unwrap().to_line(2.0);
        assert!(mv.neutral.is_none() && mv.pe.is_none());
        assert!(mv.b_us_km > 0.0);
        assert!(find_cable("NKT AES 4×70").unwrap().to_line(1.0).overhead);
    }

    #[test]
    fn groups_present() {
        for g in ["NN Cu kabel", "NN Al kabel", "NN venkovní", "VN 22 kV kabel", "VN venkovní", "VVN 110 kV", "ZVN 400 kV"] {
            assert!(cables().iter().any(|c| c.group == g), "{g}");
        }
    }

    #[test]
    fn find_works() {
        assert!(find_cable("CYKY 5×6").is_some());
        assert!(find_cable("neexistuje").is_none());
        let t = find_trafo("22/0,4 kV 630 kVA uk6").unwrap();
        assert_eq!(t.params.uk_pct, 6.0);
        assert!(find_trafo("22/0,4 kV 630 kVA uk4").is_some());
        assert!(find_trafo("neexistuje").is_none());
    }

    #[test]
    fn trafo_values_plausible() {
        for t in trafos() {
            let p = &t.params;
            assert!((3.0..=20.0).contains(&p.uk_pct), "{}", t.name);
            assert!(p.pk_kw > 0.0, "{}", t.name);
            assert!(p.pk_kw < 0.025 * p.s_mva * 1000.0, "{}", t.name);
            assert!(p.u_hv_kv > p.u_lv_kv, "{}", t.name);
        }
    }

    #[test]
    fn fmt_cross_section() {
        assert_eq!(fmt_mm2(2.5), "2,5");
        assert_eq!(fmt_mm2(16.0), "16");
    }
}
