//! Knihovna ochran: jističe, pojistky gG, jističe s chráničem, kompaktní jističe.
//!
//! Data jsou v RON:
//! - vestavěná: `crates/ems-model/data/ochrany.ron`,
//! - uživatelská: `*.ron` v `library::user_dir()` (přidají se na konec).
//!   Bere se jen klíč `ochrany`; soubor bez něj se tiše přeskočí (může mít `rady`/`kabely`/`trafa`).
//!
//! `ochrany: (rady: [...], polozky: [...])`. Řada se rozvine na položky pro každé In
//! (a každou charakteristiku). Hodnoty jsou TYPICKÉ (`overeno: false`), je nutné je ověřit
//! v katalogu výrobce. Kompaktní jističe (MCCB) jsou zjednodušeně modelovány jako
//! `Mcb(C)`, tj. Ii ≈ 10×In.

use std::sync::RwLock;

use serde::Deserialize;

use crate::{McbCurve, ProtKind, Protection};

/// Ochranný prvek od výrobce.
#[derive(Debug, Clone)]
pub struct ProtType {
    /// Plný název, jedinečný, např. "ABB S200 C16" nebo "OEZ PNA000 gG 63".
    pub name: &'static str,
    pub vyrobce: &'static str,
    pub rada: &'static str,
    /// "Jistič", "Pojistka gG", "Jistič s chráničem", "Kompaktní jistič" (zjednodušení: Mcb(C)).
    pub druh: &'static str,
    pub protection: Protection,
    pub zdroj: &'static str,
    pub overeno: bool,
}

// ---------------------------------------------------------------- formát souborů

#[derive(Debug, Clone, Copy, Default, Deserialize)]
enum Kind {
    #[default]
    Chybi,
    Mcb(McbCurve),
    FuseGg,
}

#[derive(Debug, Default, Deserialize)]
struct Rada {
    #[serde(default)]
    vyrobce: String,
    #[serde(default)]
    rada: String,
    #[serde(default)]
    druh: String,
    /// Jedna charakteristika / gG.
    #[serde(default)]
    kind: Kind,
    /// Více charakteristik naráz, např. `[B, C, D]`.
    #[serde(default)]
    charakteristiky: Vec<McbCurve>,
    #[serde(default)]
    in_a: Vec<f64>,
    #[serde(default)]
    icn_ka: f64,
    #[serde(default)]
    rcd_ma: Option<f64>,
    #[serde(default)]
    zdroj: String,
    #[serde(default)]
    overeno: bool,
}

/// Jednotlivá položka s ručně zadanými hodnotami.
#[derive(Debug, Default, Deserialize)]
struct Polozka {
    #[serde(default)]
    vyrobce: String,
    #[serde(default)]
    nazev: String,
    #[serde(default)]
    rada: String,
    #[serde(default)]
    druh: String,
    #[serde(default)]
    kind: Kind,
    #[serde(default)]
    in_a: f64,
    #[serde(default)]
    icn_ka: f64,
    #[serde(default)]
    rcd_ma: Option<f64>,
    #[serde(default)]
    zdroj: String,
    #[serde(default)]
    overeno: bool,
}

#[derive(Debug, Default, Deserialize)]
struct Ochrany {
    #[serde(default)]
    rady: Vec<Rada>,
    #[serde(default)]
    polozky: Vec<Polozka>,
}

/// Soubor: bere se jen `ochrany`, ostatní klíče se ignorují.
#[derive(Debug, Default, Deserialize)]
struct Soubor {
    #[serde(default)]
    ochrany: Ochrany,
}

// ---------------------------------------------------------------- načtení

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

struct Knihovna {
    items: Vec<ProtType>,
    warnings: Vec<String>,
}

fn fmt_in(a: f64) -> String {
    if a.fract().abs() < 1e-9 {
        format!("{}", a as i64)
    } else {
        format!("{a}").replace('.', ",")
    }
}

/// Zkontroluje číselné hodnoty; vrátí text chyby.
fn check(name: &str, in_a: f64, icn_ka: f64, rcd_ma: Option<f64>) -> Option<String> {
    if !(in_a.is_finite() && in_a > 0.0) {
        return Some(format!("{name}: In musí být > 0"));
    }
    if !(icn_ka.is_finite() && icn_ka > 0.0) {
        return Some(format!("{name}: icn_ka musí být > 0"));
    }
    if rcd_ma.is_some_and(|r| !(r.is_finite() && r > 0.0)) {
        return Some(format!("{name}: rcd_ma musí být > 0"));
    }
    None
}

/// Rozvine řadu na jednotlivé položky.
fn expand(r: &Rada, out: &mut Vec<ProtType>, warn: &mut Vec<String>) {
    let id = format!("{} {}", r.vyrobce, r.rada);
    if r.vyrobce.is_empty() || r.rada.is_empty() {
        warn.push(format!("Řada „{id}“: chybí výrobce nebo řada"));
        return;
    }
    let kinds: Vec<ProtKind> = match r.kind {
        Kind::FuseGg => vec![ProtKind::FuseGg],
        Kind::Mcb(c) if r.charakteristiky.is_empty() => vec![ProtKind::Mcb(c)],
        Kind::Mcb(_) => {
            warn.push(format!("Řada {id}: zadej buď kind, nebo charakteristiky"));
            return;
        }
        Kind::Chybi if !r.charakteristiky.is_empty() => r.charakteristiky.iter().map(|&c| ProtKind::Mcb(c)).collect(),
        Kind::Chybi => {
            warn.push(format!("Řada {id}: chybí kind nebo charakteristiky"));
            return;
        }
    };
    if r.in_a.is_empty() {
        warn.push(format!("Řada {id}: prázdný seznam In"));
        return;
    }
    let zdroj = leak(r.zdroj.clone());
    let vyrobce = leak(r.vyrobce.clone());
    let rada = leak(r.rada.clone());
    let druh = leak(r.druh.clone());
    for kind in kinds {
        for &in_a in &r.in_a {
            // Název: gG → "gG 63", kompaktní → "250" (modelován jako C), jinak "C16".
            let suffix = match kind {
                ProtKind::FuseGg => format!("gG {}", fmt_in(in_a)),
                ProtKind::Mcb(_) if r.druh == "Kompaktní jistič" => fmt_in(in_a),
                ProtKind::Mcb(c) => format!("{c:?}{}", fmt_in(in_a)),
            };
            let mut name = format!("{id} {suffix}");
            if let Some(ma) = r.rcd_ma {
                name = format!("{name} {} mA", fmt_in(ma));
            }
            if let Some(e) = check(&name, in_a, r.icn_ka, r.rcd_ma) {
                warn.push(e);
                continue;
            }
            out.push(ProtType {
                name: leak(name),
                vyrobce,
                rada,
                druh,
                protection: Protection { kind, in_a, icn_ka: r.icn_ka, rcd_ma: r.rcd_ma },
                zdroj,
                overeno: r.overeno,
            });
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
    // Soubor bez klíče `ochrany` (např. jen kabely) se tiše přeskočí.
    let o = f.ochrany;
    for r in &o.rady {
        expand(r, &mut k.items, &mut k.warnings);
    }
    for p in o.polozky {
        let kind = match p.kind {
            Kind::Mcb(c) => ProtKind::Mcb(c),
            Kind::FuseGg => ProtKind::FuseGg,
            Kind::Chybi => {
                k.warnings.push(format!("Položka {}: chybí kind", p.nazev));
                continue;
            }
        };
        if p.nazev.is_empty() {
            k.warnings.push(format!("{label}: položka bez názvu"));
            continue;
        }
        if let Some(e) = check(&p.nazev, p.in_a, p.icn_ka, p.rcd_ma) {
            k.warnings.push(e);
            continue;
        }
        k.items.push(ProtType {
            name: leak(p.nazev),
            vyrobce: leak(p.vyrobce),
            rada: leak(p.rada),
            druh: leak(p.druh),
            protection: Protection { kind, in_a: p.in_a, icn_ka: p.icn_ka, rcd_ma: p.rcd_ma },
            zdroj: leak(p.zdroj),
            overeno: p.overeno,
        });
    }
}

/// Vestavěné soubory (zabalené do programu).
const VESTAVENE: &[(&str, &str)] = &[("ochrany.ron", include_str!("../data/ochrany.ron"))];

fn load() -> Knihovna {
    let mut k = Knihovna { items: Vec::new(), warnings: Vec::new() };
    for (label, text) in VESTAVENE {
        add_file(&mut k, label, text);
    }
    if let Some(dir) = crate::library::user_dir() {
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
    k.items.retain(|p| seen.insert(p.name) || {
        dup.push(format!("Duplicitní ochrana {} (vynechána)", p.name));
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

pub fn ochrany() -> &'static [ProtType] {
    &lib().items
}

pub fn find_ochrana(name: &str) -> Option<&'static ProtType> {
    ochrany().iter().find(|p| p.name == name)
}

/// Chyby a varování při načítání knihovny (prázdné = vše OK).
pub fn warnings() -> &'static [String] {
    &lib().warnings
}

/// Jen pro testy: (počet ochran, varování).
#[cfg(test)]
pub(crate) fn test_parse(text: &str) -> (usize, Vec<String>) {
    let mut k = Knihovna { items: Vec::new(), warnings: Vec::new() };
    add_file(&mut k, "t", text);
    (k.items.len(), k.warnings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn builtin() -> Knihovna {
        let mut k = Knihovna { items: Vec::new(), warnings: Vec::new() };
        for (label, text) in VESTAVENE {
            add_file(&mut k, label, text);
        }
        k
    }

    #[test]
    fn builtin_loads_without_warnings() {
        let k = builtin();
        assert!(k.warnings.is_empty(), "{:#?}", k.warnings);
        assert!(k.items.len() >= 500, "{}", k.items.len());
    }

    #[test]
    fn names_unique() {
        let k = builtin();
        let n: HashSet<_> = k.items.iter().map(|p| p.name).collect();
        assert_eq!(n.len(), k.items.len());
        let o: HashSet<_> = ochrany().iter().map(|p| p.name).collect();
        assert_eq!(o.len(), ochrany().len());
    }

    #[test]
    fn find_works() {
        let p = find_ochrana("ABB S200 C16").unwrap();
        assert_eq!(p.protection.kind, ProtKind::Mcb(McbCurve::C));
        assert_eq!((p.protection.in_a, p.protection.icn_ka), (16.0, 6.0));
        assert!(!p.overeno);
        let g = find_ochrana("OEZ PNA000 gG 63").unwrap();
        assert_eq!(g.protection.kind, ProtKind::FuseGg);
        assert_eq!(g.protection.icn_ka, 120.0);
        assert!(find_ochrana("Schneider Electric Acti9 iC60N B10").is_some());
        assert!(find_ochrana("ABB Tmax XT 250").is_some());
        assert!(find_ochrana("neexistuje").is_none());
    }

    #[test]
    fn values_plausible() {
        for p in ochrany() {
            assert!(p.protection.in_a > 0.0, "{}", p.name);
            assert!(p.protection.icn_ka > 0.0, "{}", p.name);
            assert!(!p.vyrobce.is_empty() && !p.zdroj.is_empty(), "{}", p.name);
        }
        for d in ["Jistič", "Pojistka gG", "Jistič s chráničem", "Kompaktní jistič"] {
            assert!(ochrany().iter().any(|p| p.druh == d), "{d}");
        }
    }

    #[test]
    fn rcbo_have_30ma() {
        let r: Vec<_> = ochrany().iter().filter(|p| p.druh == "Jistič s chráničem").collect();
        assert!(r.len() >= 40);
        assert!(r.iter().all(|p| p.protection.rcd_ma == Some(30.0)));
        assert!(ochrany().iter().filter(|p| p.druh != "Jistič s chráničem").all(|p| p.protection.rcd_ma.is_none()));
    }

    #[test]
    fn foreign_keys_skipped_silently() {
        let mut k = Knihovna { items: Vec::new(), warnings: Vec::new() };
        add_file(&mut k, "t", r#"(rady: [(vyrobce: "X", nic: 1)], kabely: [], trafa: [])"#);
        assert!(k.items.is_empty() && k.warnings.is_empty());
    }

    #[test]
    fn bad_rows_warn() {
        let mut k = Knihovna { items: Vec::new(), warnings: Vec::new() };
        add_file(&mut k, "t", r#"(ochrany: (rady: [(vyrobce: "X", rada: "Y", druh: "Jistič", charakteristiky: [C], in_a: [16, 0], icn_ka: 6)]))"#);
        assert_eq!(k.items.len(), 1);
        assert_eq!(k.warnings.len(), 1);
        add_file(&mut k, "t", r#"(ochrany: (rady: [(vyrobce: "X", rada: "Z", druh: "Jistič", in_a: [16], icn_ka: 6)]))"#);
        assert_eq!(k.warnings.len(), 2);
        add_file(&mut k, "zly", "(ochrany: (rady: [");
        assert_eq!(k.warnings.len(), 3);
    }
}
