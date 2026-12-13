//! Vlastní součástky zadané uživatelem: formulář, validace a ukládání do `vlastni.ron`.
//!
//! Soubor `library::user_dir()/vlastni.ron` načítají všechny knihovny (každá bere svůj klíč:
//! `kabely`, `trafa`, `tlumivky`, `spinace`, `ochrany: (polozky: [...])`, `zdroje`, `kompenzace`).
//! Vlastní kategorie jsou pod klíčem `vlastni` a čte je tento modul.

use std::path::{Path, PathBuf};
use std::sync::RwLock;

use serde::{Deserialize, Serialize};

use crate::{
    McbCurve, ProtKind, ReactorParams, SwitchKind, SwitchParams, TrafoParams, TvarZnacky, VectorGroup, Znacka,
    Gen, Load, LoadConn, BusId,
};

pub const VYROBCE_VYCHOZI: &str = "Vlastní";
pub const ZDROJ_TEXT: &str = "zadáno uživatelem";
pub const SOUBOR: &str = "vlastni.ron";

// ---------------------------------------------------------------- formát souboru

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KabelZ {
    pub vyrobce: String,
    pub nazev: String,
    pub skupina: String,
    pub r: f64,
    pub x: f64,
    pub b: f64,
    pub iz: f64,
    pub n: bool,
    pub pe: bool,
    pub un_kv: f64,
    pub zdroj: String,
    pub overeno: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrafoZ {
    pub vyrobce: String,
    pub nazev: String,
    pub params: TrafoParams,
    pub zdroj: String,
    pub overeno: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TlumivkaZ {
    pub vyrobce: String,
    pub rada: String,
    pub nazev: String,
    pub params: ReactorParams,
    pub zdroj: String,
    pub overeno: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpinacZ {
    pub vyrobce: String,
    pub rada: String,
    pub nazev: String,
    pub params: SwitchParams,
    pub zdroj: String,
    pub overeno: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OchranaZ {
    pub vyrobce: String,
    pub nazev: String,
    pub rada: String,
    pub druh: String,
    pub kind: ProtKind,
    pub in_a: f64,
    pub icn_ka: f64,
    pub rcd_ma: Option<f64>,
    pub zdroj: String,
    pub overeno: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ZdrojZ {
    pub vyrobce: String,
    pub rada: String,
    pub druh: String,
    pub nazev: String,
    pub p_mw: f64,
    pub s_mva: f64,
    pub un_kv: f64,
    pub faze: u8,
    pub zdroj: String,
    pub overeno: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KompenzaceZ {
    pub vyrobce: String,
    pub rada: String,
    pub druh: String,
    pub nazev: String,
    /// Záporné = kapacitní dodávka, kladné = induktivní odběr [Mvar].
    pub q_mvar: f64,
    pub un_kv: f64,
    pub zdroj: String,
    pub overeno: bool,
}

/// Chování vlastní kategorie ve výpočtu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Chovani {
    /// Jako tlumivka (R, X, In, Un).
    Seriovy,
    /// Zátěž (P, Q).
    Zatez,
    /// Zdroj (P).
    Zdroj,
}

impl Chovani {
    pub const ALL: [Chovani; 3] = [Chovani::Seriovy, Chovani::Zatez, Chovani::Zdroj];
    pub fn label(self) -> &'static str {
        match self {
            Chovani::Seriovy => "Sériový prvek",
            Chovani::Zatez => "Zátěž",
            Chovani::Zdroj => "Zdroj",
        }
    }
}

/// Číselné hodnoty vlastní kategorie (nepoužité zůstávají 0).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hodnoty {
    pub r_ohm: f64,
    pub x_ohm: f64,
    pub in_a: f64,
    pub un_kv: f64,
    pub p_kw: f64,
    pub q_kvar: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VlastniZ {
    pub name: String,
    pub kategorie: String,
    pub chovani: Chovani,
    pub hodnoty: Hodnoty,
    pub znacka: Option<Znacka>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OchranyZ {
    pub polozky: Vec<OchranaZ>,
}

/// Celý soubor `vlastni.ron`.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Soubor {
    pub kabely: Vec<KabelZ>,
    pub trafa: Vec<TrafoZ>,
    pub tlumivky: Vec<TlumivkaZ>,
    pub spinace: Vec<SpinacZ>,
    pub ochrany: OchranyZ,
    pub zdroje: Vec<ZdrojZ>,
    pub kompenzace: Vec<KompenzaceZ>,
    pub vlastni: Vec<VlastniZ>,
}

/// Jedna uložitelná položka.
#[derive(Debug, Clone, PartialEq)]
pub enum Polozka {
    Kabel(KabelZ),
    Trafo(TrafoZ),
    Tlumivka(TlumivkaZ),
    Spinac(SpinacZ),
    Ochrana(OchranaZ),
    Zdroj(ZdrojZ),
    Kompenzace(KompenzaceZ),
    Vlastni(VlastniZ),
}

pub fn cesta(dir: &Path) -> PathBuf {
    dir.join(SOUBOR)
}

/// Načte `vlastni.ron` ze složky; chybějící soubor = prázdný.
pub fn nacti(dir: &Path) -> Result<Soubor, String> {
    let p = cesta(dir);
    if !p.exists() {
        return Ok(Soubor::default());
    }
    let t = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
    ron::from_str(&t).map_err(|e| format!("{}: {e}", p.display()))
}

/// Načte soubor, přidá položku a zapíše zpět.
pub fn pridej(dir: &Path, p: Polozka) -> Result<(), String> {
    let mut s = nacti(dir)?;
    match p {
        Polozka::Kabel(x) => s.kabely.push(x),
        Polozka::Trafo(x) => s.trafa.push(x),
        Polozka::Tlumivka(x) => s.tlumivky.push(x),
        Polozka::Spinac(x) => s.spinace.push(x),
        Polozka::Ochrana(x) => s.ochrany.polozky.push(x),
        Polozka::Zdroj(x) => s.zdroje.push(x),
        Polozka::Kompenzace(x) => s.kompenzace.push(x),
        Polozka::Vlastni(x) => s.vlastni.push(x),
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let t = ron::ser::to_string_pretty(&s, ron::ser::PrettyConfig::default()).map_err(|e| e.to_string())?;
    std::fs::write(cesta(dir), t).map_err(|e| format!("{}: {e}", cesta(dir).display()))
}

/// Uloží do uživatelské složky a přenačte všechny knihovny.
pub fn uloz(p: Polozka) -> Result<(), String> {
    let dir = crate::library::user_dir().ok_or("Nelze zjistit domovskou složku (HOME)")?;
    pridej(&dir, p)?;
    reload_all();
    Ok(())
}

/// Přenačte všechny knihovny ze souborů.
pub fn reload_all() {
    crate::library::reload();
    crate::prvky_lib::reload();
    crate::ochrany_lib::reload();
    crate::zdroje_lib::reload();
    reload();
}

// ---------------------------------------------------------------- vlastní kategorie v knihovně

/// Položka vlastní kategorie načtená z knihovny.
#[derive(Debug, Clone)]
pub struct VlastniType {
    pub name: &'static str,
    pub kategorie: &'static str,
    pub chovani: Chovani,
    pub hodnoty: Hodnoty,
    pub znacka: Option<Znacka>,
}

impl VlastniType {
    /// Parametry sériového prvku (ve výpočtu jako tlumivka).
    pub fn to_reactor(&self) -> ReactorParams {
        ReactorParams { r_ohm: self.hodnoty.r_ohm, x_ohm: self.hodnoty.x_ohm, in_a: self.hodnoty.in_a, un_kv: self.hodnoty.un_kv }
    }
    pub fn to_load(&self, name: String, bus: BusId) -> Load {
        Load {
            name,
            bus,
            p_mw: self.hodnoty.p_kw / 1000.0,
            q_mvar: self.hodnoty.q_kvar / 1000.0,
            conn: LoadConn::Wye,
            znacka: self.znacka.clone(),
            profil: Default::default(),
        }
    }
    pub fn to_gen(&self, name: String, bus: BusId) -> Gen {
        Gen { name, bus, p_mw: self.hodnoty.p_kw / 1000.0, znacka: self.znacka.clone(), profil: Default::default() }
    }
}

struct Knihovna {
    items: Vec<VlastniType>,
}

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

fn load() -> Knihovna {
    let mut items = Vec::new();
    if let Some(dir) = crate::library::user_dir() {
        if let Ok(s) = nacti(&dir) {
            for v in s.vlastni {
                if v.name.is_empty() || items.iter().any(|i: &VlastniType| i.name == v.name) {
                    continue;
                }
                items.push(VlastniType {
                    name: leak(v.name),
                    kategorie: leak(v.kategorie),
                    chovani: v.chovani,
                    hodnoty: v.hodnoty,
                    znacka: v.znacka,
                });
            }
        }
    }
    Knihovna { items }
}

static LIB: RwLock<Option<&'static Knihovna>> = RwLock::new(None);

fn lib() -> &'static Knihovna {
    if let Some(k) = *LIB.read().unwrap_or_else(|e| e.into_inner()) {
        return k;
    }
    let mut w = LIB.write().unwrap_or_else(|e| e.into_inner());
    *w.get_or_insert_with(|| Box::leak(Box::new(load())))
}

/// Znovu načte vlastní kategorie.
pub fn reload() {
    let k: &'static Knihovna = Box::leak(Box::new(load()));
    *LIB.write().unwrap_or_else(|e| e.into_inner()) = Some(k);
}

/// Položky vlastních kategorií.
pub fn vlastni() -> &'static [VlastniType] {
    &lib().items
}

pub fn find_vlastni(name: &str) -> Option<&'static VlastniType> {
    vlastni().iter().find(|v| v.name == name)
}

/// Je název už použitý v některé knihovně?
pub fn nazev_obsazen(name: &str) -> bool {
    crate::library::find_cable(name).is_some()
        || crate::library::find_trafo(name).is_some()
        || crate::prvky_lib::find_tlumivka(name).is_some()
        || crate::prvky_lib::find_spinac(name).is_some()
        || crate::ochrany_lib::find_ochrana(name).is_some()
        || crate::zdroje_lib::find_zdroj(name).is_some()
        || crate::zdroje_lib::find_kompenzace(name).is_some()
        || find_vlastni(name).is_some()
}

/// Existující skupiny kabelů (pro výběr).
pub fn skupiny_kabelu() -> Vec<&'static str> {
    let mut v: Vec<&'static str> = Vec::new();
    for c in crate::library::cables() {
        if !v.contains(&c.group) {
            v.push(c.group);
        }
    }
    v
}

// ---------------------------------------------------------------- formulář

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kategorie {
    Kabel,
    Trafo,
    Tlumivka,
    Spinac,
    Ochrana,
    Zdroj,
    Kompenzace,
    Vlastni,
}

impl Kategorie {
    pub const ALL: [Kategorie; 8] = [
        Kategorie::Kabel,
        Kategorie::Trafo,
        Kategorie::Tlumivka,
        Kategorie::Spinac,
        Kategorie::Ochrana,
        Kategorie::Zdroj,
        Kategorie::Kompenzace,
        Kategorie::Vlastni,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Kategorie::Kabel => "Kabel",
            Kategorie::Trafo => "Trafo",
            Kategorie::Tlumivka => "Tlumivka",
            Kategorie::Spinac => "Spínací prvek",
            Kategorie::Ochrana => "Ochrana",
            Kategorie::Zdroj => "Zdroj",
            Kategorie::Kompenzace => "Kompenzace",
            Kategorie::Vlastni => "Vlastní kategorie",
        }
    }
}

/// Druh ochrany ve formuláři.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DruhOchrany {
    McbB,
    McbC,
    McbD,
    FuseGg,
}

impl DruhOchrany {
    pub const ALL: [DruhOchrany; 4] = [DruhOchrany::McbB, DruhOchrany::McbC, DruhOchrany::McbD, DruhOchrany::FuseGg];
    pub fn label(self) -> &'static str {
        match self {
            DruhOchrany::McbB => "Jistič B",
            DruhOchrany::McbC => "Jistič C",
            DruhOchrany::McbD => "Jistič D",
            DruhOchrany::FuseGg => "Pojistka gG",
        }
    }
    fn kind(self) -> ProtKind {
        match self {
            DruhOchrany::McbB => ProtKind::Mcb(McbCurve::B),
            DruhOchrany::McbC => ProtKind::Mcb(McbCurve::C),
            DruhOchrany::McbD => ProtKind::Mcb(McbCurve::D),
            DruhOchrany::FuseGg => ProtKind::FuseGg,
        }
    }
}

/// Značka vlastní kategorie: univerzální, nebo vlastní.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VolbaZnacky {
    Univerzalni,
    Vlastni,
}

/// Obsah dialogu „Vlastní součástka“. Čísla jsou text (s čárkou nebo tečkou).
#[derive(Debug, Clone)]
pub struct Formular {
    pub kategorie: Kategorie,
    pub nazev: String,
    pub vyrobce: String,
    // kabel
    pub skupina: String,
    pub r: String,
    pub x: String,
    pub b: String,
    pub iz: String,
    pub n: bool,
    pub pe: bool,
    pub un: String,
    // trafo
    pub s_mva: String,
    pub u_vn: String,
    pub u_nn: String,
    pub uk: String,
    pub pk: String,
    pub skupina_spojeni: VectorGroup,
    // tlumivka / spínač / ochrana
    pub in_a: String,
    pub icw: String,
    pub icn: String,
    pub druh_spinace: SwitchKind,
    pub druh_ochrany: DruhOchrany,
    pub rcd_ma: String,
    // zdroj / kompenzace
    pub druh_zdroje: String,
    pub p_kw: String,
    pub s_kva: String,
    pub faze: u8,
    pub druh_komp: String,
    pub q_kvar: String,
    // vlastní kategorie
    pub kat_nazev: String,
    pub chovani: Chovani,
    pub volba_znacky: VolbaZnacky,
    pub tvar: TvarZnacky,
    pub text_znacky: String,
    // správa součástek
    /// Právě upravovaná položka (kategorie, původní název); `None` = nová.
    pub uprava: Option<(Kategorie, String)>,
    /// Je zobrazena záložka „Moje součástky“.
    pub seznam: bool,
    /// Položka čekající na potvrzení smazání.
    pub mazani: Option<(Kategorie, String)>,
}

impl Default for Formular {
    fn default() -> Self {
        Self {
            kategorie: Kategorie::Kabel,
            nazev: String::new(),
            vyrobce: String::new(),
            skupina: skupiny_kabelu().first().map(|s| s.to_string()).unwrap_or_default(),
            r: String::new(),
            x: String::new(),
            b: "0".into(),
            iz: String::new(),
            n: true,
            pe: true,
            un: String::new(),
            s_mva: String::new(),
            u_vn: String::new(),
            u_nn: String::new(),
            uk: String::new(),
            pk: String::new(),
            skupina_spojeni: VectorGroup::default(),
            in_a: String::new(),
            icw: "0".into(),
            icn: String::new(),
            druh_spinace: SwitchKind::default(),
            druh_ochrany: DruhOchrany::McbC,
            rcd_ma: String::new(),
            druh_zdroje: crate::zdroje_lib::DRUHY_ZDROJU[0].to_string(),
            p_kw: String::new(),
            s_kva: String::new(),
            faze: 3,
            druh_komp: "Kondenzátorová baterie".into(),
            q_kvar: String::new(),
            kat_nazev: String::new(),
            chovani: Chovani::Seriovy,
            volba_znacky: VolbaZnacky::Univerzalni,
            tvar: TvarZnacky::Obdelnik,
            text_znacky: String::new(),
            uprava: None,
            seznam: false,
            mazani: None,
        }
    }
}

/// Druh kompenzace bez jalového výkonu (Q = 0, nezadává se).
pub const AKTIVNI_FILTR: &str = "Aktivní filtr";

/// Druhy kompenzace nabízené ve formuláři.
pub const DRUHY_KOMP_FORM: [&str; 4] =
    ["Kondenzátorová baterie", "Kondenzátor", AKTIVNI_FILTR, "Kompenzační tlumivka (paralelní)"];

/// Číslo z textu (čárka i tečka).
pub fn parse_cislo(s: &str) -> Option<f64> {
    s.trim().replace(',', ".").parse::<f64>().ok().filter(|v| v.is_finite())
}

/// Univerzální značka: obdélník s prvními znaky názvu kategorie (max. 4).
pub fn univerzalni_znacka(kategorie: &str) -> Znacka {
    Znacka { tvar: TvarZnacky::Obdelnik, text: kategorie.trim().chars().take(4).collect() }
}

impl Formular {
    /// Značka, jak bude uložena (jen vlastní kategorie).
    pub fn znacka(&self) -> Znacka {
        match self.volba_znacky {
            VolbaZnacky::Univerzalni => univerzalni_znacka(&self.kat_nazev),
            VolbaZnacky::Vlastni => Znacka { tvar: self.tvar, text: self.text_znacky.trim().chars().take(4).collect() },
        }
    }

    fn vyrobce_nebo_vychozi(&self) -> String {
        let v = self.vyrobce.trim();
        if v.is_empty() { VYROBCE_VYCHOZI.into() } else { v.into() }
    }

    /// Zkontroluje formulář; prázdný seznam = lze uložit.
    pub fn chyby(&self) -> Vec<String> {
        self.zpracuj().err().unwrap_or_default()
    }

    /// Sestaví položku k uložení, nebo vrátí seznam chyb.
    pub fn sestav(&self) -> Result<Polozka, Vec<String>> {
        self.zpracuj()
    }

    fn zpracuj(&self) -> Result<Polozka, Vec<String>> {
        let mut e: Vec<String> = Vec::new();
        let nazev = self.nazev.trim().to_string();
        if nazev.is_empty() {
            e.push("Název nesmí být prázdný.".into());
        } else if nazev_obsazen(&nazev) && self.uprava.as_ref().map(|(_, n)| n.as_str()) != Some(nazev.as_str()) {
            e.push(format!("Název „{nazev}“ už v knihovně existuje."));
        }
        // kladné číslo (> 0)
        let kl = |txt: &str, jm: &str, e: &mut Vec<String>| -> f64 {
            match parse_cislo(txt) {
                Some(v) if v > 0.0 => v,
                Some(_) => {
                    e.push(format!("{jm} musí být kladné."));
                    0.0
                }
                None => {
                    e.push(format!("{jm}: zadejte číslo."));
                    0.0
                }
            }
        };
        // nezáporné číslo (>= 0)
        let nz = |txt: &str, jm: &str, e: &mut Vec<String>| -> f64 {
            match parse_cislo(txt) {
                Some(v) if v >= 0.0 => v,
                Some(_) => {
                    e.push(format!("{jm} nesmí být záporné."));
                    0.0
                }
                None => {
                    e.push(format!("{jm}: zadejte číslo."));
                    0.0
                }
            }
        };
        let vyrobce = self.vyrobce_nebo_vychozi();
        let zdroj = ZDROJ_TEXT.to_string();
        let res = match self.kategorie {
            Kategorie::Kabel => {
                if self.skupina.trim().is_empty() {
                    e.push("Vyberte skupinu.".into());
                }
                let r = kl(&self.r, "R", &mut e);
                let x = kl(&self.x, "X", &mut e);
                let b = nz(&self.b, "B", &mut e);
                let iz = kl(&self.iz, "Iz", &mut e);
                let un = kl(&self.un, "Un", &mut e);
                Polozka::Kabel(KabelZ {
                    vyrobce, nazev: nazev.clone(), skupina: self.skupina.trim().into(), r, x, b, iz,
                    n: self.n, pe: self.pe, un_kv: un, zdroj, overeno: false,
                })
            }
            Kategorie::Trafo => {
                let s = kl(&self.s_mva, "S", &mut e);
                let vn = kl(&self.u_vn, "UVN", &mut e);
                let nn = kl(&self.u_nn, "UNN", &mut e);
                let uk = kl(&self.uk, "uk", &mut e);
                let pk = kl(&self.pk, "Pk", &mut e);
                if vn > 0.0 && nn > 0.0 && vn <= nn {
                    e.push("UVN musí být větší než UNN.".into());
                }
                Polozka::Trafo(TrafoZ {
                    vyrobce, nazev: nazev.clone(),
                    params: TrafoParams { s_mva: s, u_hv_kv: vn, u_lv_kv: nn, uk_pct: uk, pk_kw: pk, vector_group: self.skupina_spojeni, ..Default::default() },
                    zdroj, overeno: false,
                })
            }
            Kategorie::Tlumivka => {
                let r = nz(&self.r, "R", &mut e);
                let x = kl(&self.x, "X", &mut e);
                let i = kl(&self.in_a, "In", &mut e);
                let un = kl(&self.un, "Un", &mut e);
                Polozka::Tlumivka(TlumivkaZ {
                    vyrobce, rada: String::new(), nazev: nazev.clone(),
                    params: ReactorParams { r_ohm: r, x_ohm: x, in_a: i, un_kv: un }, zdroj, overeno: false,
                })
            }
            Kategorie::Spinac => {
                let un = kl(&self.un, "Un", &mut e);
                let i = kl(&self.in_a, "In", &mut e);
                let icw = nz(&self.icw, "Icw", &mut e);
                let icn = nz(&self.icn, "Icn", &mut e);
                Polozka::Spinac(SpinacZ {
                    vyrobce, rada: String::new(), nazev: nazev.clone(),
                    params: SwitchParams { kind: self.druh_spinace, un_kv: un, in_a: i, icw_ka: icw, icn_ka: icn, closed: true },
                    zdroj, overeno: false,
                })
            }
            Kategorie::Ochrana => {
                let i = kl(&self.in_a, "In", &mut e);
                let icn = kl(&self.icn, "Icn", &mut e);
                let rcd = if self.rcd_ma.trim().is_empty() { None } else { Some(kl(&self.rcd_ma, "RCD", &mut e)) };
                let druh = match (self.druh_ochrany, rcd) {
                    (DruhOchrany::FuseGg, _) => "Pojistka gG",
                    (_, Some(_)) => "Jistič s chráničem",
                    _ => "Jistič",
                };
                Polozka::Ochrana(OchranaZ {
                    vyrobce, nazev: nazev.clone(), rada: String::new(), druh: druh.into(),
                    kind: self.druh_ochrany.kind(), in_a: i, icn_ka: icn, rcd_ma: rcd, zdroj, overeno: false,
                })
            }
            Kategorie::Zdroj => {
                let p = kl(&self.p_kw, "P", &mut e);
                let s = kl(&self.s_kva, "S", &mut e);
                let un = kl(&self.un, "Un", &mut e);
                if p > 0.0 && s > 0.0 && s < p * (1.0 - 1e-9) {
                    e.push("S nesmí být menší než P.".into());
                }
                if !matches!(self.faze, 1 | 3) {
                    e.push("Počet fází musí být 1 nebo 3.".into());
                }
                Polozka::Zdroj(ZdrojZ {
                    vyrobce, rada: String::new(), druh: self.druh_zdroje.clone(), nazev: nazev.clone(),
                    p_mw: p / 1000.0, s_mva: s / 1000.0, un_kv: un, faze: self.faze, zdroj, overeno: false,
                })
            }
            Kategorie::Kompenzace => {
                let q = if self.druh_komp == AKTIVNI_FILTR { 0.0 } else { kl(&self.q_kvar, "Q", &mut e) };
                let un = kl(&self.un, "Un", &mut e);
                // kapacitní dodávka = záporné Q v modelu; paralelní tlumivka odebírá (kladné)
                let znak = if self.druh_komp == "Kompenzační tlumivka (paralelní)" { 1.0 } else { -1.0 };
                Polozka::Kompenzace(KompenzaceZ {
                    vyrobce, rada: String::new(), druh: self.druh_komp.clone(), nazev: nazev.clone(),
                    q_mvar: if q == 0.0 { 0.0 } else { znak * q / 1000.0 }, un_kv: un, zdroj, overeno: false,
                })
            }
            Kategorie::Vlastni => {
                if self.kat_nazev.trim().is_empty() {
                    e.push("Zadejte název kategorie.".into());
                }
                let mut h = Hodnoty::default();
                match self.chovani {
                    Chovani::Seriovy => {
                        h.r_ohm = nz(&self.r, "R", &mut e);
                        h.x_ohm = kl(&self.x, "X", &mut e);
                        h.in_a = kl(&self.in_a, "In", &mut e);
                        h.un_kv = kl(&self.un, "Un", &mut e);
                    }
                    Chovani::Zatez => {
                        h.p_kw = kl(&self.p_kw, "P", &mut e);
                        h.q_kvar = kl(&self.q_kvar, "Q", &mut e);
                    }
                    Chovani::Zdroj => h.p_kw = kl(&self.p_kw, "P", &mut e),
                }
                if self.volba_znacky == VolbaZnacky::Vlastni {
                    let t = self.text_znacky.trim();
                    if t.is_empty() {
                        e.push("Text značky nesmí být prázdný.".into());
                    } else if t.chars().count() > 4 {
                        e.push("Text značky má nejvýše 4 znaky.".into());
                    }
                }
                Polozka::Vlastni(VlastniZ {
                    name: nazev.clone(), kategorie: self.kat_nazev.trim().into(), chovani: self.chovani,
                    hodnoty: h, znacka: Some(self.znacka()),
                })
            }
        };
        if e.is_empty() { Ok(res) } else { Err(e) }
    }
}

// ---------------------------------------------------------------- správa uložených položek

/// Řádek seznamu „Moje součástky“.
#[derive(Debug, Clone, PartialEq)]
pub struct Radek {
    pub kategorie: Kategorie,
    pub nazev: String,
    pub vyrobce: String,
    /// Název vlastní kategorie (jen u `Kategorie::Vlastni`).
    pub podkategorie: String,
}

impl Polozka {
    pub fn kategorie(&self) -> Kategorie {
        match self {
            Polozka::Kabel(_) => Kategorie::Kabel,
            Polozka::Trafo(_) => Kategorie::Trafo,
            Polozka::Tlumivka(_) => Kategorie::Tlumivka,
            Polozka::Spinac(_) => Kategorie::Spinac,
            Polozka::Ochrana(_) => Kategorie::Ochrana,
            Polozka::Zdroj(_) => Kategorie::Zdroj,
            Polozka::Kompenzace(_) => Kategorie::Kompenzace,
            Polozka::Vlastni(_) => Kategorie::Vlastni,
        }
    }
}

fn zapis(dir: &Path, s: &Soubor) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let t = ron::ser::to_string_pretty(s, ron::ser::PrettyConfig::default()).map_err(|e| e.to_string())?;
    std::fs::write(cesta(dir), t).map_err(|e| format!("{}: {e}", cesta(dir).display()))
}

/// Odebere položku; vrátí její původní index.
fn odeber(s: &mut Soubor, k: Kategorie, nazev: &str) -> Option<usize> {
    fn rm<T>(v: &mut Vec<T>, f: impl Fn(&T) -> bool) -> Option<usize> {
        let i = v.iter().position(f)?;
        v.remove(i);
        Some(i)
    }
    match k {
        Kategorie::Kabel => rm(&mut s.kabely, |x| x.nazev == nazev),
        Kategorie::Trafo => rm(&mut s.trafa, |x| x.nazev == nazev),
        Kategorie::Tlumivka => rm(&mut s.tlumivky, |x| x.nazev == nazev),
        Kategorie::Spinac => rm(&mut s.spinace, |x| x.nazev == nazev),
        Kategorie::Ochrana => rm(&mut s.ochrany.polozky, |x| x.nazev == nazev),
        Kategorie::Zdroj => rm(&mut s.zdroje, |x| x.nazev == nazev),
        Kategorie::Kompenzace => rm(&mut s.kompenzace, |x| x.nazev == nazev),
        Kategorie::Vlastni => rm(&mut s.vlastni, |x| x.name == nazev),
    }
}

fn vloz(s: &mut Soubor, p: Polozka, idx: Option<usize>) {
    fn ins<T>(v: &mut Vec<T>, x: T, idx: Option<usize>) {
        match idx {
            Some(i) if i <= v.len() => v.insert(i, x),
            _ => v.push(x),
        }
    }
    match p {
        Polozka::Kabel(x) => ins(&mut s.kabely, x, idx),
        Polozka::Trafo(x) => ins(&mut s.trafa, x, idx),
        Polozka::Tlumivka(x) => ins(&mut s.tlumivky, x, idx),
        Polozka::Spinac(x) => ins(&mut s.spinace, x, idx),
        Polozka::Ochrana(x) => ins(&mut s.ochrany.polozky, x, idx),
        Polozka::Zdroj(x) => ins(&mut s.zdroje, x, idx),
        Polozka::Kompenzace(x) => ins(&mut s.kompenzace, x, idx),
        Polozka::Vlastni(x) => ins(&mut s.vlastni, x, idx),
    }
}

/// Všechny položky souboru (všech kategorií).
pub fn vypis(dir: &Path) -> Result<Vec<Radek>, String> {
    let s = nacti(dir)?;
    let mut v = Vec::new();
    let mut p = |kategorie, nazev: &str, vyrobce: &str, podkategorie: &str| {
        v.push(Radek { kategorie, nazev: nazev.into(), vyrobce: vyrobce.into(), podkategorie: podkategorie.into() })
    };
    for x in &s.kabely { p(Kategorie::Kabel, &x.nazev, &x.vyrobce, ""); }
    for x in &s.trafa { p(Kategorie::Trafo, &x.nazev, &x.vyrobce, ""); }
    for x in &s.tlumivky { p(Kategorie::Tlumivka, &x.nazev, &x.vyrobce, ""); }
    for x in &s.spinace { p(Kategorie::Spinac, &x.nazev, &x.vyrobce, ""); }
    for x in &s.ochrany.polozky { p(Kategorie::Ochrana, &x.nazev, &x.vyrobce, ""); }
    for x in &s.zdroje { p(Kategorie::Zdroj, &x.nazev, &x.vyrobce, ""); }
    for x in &s.kompenzace { p(Kategorie::Kompenzace, &x.nazev, &x.vyrobce, ""); }
    for x in &s.vlastni { p(Kategorie::Vlastni, &x.name, "", &x.kategorie); }
    Ok(v)
}

/// Nahradí položku `(kategorie, puvodni)` novou (na stejné pozici, pokud zůstává kategorie).
pub fn prepis(dir: &Path, kategorie: Kategorie, puvodni: &str, nova: Polozka) -> Result<(), String> {
    let mut s = nacti(dir)?;
    let idx = odeber(&mut s, kategorie, puvodni).ok_or_else(|| format!("Položka „{puvodni}“ v souboru není."))?;
    let stejna = nova.kategorie() == kategorie;
    vloz(&mut s, nova, if stejna { Some(idx) } else { None });
    zapis(dir, &s)
}

/// Smaže položku ze souboru.
pub fn smaz(dir: &Path, kategorie: Kategorie, nazev: &str) -> Result<(), String> {
    let mut s = nacti(dir)?;
    odeber(&mut s, kategorie, nazev).ok_or_else(|| format!("Položka „{nazev}“ v souboru není."))?;
    zapis(dir, &s)
}

/// Číslo do textu bez šumu z převodu jednotek.
fn txt(v: f64) -> String {
    format!("{}", (v * 1e9).round() / 1e9)
}

/// Načte položku do formuláře k úpravě.
pub fn do_formulare(dir: &Path, kategorie: Kategorie, nazev: &str) -> Result<Formular, String> {
    let s = nacti(dir)?;
    let mut f = Formular { kategorie, nazev: nazev.into(), uprava: Some((kategorie, nazev.into())), ..Default::default() };
    let nenalezeno = || format!("Položka „{nazev}“ v souboru není.");
    match kategorie {
        Kategorie::Kabel => {
            let x = s.kabely.iter().find(|x| x.nazev == nazev).ok_or_else(nenalezeno)?;
            f.vyrobce = x.vyrobce.clone();
            f.skupina = x.skupina.clone();
            (f.r, f.x, f.b, f.iz, f.un) = (txt(x.r), txt(x.x), txt(x.b), txt(x.iz), txt(x.un_kv));
            (f.n, f.pe) = (x.n, x.pe);
        }
        Kategorie::Trafo => {
            let x = s.trafa.iter().find(|x| x.nazev == nazev).ok_or_else(nenalezeno)?;
            f.vyrobce = x.vyrobce.clone();
            let p = &x.params;
            (f.s_mva, f.u_vn, f.u_nn, f.uk, f.pk) =
                (txt(p.s_mva), txt(p.u_hv_kv), txt(p.u_lv_kv), txt(p.uk_pct), txt(p.pk_kw));
            f.skupina_spojeni = p.vector_group;
        }
        Kategorie::Tlumivka => {
            let x = s.tlumivky.iter().find(|x| x.nazev == nazev).ok_or_else(nenalezeno)?;
            f.vyrobce = x.vyrobce.clone();
            (f.r, f.x, f.in_a, f.un) = (txt(x.params.r_ohm), txt(x.params.x_ohm), txt(x.params.in_a), txt(x.params.un_kv));
        }
        Kategorie::Spinac => {
            let x = s.spinace.iter().find(|x| x.nazev == nazev).ok_or_else(nenalezeno)?;
            f.vyrobce = x.vyrobce.clone();
            let p = &x.params;
            f.druh_spinace = p.kind;
            (f.un, f.in_a, f.icw, f.icn) = (txt(p.un_kv), txt(p.in_a), txt(p.icw_ka), txt(p.icn_ka));
        }
        Kategorie::Ochrana => {
            let x = s.ochrany.polozky.iter().find(|x| x.nazev == nazev).ok_or_else(nenalezeno)?;
            f.vyrobce = x.vyrobce.clone();
            f.druh_ochrany = DruhOchrany::ALL.iter().copied().find(|d| d.kind() == x.kind).unwrap_or(DruhOchrany::McbC);
            (f.in_a, f.icn) = (txt(x.in_a), txt(x.icn_ka));
            f.rcd_ma = x.rcd_ma.map(txt).unwrap_or_default();
        }
        Kategorie::Zdroj => {
            let x = s.zdroje.iter().find(|x| x.nazev == nazev).ok_or_else(nenalezeno)?;
            f.vyrobce = x.vyrobce.clone();
            f.druh_zdroje = x.druh.clone();
            (f.p_kw, f.s_kva, f.un) = (txt(x.p_mw * 1000.0), txt(x.s_mva * 1000.0), txt(x.un_kv));
            f.faze = x.faze;
        }
        Kategorie::Kompenzace => {
            let x = s.kompenzace.iter().find(|x| x.nazev == nazev).ok_or_else(nenalezeno)?;
            f.vyrobce = x.vyrobce.clone();
            f.druh_komp = x.druh.clone();
            f.q_kvar = txt(x.q_mvar.abs() * 1000.0);
            f.un = txt(x.un_kv);
        }
        Kategorie::Vlastni => {
            let x = s.vlastni.iter().find(|x| x.name == nazev).ok_or_else(nenalezeno)?;
            f.kat_nazev = x.kategorie.clone();
            f.chovani = x.chovani;
            let h = &x.hodnoty;
            (f.r, f.x, f.in_a, f.un, f.p_kw, f.q_kvar) =
                (txt(h.r_ohm), txt(h.x_ohm), txt(h.in_a), txt(h.un_kv), txt(h.p_kw), txt(h.q_kvar));
            match &x.znacka {
                Some(z) if *z != univerzalni_znacka(&x.kategorie) => {
                    f.volba_znacky = VolbaZnacky::Vlastni;
                    f.tvar = z.tvar;
                    f.text_znacky = z.text.clone();
                }
                _ => f.volba_znacky = VolbaZnacky::Univerzalni,
            }
        }
    }
    Ok(f)
}

/// Uloží formulář: u úpravy přepíše původní položku, jinak přidá novou; přenačte knihovny.
pub fn uloz_formular(f: &Formular) -> Result<(), String> {
    let p = f.sestav().map_err(|e| e.join(" "))?;
    let dir = crate::library::user_dir().ok_or("Nelze zjistit domovskou složku (HOME)")?;
    match &f.uprava {
        Some((k, n)) => prepis(&dir, *k, n, p)?,
        None => pridej(&dir, p)?,
    }
    reload_all();
    Ok(())
}

/// Smaže položku z uživatelské složky a přenačte knihovny.
pub fn smaz_a_prenacti(kategorie: Kategorie, nazev: &str) -> Result<(), String> {
    let dir = crate::library::user_dir().ok_or("Nelze zjistit domovskou složku (HOME)")?;
    smaz(&dir, kategorie, nazev)?;
    reload_all();
    Ok(())
}

/// Položky uživatelské složky (prázdné při chybě).
pub fn vypis_uzivatele() -> Vec<Radek> {
    crate::library::user_dir().and_then(|d| vypis(&d).ok()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ems-vlastni-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn f(k: Kategorie) -> Formular {
        let mut f = Formular { kategorie: k, nazev: format!("Test {k:?} XYZ"), ..Default::default() };
        f.vyrobce = "Acme".into();
        f.r = "0,5".into();
        f.x = "0.1".into();
        f.iz = "100".into();
        f.un = "0,4".into();
        f.s_mva = "1".into();
        f.u_vn = "22".into();
        f.u_nn = "0,4".into();
        f.uk = "6".into();
        f.pk = "10".into();
        f.in_a = "63".into();
        f.icn = "10".into();
        f.p_kw = "10".into();
        f.s_kva = "12".into();
        f.q_kvar = "50".into();
        f.kat_nazev = "Měnič".into();
        f
    }

    #[test]
    fn roundtrip_vsech_kategorii_existujicimi_parsery() {
        let dir = tmp("rt");
        let mut ocekavano = Vec::new();
        for k in Kategorie::ALL {
            let mut fm = f(k);
            if k == Kategorie::Ochrana {
                fm.druh_ochrany = DruhOchrany::McbB;
                fm.rcd_ma = "30".into();
            }
            let p = fm.sestav().unwrap_or_else(|e| panic!("{k:?}: {e:?}"));
            pridej(&dir, p).unwrap();
            ocekavano.push(fm.nazev.clone());
        }
        // vlastní kategorie – zátěž a zdroj
        for ch in [Chovani::Zatez, Chovani::Zdroj] {
            let mut fm = f(Kategorie::Vlastni);
            fm.chovani = ch;
            fm.nazev = format!("Vl {ch:?}");
            fm.volba_znacky = VolbaZnacky::Vlastni;
            fm.tvar = TvarZnacky::Kruh;
            fm.text_znacky = "AB".into();
            pridej(&dir, fm.sestav().unwrap()).unwrap();
        }
        let text = std::fs::read_to_string(cesta(&dir)).unwrap();

        // vlastní parser
        let s = nacti(&dir).unwrap();
        assert_eq!((s.kabely.len(), s.trafa.len(), s.tlumivky.len(), s.spinace.len()), (1, 1, 1, 1));
        assert_eq!((s.ochrany.polozky.len(), s.zdroje.len(), s.kompenzace.len(), s.vlastni.len()), (1, 1, 1, 3));

        // parsery knihoven
        let (cables, trafos, warn) = crate::library::test_parse(&text);
        assert!(warn.is_empty(), "{warn:?}");
        assert_eq!((cables, trafos), (1, 1));

        let (nt, ns, w) = crate::prvky_lib::test_parse(&text);
        assert!(w.is_empty(), "{w:?}");
        assert_eq!((nt, ns), (1, 1));

        let (no, w) = crate::ochrany_lib::test_parse(&text);
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(no, 1);

        let (nz, nk, w) = crate::zdroje_lib::test_parse(&text);
        assert!(w.is_empty(), "{w:?}");
        assert_eq!((nz, nk), (1, 1));
        let _ = ocekavano;
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn kompenzace_znamenko() {
        let mut fm = f(Kategorie::Kompenzace);
        fm.nazev = "K1 xx".into();
        let Polozka::Kompenzace(k) = fm.sestav().unwrap() else { panic!() };
        assert!((k.q_mvar + 0.05).abs() < 1e-12, "{}", k.q_mvar);
        fm.druh_komp = "Kompenzační tlumivka (paralelní)".into();
        fm.nazev = "K2 xx".into();
        let Polozka::Kompenzace(k) = fm.sestav().unwrap() else { panic!() };
        assert!(k.q_mvar > 0.0);
    }

    #[test]
    fn validace() {
        let mut fm = f(Kategorie::Kabel);
        fm.nazev = "  ".into();
        assert!(fm.chyby().iter().any(|c| c.contains("Název")));
        fm.nazev = "CYKY 5×6".into(); // vestavěný
        assert!(fm.chyby().iter().any(|c| c.contains("existuje")), "{:?}", fm.chyby());
        fm.nazev = "Nový kabel QQ".into();
        fm.r = "-1".into();
        fm.iz = "abc".into();
        let c = fm.chyby();
        assert!(c.iter().any(|c| c.contains("R musí být kladné")));
        assert!(c.iter().any(|c| c.contains("Iz: zadejte číslo")));
        fm.r = "0".into();
        assert!(!fm.chyby().is_empty());
        fm.r = "1".into();
        fm.iz = "50".into();
        assert!(fm.chyby().is_empty(), "{:?}", fm.chyby());
        // vlastní: text značky
        let mut v = f(Kategorie::Vlastni);
        v.volba_znacky = VolbaZnacky::Vlastni;
        v.text_znacky = "ABCDE".into();
        assert!(v.chyby().iter().any(|c| c.contains("4 znaky")));
        v.text_znacky = "".into();
        assert!(!v.chyby().is_empty());
        v.volba_znacky = VolbaZnacky::Univerzalni;
        assert!(v.chyby().is_empty(), "{:?}", v.chyby());
        assert_eq!(v.znacka().text, "Měni");
        // zdroj S < P
        let mut z = f(Kategorie::Zdroj);
        z.s_kva = "5".into();
        assert!(z.chyby().iter().any(|c| c.contains("S nesmí")));
        assert_eq!(parse_cislo("1,5"), Some(1.5));
    }

    #[test]
    fn sprava_vypis_prepis_smaz() {
        let dir = tmp("sprava");
        for k in Kategorie::ALL {
            pridej(&dir, f(k).sestav().unwrap()).unwrap();
        }
        let v = vypis(&dir).unwrap();
        assert_eq!(v.len(), 8);
        // úprava: načtení do formuláře, změna hodnoty i názvu
        let mut fm = do_formulare(&dir, Kategorie::Kabel, "Test Kabel XYZ").unwrap();
        assert_eq!(fm.r, "0.5");
        fm.nazev = "Přejmenovaný kabel QQ".into();
        fm.r = "0,7".into();
        let p = fm.sestav().unwrap_or_else(|e| panic!("{e:?}"));
        prepis(&dir, Kategorie::Kabel, "Test Kabel XYZ", p).unwrap();
        let s = nacti(&dir).unwrap();
        assert_eq!(s.kabely.len(), 1);
        assert_eq!(s.kabely[0].nazev, "Přejmenovaný kabel QQ");
        assert!((s.kabely[0].r - 0.7).abs() < 1e-12);
        // zpětné načtení všech kategorií a opětovné sestavení
        for r in vypis(&dir).unwrap() {
            let fm = do_formulare(&dir, r.kategorie, &r.nazev).unwrap();
            assert!(matches!(fm.sestav(), Ok(_)), "{:?}: {:?}", r.kategorie, fm.chyby());
        }
        // smazání
        smaz(&dir, Kategorie::Trafo, "Test Trafo XYZ").unwrap();
        smaz(&dir, Kategorie::Vlastni, "Test Vlastni XYZ").unwrap();
        assert_eq!(vypis(&dir).unwrap().len(), 6);
        assert!(smaz(&dir, Kategorie::Trafo, "Test Trafo XYZ").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn aktivni_filtr_ma_q_nula() {
        let mut fm = f(Kategorie::Kompenzace);
        fm.nazev = "AF xx".into();
        fm.druh_komp = AKTIVNI_FILTR.into();
        fm.q_kvar = String::new();
        let Polozka::Kompenzace(k) = fm.sestav().unwrap_or_else(|e| panic!("{e:?}")) else { panic!() };
        assert_eq!(k.q_mvar, 0.0);
        let dir = tmp("af");
        pridej(&dir, Polozka::Kompenzace(k)).unwrap();
        let (_, nk, w) = crate::zdroje_lib::test_parse(&std::fs::read_to_string(cesta(&dir)).unwrap());
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(nk, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn vychozi_vyrobce() {
        let mut fm = f(Kategorie::Kabel);
        fm.vyrobce = " ".into();
        let Polozka::Kabel(k) = fm.sestav().unwrap() else { panic!() };
        assert_eq!(k.vyrobce, "Vlastní");
        assert_eq!(k.zdroj, "zadáno uživatelem");
        assert!(!k.overeno);
    }
}
