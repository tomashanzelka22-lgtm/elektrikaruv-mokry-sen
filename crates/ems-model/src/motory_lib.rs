//! Knihovna asynchronních motorů (Siemens SIMOTICS, ABB, WEG).
//!
//! Formát jako u `zdroje_lib.rs`:
//! - vestavěná: `crates/ems-model/data/motory.ron` (zabalená do programu),
//! - uživatelská: `~/.ems/knihovna/*.ron` (z nich se bere JEN klíč `motory`).
//!
//! POZOR: hodnoty jsou TYPICKÉ (`overeno: false`), před reálným použitím je nutné je
//! ověřit v katalogu výrobce.

use std::sync::RwLock;

use serde::Deserialize;

use crate::{BusId, Motor, Rozbeh};

/// Typ motoru z knihovny.
#[derive(Debug, Clone)]
pub struct MotorType {
    pub name: &'static str,
    pub vyrobce: &'static str,
    pub rada: &'static str,
    /// Mechanický výkon [kW].
    pub p_kw: f64,
    pub un_kv: f64,
    pub cos_phi: f64,
    pub ucinnost: f64,
    /// Záběrný proud / jmenovitý proud.
    pub ia_in: f64,
    pub zdroj: &'static str,
    pub overeno: bool,
}

impl MotorType {
    /// Motor v modelu s přímým rozběhem a výchozím cos φ rozběhu 0,3.
    pub fn to_motor(&self, name: String, bus: BusId) -> Motor {
        Motor {
            name,
            bus,
            p_kw: self.p_kw,
            un_kv: self.un_kv,
            cos_phi: self.cos_phi,
            ucinnost: self.ucinnost,
            ia_in: self.ia_in,
            cos_rozbeh: 0.3,
            rozbeh: Rozbeh::Primy,
            znacka: None,
        }
    }
}

/// Položka řady: (p_kw, cos φ, účinnost, Ia/In).
type Polozka = (f64, f64, f64, f64);

#[derive(Debug, Default, Deserialize)]
struct RadaRaw {
    #[serde(default)]
    vyrobce: String,
    #[serde(default)]
    rada: String,
    #[serde(default)]
    un_kv: f64,
    #[serde(default)]
    polozky: Vec<Polozka>,
    #[serde(default)]
    zdroj: String,
    #[serde(default)]
    overeno: bool,
}

/// Z uživatelských souborů se bere jen klíč `motory`.
#[derive(Debug, Default, Deserialize)]
struct Soubor {
    #[serde(default)]
    motory: Vec<RadaRaw>,
}

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

fn fmt_cz(x: f64) -> String {
    if x.fract().abs() < 1e-9 {
        format!("{}", x as i64)
    } else {
        format!("{x}").replace('.', ",")
    }
}

struct Knihovna {
    motory: Vec<MotorType>,
    warnings: Vec<String>,
}

fn add_file(k: &mut Knihovna, label: &str, text: &str) {
    let f: Soubor = match ron::from_str(text) {
        Ok(f) => f,
        Err(e) => {
            k.warnings.push(format!("{label}: {e}"));
            return;
        }
    };
    for r in &f.motory {
        if r.polozky.is_empty() {
            k.warnings.push(format!("{label}: řada {} {} nemá položky", r.vyrobce, r.rada));
        }
        for &(p_kw, cos_phi, ucinnost, ia_in) in &r.polozky {
            let name = format!("{} {} {} kW", r.vyrobce, r.rada, fmt_cz(p_kw));
            let ok = p_kw > 0.0
                && r.un_kv > 0.0
                && cos_phi > 0.0
                && cos_phi <= 1.0
                && ucinnost > 0.0
                && ucinnost <= 1.0
                && ia_in >= 1.0;
            if !ok {
                k.warnings.push(format!("{name}: neplatné hodnoty"));
                continue;
            }
            k.motory.push(MotorType {
                name: leak(name),
                vyrobce: leak(r.vyrobce.clone()),
                rada: leak(r.rada.clone()),
                p_kw,
                un_kv: r.un_kv,
                cos_phi,
                ucinnost,
                ia_in,
                zdroj: leak(r.zdroj.clone()),
                overeno: r.overeno,
            });
        }
    }
}

const VESTAVENE: &[(&str, &str)] = &[("motory.ron", include_str!("../data/motory.ron"))];

fn load() -> Knihovna {
    let mut k = Knihovna { motory: Vec::new(), warnings: Vec::new() };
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
    let mut seen = std::collections::HashSet::new();
    let mut dup = Vec::new();
    k.motory.retain(|m| seen.insert(m.name) || {
        dup.push(format!("Duplicitní motor {} (vynechán)", m.name));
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

/// Znovu načte knihovnu ze souborů.
pub fn reload() {
    let k: &'static Knihovna = Box::leak(Box::new(load()));
    *LIB.write().unwrap_or_else(|e| e.into_inner()) = Some(k);
}

pub fn motory() -> &'static [MotorType] {
    &lib().motory
}

/// Chyby a varování při načítání knihovny (prázdné = vše OK).
pub fn warnings() -> &'static [String] {
    &lib().warnings
}

pub fn find_motor(name: &str) -> Option<&'static MotorType> {
    motory().iter().find(|m| m.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_loads_without_warnings() {
        let mut k = Knihovna { motory: vec![], warnings: vec![] };
        for (l, t) in VESTAVENE {
            add_file(&mut k, l, t);
        }
        assert!(k.warnings.is_empty(), "{:#?}", k.warnings);
        assert_eq!(k.motory.len(), 72);
        let names: std::collections::HashSet<_> = k.motory.iter().map(|m| m.name).collect();
        assert_eq!(names.len(), k.motory.len());
        assert!(k.motory.iter().all(|m| !m.overeno && (0.75..=315.0).contains(&m.p_kw)));
    }

    #[test]
    fn motor_as_load() {
        let m = find_motor("Siemens SIMOTICS GP 1LE1 (IE3) 22 kW").unwrap().to_motor("M1".into(), 0);
        let l = m.as_load();
        assert!(l.p_mw > 0.022 && l.q_mvar > 0.0);
        assert!((m.in_a() - 40.0).abs() < 8.0, "{}", m.in_a());
    }
}
