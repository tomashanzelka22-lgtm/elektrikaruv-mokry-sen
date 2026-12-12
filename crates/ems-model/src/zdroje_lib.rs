//! Knihovna zdrojů a kompenzace: střídače, generátory, kogenerace, větrné turbíny,
//! kondenzátorové baterie, tlumivky a aktivní filtry.
//!
//! Data jsou v RON jako u `library.rs`:
//! - vestavěná: `crates/ems-model/data/zdroje.ron` (zabalená do programu),
//! - uživatelská: `~/.ems/knihovna/*.ron` (z nich se berou JEN klíče `zdroje` a `kompenzace`,
//!   ostatní klíče, např. `kabely` nebo `trafa`, se ignorují).
//!
//! POZOR: hodnoty jsou TYPICKÉ (`overeno: false`) a slouží pro prototypování.
//! Před reálným použitím je nutné je ověřit v katalogu výrobce.

use std::sync::RwLock;

use serde::Deserialize;

use crate::{BusId, Gen, Load, LoadConn};

/// Typ zdroje (střídač, agregát, kogenerace, turbína).
#[derive(Debug, Clone)]
pub struct ZdrojType {
    /// Plný název, jedinečný v knihovně, např. "Fronius Symo 10 kW".
    pub name: &'static str,
    pub vyrobce: &'static str,
    pub rada: &'static str,
    /// "FV střídač", "Bateriový střídač", "Dieselagregát", "Kogenerace",
    /// "Větrná turbína", "Malá vodní elektrárna".
    pub druh: &'static str,
    /// Činný výkon [MW].
    pub p_mw: f64,
    /// Zdánlivý výkon [MVA].
    pub s_mva: f64,
    /// Jmenovité napětí přípojky [kV].
    pub un_kv: f64,
    /// 1 nebo 3 fáze.
    pub faze: u8,
    pub zdroj: &'static str,
    pub overeno: bool,
}

impl ZdrojType {
    /// Generátor v modelu (model zná jen činný výkon).
    pub fn to_gen(&self, name: String, bus: BusId) -> Gen {
        Gen { name, bus, p_mw: self.p_mw, znacka: None, profil: Default::default() }
    }
}

/// Typ kompenzačního prvku.
#[derive(Debug, Clone)]
pub struct KompenzaceType {
    pub name: &'static str,
    pub vyrobce: &'static str,
    pub rada: &'static str,
    /// "Kondenzátorová baterie", "Kondenzátor", "Aktivní filtr", "Kompenzační tlumivka (paralelní)".
    pub druh: &'static str,
    /// Záporné = kapacitní dodávka, kladné = induktivní odběr [Mvar].
    pub q_mvar: f64,
    pub un_kv: f64,
    pub zdroj: &'static str,
    pub overeno: bool,
}

impl KompenzaceType {
    /// Zátěž v modelu: p ≈ 0,5 % |Q| (ztráty), q = q_mvar, zapojení do hvězdy.
    ///
    /// ZJEDNODUŠENÍ: kondenzátor je v modelu zátěž s konstantním výkonem, ne s konstantní
    /// admitancí. Skutečná dodávka Q kondenzátoru klesá s druhou mocninou napětí
    /// (Q = Qn·(U/Un)²), zde na napětí nezávisí.
    pub fn to_load(&self, name: String, bus: BusId) -> Load {
        Load { name, bus, p_mw: 0.005 * self.q_mvar.abs(), q_mvar: self.q_mvar, conn: LoadConn::Wye, znacka: None, profil: Default::default() }
    }
}

// ---------------------------------------------------------------- formát souborů

/// Zdroj v souboru: buď jednotlivá položka (`nazev`, `p_mw`, `s_mva`),
/// nebo řada s výkony (`vykony_kw` / `vykony_kva`).
#[derive(Debug, Default, Deserialize)]
struct ZdrojRaw {
    #[serde(default)]
    vyrobce: String,
    #[serde(default)]
    rada: String,
    #[serde(default)]
    druh: String,
    /// Název jednotlivé položky (u řady se složí z výrobce, řady a výkonu).
    #[serde(default)]
    nazev: String,
    #[serde(default)]
    p_mw: f64,
    /// 0 = dopočítat z p a cos φ.
    #[serde(default)]
    s_mva: f64,
    #[serde(default)]
    un_kv: f64,
    /// 0 = nezadáno = 3.
    #[serde(default)]
    faze: u8,
    /// 0 = nezadáno = 1,0.
    #[serde(default)]
    cos_phi: f64,
    /// Činné výkony řady [kW]: s = p / cos φ.
    #[serde(default)]
    vykony_kw: Vec<f64>,
    /// Zdánlivé výkony řady [kVA]: p = s · cos φ.
    #[serde(default)]
    vykony_kva: Vec<f64>,
    #[serde(default)]
    zdroj: String,
    #[serde(default)]
    overeno: bool,
}

#[derive(Debug, Default, Deserialize)]
struct KompenzaceRaw {
    #[serde(default)]
    vyrobce: String,
    #[serde(default)]
    rada: String,
    #[serde(default)]
    druh: String,
    #[serde(default)]
    nazev: String,
    /// Jednotlivá položka, se znaménkem.
    #[serde(default)]
    q_mvar: f64,
    #[serde(default)]
    un_kv: f64,
    /// Výkony řady [kvar], kladná čísla; znaménko se doplní podle druhu.
    #[serde(default)]
    vykony_kvar: Vec<f64>,
    #[serde(default)]
    zdroj: String,
    #[serde(default)]
    overeno: bool,
}

/// Z uživatelských souborů se berou jen tyto klíče, jiné se ignorují.
#[derive(Debug, Default, Deserialize)]
struct Soubor {
    #[serde(default)]
    zdroje: Vec<ZdrojRaw>,
    #[serde(default)]
    kompenzace: Vec<KompenzaceRaw>,
}

// ---------------------------------------------------------------- načtení

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

/// Číslo s desetinnou čárkou: 8.2 → "8,2", 20 → "20".
fn fmt_cz(x: f64) -> String {
    if x.fract().abs() < 1e-9 {
        format!("{}", x as i64)
    } else {
        format!("{x}").replace('.', ",")
    }
}

struct Knihovna {
    zdroje: Vec<ZdrojType>,
    kompenzace: Vec<KompenzaceType>,
    warnings: Vec<String>,
}

pub const DRUHY_ZDROJU: &[&str] =
    &["FV střídač", "Bateriový střídač", "Dieselagregát", "Kogenerace", "Větrná turbína", "Malá vodní elektrárna"];
pub const DRUHY_KOMP: &[&str] = &["Kondenzátorová baterie", "Kondenzátor", "Aktivní filtr", "Kompenzační tlumivka (paralelní)"];

fn add_zdroj(k: &mut Knihovna, name: String, r: &ZdrojRaw, p_mw: f64, s_mva: f64) {
    let faze = if r.faze == 0 { 3 } else { r.faze };
    if !DRUHY_ZDROJU.contains(&r.druh.as_str()) {
        k.warnings.push(format!("{name}: neznámý druh zdroje \"{}\"", r.druh));
        return;
    }
    if !(p_mw > 0.0 && s_mva >= p_mw * (1.0 - 1e-9) && r.un_kv > 0.0 && matches!(faze, 1 | 3)) {
        k.warnings.push(format!("{name}: neplatné hodnoty (p {p_mw} MW, s {s_mva} MVA, Un {} kV, fází {faze})", r.un_kv));
        return;
    }
    k.zdroje.push(ZdrojType {
        name: leak(name),
        vyrobce: leak(r.vyrobce.clone()),
        rada: leak(r.rada.clone()),
        druh: leak(r.druh.clone()),
        p_mw,
        s_mva,
        un_kv: r.un_kv,
        faze,
        zdroj: leak(r.zdroj.clone()),
        overeno: r.overeno,
    });
}

fn add_komp(k: &mut Knihovna, name: String, r: &KompenzaceRaw, q_mvar: f64) {
    if !DRUHY_KOMP.contains(&r.druh.as_str()) {
        k.warnings.push(format!("{name}: neznámý druh kompenzace \"{}\"", r.druh));
        return;
    }
    // baterie a kondenzátory musí dodávat (q < 0), tlumivka odebírat (q > 0), filtr q = 0
    let ok = r.un_kv > 0.0
        && match r.druh.as_str() {
            "Aktivní filtr" => q_mvar == 0.0,
            "Kompenzační tlumivka (paralelní)" => q_mvar > 0.0,
            _ => q_mvar < 0.0,
        };
    if !ok {
        k.warnings.push(format!("{name}: neplatné hodnoty (q {q_mvar} Mvar, Un {} kV, druh {})", r.un_kv, r.druh));
        return;
    }
    k.kompenzace.push(KompenzaceType {
        name: leak(name),
        vyrobce: leak(r.vyrobce.clone()),
        rada: leak(r.rada.clone()),
        druh: leak(r.druh.clone()),
        q_mvar,
        un_kv: r.un_kv,
        zdroj: leak(r.zdroj.clone()),
        overeno: r.overeno,
    });
}

fn add_file(k: &mut Knihovna, label: &str, text: &str) {
    let f: Soubor = match ron::from_str(text) {
        Ok(f) => f,
        Err(e) => {
            k.warnings.push(format!("{label}: {e}"));
            return;
        }
    };
    for r in &f.zdroje {
        let cos = if r.cos_phi > 0.0 { r.cos_phi } else { 1.0 };
        if !r.nazev.is_empty() {
            let s = if r.s_mva > 0.0 { r.s_mva } else { r.p_mw / cos };
            add_zdroj(k, r.nazev.clone(), r, r.p_mw, s);
        } else if r.vykony_kw.is_empty() && r.vykony_kva.is_empty() {
            k.warnings.push(format!("{label}: zdroj {} {} nemá název ani výkony", r.vyrobce, r.rada));
        }
        for &kw in &r.vykony_kw {
            let name = format!("{} {} {} kW", r.vyrobce, r.rada, fmt_cz(kw));
            add_zdroj(k, name, r, kw / 1000.0, kw / 1000.0 / cos);
        }
        for &kva in &r.vykony_kva {
            let name = format!("{} {} {} kVA", r.vyrobce, r.rada, fmt_cz(kva));
            add_zdroj(k, name, r, kva / 1000.0 * cos, kva / 1000.0);
        }
    }
    for r in &f.kompenzace {
        if !r.nazev.is_empty() {
            add_komp(k, r.nazev.clone(), r, r.q_mvar);
        } else if r.vykony_kvar.is_empty() {
            k.warnings.push(format!("{label}: kompenzace {} {} nemá název ani výkony", r.vyrobce, r.rada));
        }
        for &kvar in &r.vykony_kvar {
            let znak = if r.druh == "Kompenzační tlumivka (paralelní)" { 1.0 } else { -1.0 };
            let vel = if kvar >= 1000.0 { format!("{} Mvar", fmt_cz(kvar / 1000.0)) } else { format!("{} kvar", fmt_cz(kvar)) };
            let name = format!("{} {} {}", r.vyrobce, r.rada, vel);
            add_komp(k, name, r, znak * kvar / 1000.0);
        }
    }
}

/// Vestavěné soubory (zabalené do programu).
const VESTAVENE: &[(&str, &str)] = &[("zdroje.ron", include_str!("../data/zdroje.ron"))];

fn nova() -> Knihovna {
    Knihovna { zdroje: Vec::new(), kompenzace: Vec::new(), warnings: Vec::new() }
}

fn load() -> Knihovna {
    let mut k = nova();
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
    let mut dup = Vec::new();
    let mut seen = std::collections::HashSet::new();
    k.zdroje.retain(|z| seen.insert(z.name) || {
        dup.push(format!("Duplicitní zdroj {} (vynechán)", z.name));
        false
    });
    let mut seen = std::collections::HashSet::new();
    k.kompenzace.retain(|c| seen.insert(c.name) || {
        dup.push(format!("Duplicitní kompenzace {} (vynechána)", c.name));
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

pub fn zdroje() -> &'static [ZdrojType] {
    &lib().zdroje
}

pub fn kompenzace() -> &'static [KompenzaceType] {
    &lib().kompenzace
}

/// Chyby a varování při načítání knihovny (prázdné = vše OK).
pub fn warnings() -> &'static [String] {
    &lib().warnings
}

pub fn find_zdroj(name: &str) -> Option<&'static ZdrojType> {
    zdroje().iter().find(|z| z.name == name)
}

pub fn find_kompenzace(name: &str) -> Option<&'static KompenzaceType> {
    kompenzace().iter().find(|c| c.name == name)
}

/// Jen pro testy: (počet zdrojů, počet kompenzací, varování).
#[cfg(test)]
pub(crate) fn test_parse(text: &str) -> (usize, usize, Vec<String>) {
    let mut k = nova();
    add_file(&mut k, "t", text);
    (k.zdroje.len(), k.kompenzace.len(), k.warnings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn vestavena() -> Knihovna {
        let mut k = nova();
        for (label, text) in VESTAVENE {
            add_file(&mut k, label, text);
        }
        k
    }

    #[test]
    fn builtin_loads_without_warnings() {
        let k = vestavena();
        assert!(k.warnings.is_empty(), "{:#?}", k.warnings);
        assert!(k.zdroje.len() + k.kompenzace.len() >= 300, "{} + {}", k.zdroje.len(), k.kompenzace.len());
        assert!(k.zdroje.len() > 200 && k.kompenzace.len() > 50);
        eprintln!("zdroje {} kompenzace {}", k.zdroje.len(), k.kompenzace.len());
    }

    #[test]
    fn names_unique() {
        let k = vestavena();
        let z: HashSet<_> = k.zdroje.iter().map(|z| z.name).collect();
        assert_eq!(z.len(), k.zdroje.len());
        let c: HashSet<_> = k.kompenzace.iter().map(|c| c.name).collect();
        assert_eq!(c.len(), k.kompenzace.len());
    }

    #[test]
    fn values_plausible() {
        let k = vestavena();
        for z in &k.zdroje {
            assert!(z.p_mw > 0.0, "{}", z.name);
            assert!(z.p_mw <= z.s_mva * (1.0 + 1e-9), "{}", z.name);
            assert!(z.un_kv > 0.0, "{}", z.name);
            assert!(matches!(z.faze, 1 | 3), "{}", z.name);
            assert!(!z.vyrobce.is_empty() && !z.zdroj.is_empty(), "{}", z.name);
            if z.faze == 1 {
                assert!(z.un_kv < 1.0, "{}", z.name);
            }
        }
        for c in &k.kompenzace {
            assert!(c.un_kv > 0.0 && !c.vyrobce.is_empty() && (!c.overeno || !c.zdroj.is_empty()), "{}", c.name);
            match c.druh {
                "Kondenzátorová baterie" | "Kondenzátor" => assert!(c.q_mvar < 0.0, "{}", c.name),
                "Kompenzační tlumivka (paralelní)" => assert!(c.q_mvar > 0.0, "{}", c.name),
                "Aktivní filtr" => assert_eq!(c.q_mvar, 0.0, "{}", c.name),
                d => panic!("{}: druh {d}", c.name),
            }
        }
        // všech šest druhů zdrojů je zastoupeno
        for d in DRUHY_ZDROJU {
            assert!(k.zdroje.iter().any(|z| z.druh == *d), "{d}");
        }
    }

    #[test]
    fn diesel_cos_phi() {
        let k = vestavena();
        let d = k.zdroje.iter().find(|z| z.name == "Caterpillar Cat DE 500 kVA").unwrap();
        assert!((d.s_mva - 0.5).abs() < 1e-12 && (d.p_mw - 0.4).abs() < 1e-12);
        assert_eq!(d.un_kv, 0.4);
        let f = k.zdroje.iter().find(|z| z.name == "Fronius Primo 8,2 kW").unwrap();
        assert_eq!(f.faze, 1);
        assert!((f.p_mw - 0.0082).abs() < 1e-12);
    }

    #[test]
    fn to_gen_and_to_load() {
        let k = vestavena();
        let z = k.zdroje.iter().find(|z| z.name == "Fronius Symo 10 kW").unwrap();
        let g = z.to_gen("FV1".into(), 3);
        assert_eq!((g.name.as_str(), g.bus, g.p_mw), ("FV1", 3, 0.01));
        let c = k.kompenzace.iter().find(|c| c.name == "Schneider Electric VarSet 100 kvar").unwrap();
        let l = c.to_load("KB1".into(), 2);
        assert_eq!((l.bus, l.q_mvar), (2, -0.1));
        assert!((l.p_mw - 0.0005).abs() < 1e-12);
        assert!(matches!(l.conn, LoadConn::Wye));
    }

    #[test]
    fn api_finds_items() {
        assert!(!zdroje().is_empty() && !kompenzace().is_empty());
        assert!(find_zdroj("Fronius Symo 10 kW").is_some());
        assert!(find_kompenzace("Schneider Electric VarSet 100 kvar").is_some());
        assert!(find_zdroj("neexistuje").is_none());
        let _ = warnings();
    }

    #[test]
    fn bad_rows_warn() {
        let mut k = nova();
        // 2 dobré, 1 se záporným výkonem, 1 s nulovým napětím
        add_file(
            &mut k,
            "t",
            r#"(zdroje: [(vyrobce: "X", rada: "Y", druh: "FV střídač", un_kv: 0.4, vykony_kw: [5.0, -1.0, 10.0]),
                         (vyrobce: "X", rada: "Z", druh: "FV střídač", vykony_kw: [5.0])],
                kabely: [], neco_jineho: 5)"#,
        );
        assert_eq!(k.zdroje.len(), 2);
        assert_eq!(k.warnings.len(), 2);
        // baterie s kladným q je chyba
        add_file(&mut k, "t2", r#"(kompenzace: [(nazev: "A", druh: "Kondenzátor", q_mvar: 0.1, un_kv: 0.4)])"#);
        assert!(k.kompenzace.is_empty());
        assert_eq!(k.warnings.len(), 3);
        add_file(&mut k, "zly", "(zdroje: [");
        assert_eq!(k.warnings.len(), 4);
    }
}
