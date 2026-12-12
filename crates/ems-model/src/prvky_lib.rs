//! Knihovna prvků větví: sériové tlumivky a spínací prvky.
//!
//! Stejný princip jako `library.rs`:
//! - vestavěná data: `crates/ems-model/data/prvky.ron` (zabalená do programu),
//! - uživatelské soubory: `~/.ems/knihovna/*.ron` (viz `library::user_dir`). Z nich se berou
//!   jen klíče `tlumivky` a `spinace`, ostatní klíče (kabely, trafa, ochrany...) se přeskočí.
//!
//! Soubor má dva (nepovinné) seznamy:
//! - `tlumivky`: `(vyrobce, rada, nazev, params: (r_ohm, x_ohm, in_a, un_kv), zdroj, overeno)`
//! - `spinace`: `(vyrobce, rada, nazev, params: (kind, un_kv, in_a, icw_ka, icn_ka, closed), zdroj, overeno)`
//!
//! Všechna pole jsou nepovinná (`serde(default)`), neznámá pole se ignorují. Položka bez názvu
//! se vynechá s varováním. POZOR: vestavěné hodnoty jsou TYPICKÉ pro danou řadu (overeno: false)
//! a před reálným použitím je nutné je ověřit v katalogu výrobce.

use std::sync::RwLock;

use serde::Deserialize;

use crate::{ReactorParams, SwitchParams};

/// Typ tlumivky z knihovny.
#[derive(Debug, Clone)]
pub struct ReactorType {
    /// Plný název, jedinečný v knihovně.
    pub name: &'static str,
    pub vyrobce: &'static str,
    pub rada: &'static str,
    pub params: ReactorParams,
    pub zdroj: &'static str,
    pub overeno: bool,
}

/// Typ spínacího prvku z knihovny.
#[derive(Debug, Clone)]
pub struct SwitchType {
    pub name: &'static str,
    pub vyrobce: &'static str,
    pub rada: &'static str,
    pub params: SwitchParams,
    pub zdroj: &'static str,
    pub overeno: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RawReactor {
    vyrobce: String,
    rada: String,
    nazev: String,
    params: ReactorParams,
    zdroj: String,
    overeno: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RawSwitch {
    vyrobce: String,
    rada: String,
    nazev: String,
    params: SwitchParams,
    zdroj: String,
    overeno: bool,
}

/// Soubor knihovny: bereme jen svoje klíče, jiné klíče se ignorují (žádné deny_unknown_fields).
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Soubor {
    tlumivky: Vec<RawReactor>,
    spinace: Vec<RawSwitch>,
}

struct Knihovna {
    reactors: Vec<ReactorType>,
    switches: Vec<SwitchType>,
    warnings: Vec<String>,
}

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

fn add_file(k: &mut Knihovna, label: &str, text: &str) {
    let f: Soubor = match ron::from_str(text) {
        Ok(f) => f,
        Err(e) => {
            k.warnings.push(format!("{label}: {e}"));
            return;
        }
    };
    for t in f.tlumivky {
        if t.nazev.is_empty() {
            k.warnings.push(format!("{label}: tlumivka bez názvu (vynechána)"));
            continue;
        }
        k.reactors.push(ReactorType {
            name: leak(t.nazev),
            vyrobce: leak(t.vyrobce),
            rada: leak(t.rada),
            params: t.params,
            zdroj: leak(t.zdroj),
            overeno: t.overeno,
        });
    }
    for s in f.spinace {
        if s.nazev.is_empty() {
            k.warnings.push(format!("{label}: spínací prvek bez názvu (vynechán)"));
            continue;
        }
        k.switches.push(SwitchType {
            name: leak(s.nazev),
            vyrobce: leak(s.vyrobce),
            rada: leak(s.rada),
            params: s.params,
            zdroj: leak(s.zdroj),
            overeno: s.overeno,
        });
    }
}

/// Vestavěné soubory (zabalené do programu).
const VESTAVENE: &[(&str, &str)] = &[("prvky.ron", include_str!("../data/prvky.ron"))];

fn new_lib() -> Knihovna {
    Knihovna { reactors: Vec::new(), switches: Vec::new(), warnings: Vec::new() }
}

fn load() -> Knihovna {
    let mut k = new_lib();
    for (label, text) in VESTAVENE {
        add_file(&mut k, label, text);
    }
    if let Some(dir) = crate::library::user_dir() {
        if let Ok(rd) = std::fs::read_dir(&dir) {
            let mut paths: Vec<_> =
                rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "ron")).collect();
            paths.sort();
            for p in paths {
                // Chyby čtení hlásí už `library`; tady jen tiše přeskoč nečitelné soubory.
                if let Ok(t) = std::fs::read_to_string(&p) {
                    add_file_user(&mut k, &p.display().to_string(), &t);
                }
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    let mut dup = Vec::new();
    k.reactors.retain(|t| {
        seen.insert(t.name) || {
            dup.push(format!("Duplicitní tlumivka {} (vynechána)", t.name));
            false
        }
    });
    let mut seen = std::collections::HashSet::new();
    k.switches.retain(|t| {
        seen.insert(t.name) || {
            dup.push(format!("Duplicitní spínací prvek {} (vynechán)", t.name));
            false
        }
    });
    k.warnings.extend(dup);
    k
}

/// Uživatelský soubor: když v něm nejsou naše klíče a nejde o náš formát, nehlásí se chyba
/// (soubor je určen jiným knihovnám, o jeho chybách informuje ta jeho).
fn add_file_user(k: &mut Knihovna, label: &str, text: &str) {
    let mut tmp = new_lib();
    add_file(&mut tmp, label, text);
    k.reactors.append(&mut tmp.reactors);
    k.switches.append(&mut tmp.switches);
    // Chyby parsování celého souboru ignoruj jen tehdy, když soubor naše klíče vůbec neobsahuje.
    if text.contains("tlumivky") || text.contains("spinace") {
        k.warnings.append(&mut tmp.warnings);
    }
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

pub fn tlumivky() -> &'static [ReactorType] {
    &lib().reactors
}

pub fn spinace() -> &'static [SwitchType] {
    &lib().switches
}

/// Chyby a varování při načítání (prázdné = vše OK).
pub fn warnings() -> &'static [String] {
    &lib().warnings
}

pub fn find_tlumivka(name: &str) -> Option<&'static ReactorType> {
    tlumivky().iter().find(|t| t.name == name)
}

pub fn find_spinac(name: &str) -> Option<&'static SwitchType> {
    spinace().iter().find(|t| t.name == name)
}

/// Jen pro testy: (počet tlumivek, počet spínačů, varování).
#[cfg(test)]
pub(crate) fn test_parse(text: &str) -> (usize, usize, Vec<String>) {
    let mut k = new_lib();
    add_file(&mut k, "t", text);
    (k.reactors.len(), k.switches.len(), k.warnings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SwitchKind;
    use std::collections::HashSet;

    #[test]
    fn builtin_loads_without_warnings() {
        let mut k = new_lib();
        for (label, text) in VESTAVENE {
            add_file(&mut k, label, text);
        }
        assert!(k.warnings.is_empty(), "{:#?}", k.warnings);
        assert!(k.reactors.len() >= 10, "{}", k.reactors.len());
        assert!(k.switches.len() >= 20, "{}", k.switches.len());
    }

    #[test]
    fn names_unique() {
        let t: HashSet<_> = tlumivky().iter().map(|t| t.name).collect();
        assert_eq!(t.len(), tlumivky().len());
        let s: HashSet<_> = spinace().iter().map(|t| t.name).collect();
        assert_eq!(s.len(), spinace().len());
    }

    #[test]
    fn values_plausible_and_honest() {
        for t in tlumivky() {
            let p = &t.params;
            assert!(p.x_ohm > 0.0 && p.r_ohm >= 0.0 && p.r_ohm < p.x_ohm, "{}", t.name);
            assert!(p.in_a > 0.0 && p.un_kv > 1.0, "{}", t.name);
            assert!(!t.vyrobce.is_empty() && !t.zdroj.is_empty(), "{}", t.name);
            assert!(!t.overeno || t.zdroj.starts_with("http"), "{}", t.name);
        }
        for s in spinace() {
            let p = &s.params;
            assert!(p.in_a > 0.0 && p.un_kv > 0.0 && p.closed, "{}", s.name);
            assert!(!s.vyrobce.is_empty() && !s.zdroj.is_empty(), "{}", s.name);
            assert!(!s.overeno || s.zdroj.starts_with("http"), "{}", s.name);
            if p.kind == SwitchKind::CircuitBreaker {
                assert!(p.icn_ka > 0.0 && p.un_kv > 1.0, "{}", s.name);
            }
        }
        for k in SwitchKind::ALL {
            assert!(spinace().iter().any(|s| s.params.kind == k), "{k:?}");
        }
    }

    #[test]
    fn find_works() {
        let t = tlumivky().first().unwrap();
        assert_eq!(find_tlumivka(t.name).unwrap().name, t.name);
        assert!(find_tlumivka("neexistuje").is_none());
        let s = spinace().first().unwrap();
        assert_eq!(find_spinac(s.name).unwrap().name, s.name);
        assert!(find_spinac("neexistuje").is_none());
    }

    #[test]
    fn foreign_keys_and_missing_fields_are_ignored() {
        let mut k = new_lib();
        add_file(
            &mut k,
            "t",
            r#"(kabely: [(vyrobce: "X", nazev: "Y", neco: 1)], trafa: [], ochrany: 5,
                tlumivky: [(nazev: "T1", params: (x_ohm: 1.0), cizi_pole: true)],
                spinace: [(nazev: "S1"), (vyrobce: "bez názvu")])"#,
        );
        assert_eq!(k.reactors.len(), 1);
        assert_eq!(k.reactors[0].params.x_ohm, 1.0);
        assert_eq!(k.switches.len(), 1);
        assert!(k.switches[0].params.closed);
        assert_eq!(k.warnings.len(), 1);
        // Soubor bez našich klíčů: žádné položky, žádné varování.
        let mut k = new_lib();
        add_file(&mut k, "t", "(kabely: [])");
        assert!(k.reactors.is_empty() && k.switches.is_empty() && k.warnings.is_empty());
    }
}
