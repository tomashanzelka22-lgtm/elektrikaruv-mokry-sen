//! Model sítě: uzly, větve, zátěže, zdroje.
//!
//! Jednotky ven = SI (kV, MW, Ω/km, µS/km). Uvnitř solveru = per-unit.
//! Model nese data pro symetrický výpočet (sousledná složka) i fázový (abc + N).

use num_complex::Complex64 as C64;
use serde::{Deserialize, Serialize};

pub mod earthing;
pub mod edit;
pub mod library;
pub mod motory_lib;
pub mod ochrany_lib;
pub mod prvky_lib;
pub mod vlastni;
pub mod zdroje_lib;
pub use earthing::{EarthingParams, EarthingSystem};
pub use edit::EditError;

pub type BusId = usize;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Network {
    pub name: String,
    /// Základní výkon pro per-unit [MVA].
    pub base_mva: f64,
    pub f_hz: f64,
    pub buses: Vec<Bus>,
    pub branches: Vec<Branch>,
    #[serde(default)]
    pub loads: Vec<Load>,
    #[serde(default)]
    pub gens: Vec<Gen>,
    /// Asynchronní motory (běžící = 3f zátěž; viz `all_loads`).
    #[serde(default)]
    pub motory: Vec<Motor>,
    /// Podklad z DXF (jen kreslí se pod schématem; entity se načítají ze souboru).
    #[serde(default)]
    pub podklad: Option<PodkladNastaveni>,
}

/// Nastavení podkladu DXF uložené s projektem.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PodkladNastaveni {
    pub cesta: String,
    /// Měřítko: mm výkresu -> svět editoru.
    pub meritko: f32,
    pub posun: [f32; 2],
    pub viditelny: bool,
    pub pruhlednost: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Bus {
    pub name: String,
    /// Podlist (rozvaděč), na kterém se uzel kreslí; prázdné = hlavní. Jen zobrazení.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub list: String,
    /// Jmenovité napětí uzlu (sdružené) [kV].
    pub v_nom_kv: f64,
    pub kind: BusKind,
    /// Pozice v editoru.
    #[serde(default)]
    pub pos: [f32; 2],
    /// Uzemnění středního vodiče N tohoto uzlu [Ω]. None = neuzemněno.
    #[serde(default)]
    pub earth_ohm: Option<f64>,
    /// Rozdělení PEN: v tomto uzlu je N spojeno s PE (TN-S za ním).
    #[serde(default)]
    pub bond_n_pe: bool,
    /// Zkratový výkon napájecí sítě S''k [MVA] (jen bilanční uzel). None = tvrdá síť.
    #[serde(default)]
    pub sk_mva: Option<f64>,
    /// Poměr R/X napájecí sítě. Výchozí 0,1.
    #[serde(default)]
    pub rx: Option<f64>,
    /// Typ sítě NN ostrova, jehož je tento uzel zdrojem (NN strana trafa).
    #[serde(default)]
    pub earthing: Option<EarthingSystem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum BusKind {
    /// Bilanční uzel (napájecí síť). Drží napětí i úhel.
    Slack { v_pu: f64, angle_deg: f64 },
    /// Zátěžový uzel.
    Pq,
    /// Zdroj s regulací napětí.
    Pv { v_pu: f64 },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Branch {
    pub name: String,
    pub from: BusId,
    pub to: BusId,
    pub kind: BranchKind,
    /// Jistič na začátku větve.
    #[serde(default)]
    pub protection: Option<Protection>,
    /// Kterým koncem přípojnice větev začíná (jen rozvržení; None = střed).
    #[serde(default)]
    pub from_port: Option<Port>,
    /// Kterým koncem přípojnice větev končí (jen rozvržení; None = střed).
    #[serde(default)]
    pub to_port: Option<Port>,
    /// Vlastní značka ve schématu (vlastní součástka z knihovny).
    #[serde(default)]
    pub znacka: Option<Znacka>,
}

/// Tvar vlastní značky.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TvarZnacky {
    Obdelnik,
    Kruh,
    Kosoctverec,
    Trojuhelnik,
}

impl TvarZnacky {
    pub const ALL: [TvarZnacky; 4] = [TvarZnacky::Obdelnik, TvarZnacky::Kruh, TvarZnacky::Kosoctverec, TvarZnacky::Trojuhelnik];
    pub fn label(self) -> &'static str {
        match self {
            TvarZnacky::Obdelnik => "Obdélník",
            TvarZnacky::Kruh => "Kruh",
            TvarZnacky::Kosoctverec => "Kosočtverec",
            TvarZnacky::Trojuhelnik => "Trojúhelník",
        }
    }
}

/// Vlastní značka: tvar + krátký text uvnitř.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Znacka {
    pub tvar: TvarZnacky,
    pub text: String,
}

/// Konec přípojnice (port), ke kterému je větev připojena.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Port {
    Left,
    Right,
}

/// Vypínací charakteristika jističe (ČSN EN 60898).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum McbCurve {
    B,
    C,
    D,
}

impl McbCurve {
    pub const ALL: [McbCurve; 3] = [McbCurve::B, McbCurve::C, McbCurve::D];
    /// Násobek In, při kterém spolehlivě vypne zkratová spoušť (horní mez pásma).
    pub fn ia_mult(self) -> f64 {
        match self {
            McbCurve::B => 5.0,
            McbCurve::C => 10.0,
            McbCurve::D => 20.0,
        }
    }
}

/// Druh ochranného prvku.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum ProtKind {
    /// Jistič B/C/D.
    Mcb(McbCurve),
    /// Pojistka gG.
    FuseGg,
}

/// gG pojistky: (In [A], Ia pro 5 s [A], Ia pro 0,4 s [A]).
///
/// POUZE ORIENTAČNÍ hodnoty odvozené z tabulek Zs podle BS 7671. Před reálným
/// použitím je nutné ověřit podle časově-proudových charakteristik výrobce (OEZ apod.).
pub const GG_TABLE: [(f64, f64, f64); 17] = [
    (6.0, 17.0, 28.0),
    (10.0, 28.0, 47.0),
    (16.0, 47.0, 90.0),
    (20.0, 66.0, 130.0),
    (25.0, 86.0, 169.0),
    (32.0, 119.0, 220.0),
    (40.0, 162.0, 310.0),
    (50.0, 210.0, 460.0),
    (63.0, 266.0, 550.0),
    (80.0, 383.0, 820.0),
    (100.0, 520.0, 1050.0),
    (125.0, 662.0, 1400.0),
    (160.0, 874.0, 1700.0),
    (200.0, 1150.0, 2200.0),
    (250.0, 1550.0, 2900.0),
    (315.0, 2100.0, 3800.0),
    (400.0, 2800.0, 5100.0),
];

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Protection {
    pub kind: ProtKind,
    /// Jmenovitý proud [A].
    pub in_a: f64,
    /// Jmenovitá zkratová vypínací schopnost [kA].
    #[serde(default = "default_icn")]
    pub icn_ka: f64,
    /// Proudový chránič (RCD) se jmenovitým reziduálním proudem IΔn [mA]. None = bez RCD.
    #[serde(default)]
    pub rcd_ma: Option<f64>,
}

impl Protection {
    /// Konstruktor pojistky gG (Icn 50 kA).
    pub fn fuse_gg(in_a: f64) -> Self {
        Self { kind: ProtKind::FuseGg, in_a, icn_ka: 50.0, rcd_ma: None }
    }

    /// Proud zaručeného vypnutí Ia [A] pro požadovaný čas.
    /// Jistič: magnetická spoušť (< 0,1 s) bez ohledu na čas.
    /// gG: log–log interpolace tabulky podle In, sloupec 0,4 s pro t ≤ 0,4 s, jinak 5 s.
    pub fn ia_a(&self, t_max_s: f64) -> f64 {
        match self.kind {
            ProtKind::Mcb(c) => c.ia_mult() * self.in_a,
            ProtKind::FuseGg => {
                let col = |r: &(f64, f64, f64)| if t_max_s <= 0.4 { r.2 } else { r.1 };
                let first = GG_TABLE[0];
                let last = GG_TABLE[GG_TABLE.len() - 1];
                // Mimo rozsah: nejbližší řádek, úměrně k In.
                if self.in_a <= first.0 {
                    return col(&first) * self.in_a / first.0;
                }
                if self.in_a >= last.0 {
                    return col(&last) * self.in_a / last.0;
                }
                let k = GG_TABLE.windows(2).position(|w| self.in_a <= w[1].0).unwrap();
                let (lo, hi) = (GG_TABLE[k], GG_TABLE[k + 1]);
                let t = (self.in_a / lo.0).ln() / (hi.0 / lo.0).ln();
                (col(&lo).ln() + t * (col(&hi) / col(&lo)).ln()).exp()
            }
        }
    }

    /// Požadovaný čas odpojení [s]: koncový obvod TN, U0 = 230 V (ČSN 33 2000-4-41 tab. 41.1).
    pub fn required_t_s(&self) -> f64 {
        if self.in_a <= 32.0 {
            0.4
        } else {
            5.0
        }
    }

    /// Konvenční vybavovací proud I2 / In (ČSN 33 2000-4-43).
    pub fn i2_factor(&self) -> f64 {
        match self.kind {
            ProtKind::Mcb(_) => 1.45,
            ProtKind::FuseGg => {
                if self.in_a >= 16.0 {
                    1.6
                } else if self.in_a > 4.0 {
                    1.9
                } else {
                    2.1
                }
            }
        }
    }

    /// Popisek: "B16", "C50", "gG 63".
    pub fn label(&self) -> String {
        match self.kind {
            ProtKind::Mcb(c) => format!("{c:?}{}", self.in_a),
            ProtKind::FuseGg => format!("gG {}", self.in_a),
        }
    }
}

fn default_icn() -> f64 {
    10.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum BranchKind {
    /// Vedení nebo kabel s rozloženými parametry.
    Line(LineParams),
    /// Dvouvinuťové trafo. `from` = VN strana, `to` = NN strana.
    Transformer(TrafoParams),
    /// Sériová tlumivka (omezovač zkratových proudů). Jen sériová impedance R + jX.
    Reactor(ReactorParams),
    /// Spínací prvek (odpojovač, vypínač, stykač...). Zapnutý = téměř nulová impedance,
    /// vypnutý = větev ve výpočtu neexistuje.
    Switch(SwitchParams),
}

/// Impedance zapnutého spínače [p.u.].
pub const SWITCH_ON_PU: f64 = 1e-6;

/// Sériová tlumivka. R a X jsou sousledné složky na fázi (netočivá = sousledná).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReactorParams {
    /// Činný odpor [Ω].
    pub r_ohm: f64,
    /// Reaktance [Ω].
    pub x_ohm: f64,
    /// Jmenovitý proud [A].
    pub in_a: f64,
    /// Jmenovité napětí [kV].
    pub un_kv: f64,
}

/// Druh spínacího prvku.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SwitchKind {
    /// Odpojovač (bez schopnosti vypínat proud).
    Disconnector,
    /// Odpínač (vypíná provozní proud).
    #[default]
    LoadBreak,
    /// Vypínač VN (vypíná i zkratový proud).
    CircuitBreaker,
    /// Stykač.
    Contactor,
    /// Odpínač NN.
    LvSwitch,
}

impl SwitchKind {
    pub const ALL: [SwitchKind; 5] = [
        SwitchKind::Disconnector,
        SwitchKind::LoadBreak,
        SwitchKind::CircuitBreaker,
        SwitchKind::Contactor,
        SwitchKind::LvSwitch,
    ];
    pub fn label(self) -> &'static str {
        match self {
            SwitchKind::Disconnector => "Odpojovač",
            SwitchKind::LoadBreak => "Odpínač",
            SwitchKind::CircuitBreaker => "Vypínač VN",
            SwitchKind::Contactor => "Stykač",
            SwitchKind::LvSwitch => "Odpínač NN",
        }
    }
}

/// Spínací prvek.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SwitchParams {
    pub kind: SwitchKind,
    /// Jmenovité napětí [kV].
    pub un_kv: f64,
    /// Jmenovitý proud [A].
    pub in_a: f64,
    /// Jmenovitý krátkodobý výdržný proud Icw (1 s) [kA]. 0 = neuvedeno.
    pub icw_ka: f64,
    /// Jmenovitá zkratová vypínací schopnost [kA]. 0 = nevypíná zkrat.
    pub icn_ka: f64,
    /// Zapnuto (true) / vypnuto (false).
    pub closed: bool,
}

impl Default for SwitchParams {
    fn default() -> Self {
        Self { kind: SwitchKind::default(), un_kv: 0.0, in_a: 0.0, icw_ka: 0.0, icn_ka: 0.0, closed: true }
    }
}

impl Branch {
    /// Větev se ve výpočtech uplatní (vypnutý spínač ne).
    pub fn in_service(&self) -> bool {
        !matches!(&self.kind, BranchKind::Switch(s) if !s.closed)
    }
}

/// Parametry vedení. r/x/b = sousledná složka (na fázi).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LineParams {
    pub length_km: f64,
    pub r_ohm_km: f64,
    pub x_ohm_km: f64,
    /// Příčná susceptance [µS/km]. 0 = zanedbat.
    #[serde(default)]
    pub b_us_km: f64,
    /// Dovolený proud [A].
    #[serde(default)]
    pub i_max_a: Option<f64>,
    /// Netočivá složka (jen vedení bez N). Výchozí: R0 = 3·R1, X0 = 3·X1, B0 = B1.
    #[serde(default)]
    pub r0_ohm_km: Option<f64>,
    #[serde(default)]
    pub x0_ohm_km: Option<f64>,
    #[serde(default)]
    pub b0_us_km: Option<f64>,
    /// Střední vodič N (NN kabely). Pak je model 4×4: fáze z1, N zN.
    #[serde(default)]
    pub neutral: Option<NeutralParams>,
    /// Ochranný vodič PE (TN-S). Jako N: samostatný vodič bez vazeb.
    #[serde(default)]
    pub pe: Option<NeutralParams>,
    /// Venkovní vedení (jinak kabel). Jen pro značku ve schématu.
    #[serde(default)]
    pub overhead: bool,
    /// Průřez fázového vodiče [mm²] pro tepelnou kontrolu zkratu (None = neznámý).
    #[serde(default)]
    pub s_mm2: Option<f64>,
    /// Součinitel k [A·√s/mm²] podle materiálu a izolace (None = neznámý).
    #[serde(default)]
    pub k_zkrat: Option<f64>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct NeutralParams {
    pub r_ohm_km: f64,
    pub x_ohm_km: f64,
}

/// Skupina spojení trafa. Hvězda VN (YN) je uzemněna přímo,
/// hvězda NN (yn) je spojena s vodičem N přípojnice NN.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum VectorGroup {
    #[default]
    Dyn11,
    Dyn1,
    YNyn0,
    YNd11,
}

impl VectorGroup {
    pub const ALL: [VectorGroup; 4] = [VectorGroup::Dyn11, VectorGroup::Dyn1, VectorGroup::YNyn0, VectorGroup::YNd11];
    pub fn hv_delta(self) -> bool {
        matches!(self, VectorGroup::Dyn11 | VectorGroup::Dyn1)
    }
    pub fn lv_delta(self) -> bool {
        matches!(self, VectorGroup::YNd11)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrafoParams {
    pub s_mva: f64,
    pub u_hv_kv: f64,
    pub u_lv_kv: f64,
    /// Napětí nakrátko [%].
    pub uk_pct: f64,
    /// Ztráty nakrátko [kW].
    pub pk_kw: f64,
    #[serde(default)]
    pub vector_group: VectorGroup,
    /// Poloha odbočky (přepínač bez zatížení, na VN vinutí). 0 = jmenovitá.
    /// Kladná přidává závity na VN, tedy snižuje napětí NN.
    #[serde(default)]
    pub tap_pos: i32,
    /// Krok odbočky [%].
    #[serde(default = "default_tap_step")]
    pub tap_step_pct: f64,
}

fn default_tap_step() -> f64 {
    2.5
}

impl Default for TrafoParams {
    fn default() -> Self {
        Self {
            s_mva: 0.0,
            u_hv_kv: 0.0,
            u_lv_kv: 0.0,
            uk_pct: 0.0,
            pk_kw: 0.0,
            vector_group: Default::default(),
            tap_pos: 0,
            tap_step_pct: default_tap_step(),
        }
    }
}

impl TrafoParams {
    /// Násobek jmenovitého převodu VN/NN podle odbočky.
    pub fn tap_ratio(&self) -> f64 {
        1.0 + self.tap_pos as f64 * self.tap_step_pct / 100.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ph {
    A,
    B,
    C,
}

impl Ph {
    pub fn idx(self) -> usize {
        self as usize
    }
}

/// Jak je zátěž připojena. Výkon je vždy celkový.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LoadConn {
    /// 3f do hvězdy proti N (nebo zemi, když uzel N nemá).
    #[default]
    Wye,
    /// 3f do trojúhelníku.
    Delta,
    /// 1f fáze–N (230 V).
    Phase(Ph),
    /// 2f mezi dvěma fázemi (400 V), např. svářečka.
    LineLine(Ph, Ph),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Load {
    pub name: String,
    pub bus: BusId,
    pub p_mw: f64,
    pub q_mvar: f64,
    /// Fázový výpočet ho respektuje, symetrický bere zátěž jako 3f.
    #[serde(default)]
    pub conn: LoadConn,
    #[serde(default)]
    pub znacka: Option<Znacka>,
    /// Denní profil zatížení pro časovou simulaci.
    #[serde(default)]
    pub profil: Profil,
}

/// Způsob rozběhu asynchronního motoru.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub enum Rozbeh {
    /// Přímý rozběh (záběrný proud Ia).
    #[default]
    Primy,
    /// Přepínač Y/D: záběrný proud 1/3.
    HvezdaTrojuhelnik,
    /// Softstart: omezení záběrného proudu na násobek In.
    SoftStart(f64),
    /// Frekvenční měnič: záběrný proud 1·In.
    Menic,
}

fn default_cos_rozbeh() -> f64 {
    0.3
}

/// Asynchronní motor na přípojnici.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Motor {
    pub name: String,
    pub bus: BusId,
    /// Mechanický výkon na hřídeli [kW].
    pub p_kw: f64,
    pub un_kv: f64,
    pub cos_phi: f64,
    /// Účinnost (0–1).
    pub ucinnost: f64,
    /// Záběrný proud / jmenovitý proud.
    pub ia_in: f64,
    /// Účiník při rozběhu.
    #[serde(default = "default_cos_rozbeh")]
    pub cos_rozbeh: f64,
    #[serde(default)]
    pub rozbeh: Rozbeh,
    #[serde(default)]
    pub znacka: Option<Znacka>,
}

impl Motor {
    /// Příkon z sítě [kW].
    pub fn p_el_kw(&self) -> f64 {
        self.p_kw / self.ucinnost.max(1e-6)
    }

    /// Jmenovitý proud [A].
    pub fn in_a(&self) -> f64 {
        self.p_el_kw() * 1e3 / (3f64.sqrt() * self.un_kv * 1e3 * self.cos_phi.max(1e-6))
    }

    /// Běžící motor jako 3f zátěž (P = p_kw/η, Q z cos φ).
    pub fn as_load(&self) -> Load {
        let p_mw = self.p_el_kw() / 1e3;
        let c = self.cos_phi.clamp(1e-6, 1.0);
        Load {
            name: self.name.clone(),
            bus: self.bus,
            p_mw,
            q_mvar: p_mw * (1.0 - c * c).sqrt() / c,
            conn: LoadConn::Wye,
            znacka: None,
            // v simulaci dne běží motor po celý den
            profil: Profil::Konstantni,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Gen {
    pub name: String,
    pub bus: BusId,
    pub p_mw: f64,
    #[serde(default)]
    pub znacka: Option<Znacka>,
    /// Denní profil výroby pro časovou simulaci.
    #[serde(default)]
    pub profil: Profil,
}

/// Typ denního profilu. Tvary jsou typické, orientační (ne oficiální TDD);
/// hodnoty jsou násobky 0–1 jmenovitého výkonu po čtvrthodinách.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Profil {
    #[default]
    Konstantni,
    Domacnost,
    Kancelar,
    Prumysl1Smena,
    Prumysl3Smeny,
    Osvetleni,
    Fve,
    Vitr,
}

impl Profil {
    pub const VSE: [Profil; 8] = [
        Profil::Konstantni, Profil::Domacnost, Profil::Kancelar, Profil::Prumysl1Smena,
        Profil::Prumysl3Smeny, Profil::Osvetleni, Profil::Fve, Profil::Vitr,
    ];

    pub fn nazev(self) -> &'static str {
        match self {
            Profil::Konstantni => "Konstantní",
            Profil::Domacnost => "Domácnost",
            Profil::Kancelar => "Kancelář",
            Profil::Prumysl1Smena => "Průmysl 1 směna",
            Profil::Prumysl3Smeny => "Průmysl 3 směny",
            Profil::Osvetleni => "Osvětlení",
            Profil::Fve => "FVE",
            Profil::Vitr => "Vítr",
        }
    }

    /// Násobek 0–1 pro čtvrthodinu `k` (0..96).
    pub fn hodnota(self, k: usize) -> f64 {
        let h = (k % 96) as f64 / 4.0; // hodina dne
        match self {
            Profil::Konstantni => 1.0,
            Profil::Vitr => 0.35,
            Profil::Domacnost => {
                // noční základ, ranní a hlavně večerní špička
                0.25 + 0.3 * zvon(h, 7.5, 1.5) + 0.75 * zvon(h, 19.5, 2.2)
            }
            Profil::Kancelar => {
                if (7.0..17.0).contains(&h) { 0.9 } else if (6.0..7.0).contains(&h) || (17.0..19.0).contains(&h) { 0.4 } else { 0.1 }
            }
            Profil::Prumysl1Smena => {
                if (6.0..14.0).contains(&h) { 1.0 } else if (5.0..6.0).contains(&h) || (14.0..15.0).contains(&h) { 0.5 } else { 0.15 }
            }
            Profil::Prumysl3Smeny => 0.8 + 0.2 * zvon(h, 11.0, 5.0),
            Profil::Osvetleni => {
                if h < 6.0 || h >= 17.0 { 1.0 } else { 0.0 }
            }
            Profil::Fve => {
                if (6.0..=20.0).contains(&h) {
                    // vrchol kolem 13 h
                    let t = ((h - 6.0) / 14.0).powf(0.9) * std::f64::consts::PI;
                    t.sin().max(0.0)
                } else { 0.0 }
            }
        }
    }
}

fn zvon(x: f64, stred: f64, sigma: f64) -> f64 {
    (-((x - stred) / sigma).powi(2) / 2.0).exp()
}

/// Náhradní π článek v per-unit.
#[derive(Debug, Clone, Copy)]
pub struct PiPu {
    pub z: C64,
    /// Polovina příčné admitance (na každém konci).
    pub y_half: C64,
}

#[derive(Debug, thiserror::Error)]
pub enum ModelError {
    #[error("prvek '{0}' odkazuje na neexistující uzel")]
    BadBus(String),
    #[error("síť musí mít právě jeden bilanční uzel, má {0}")]
    SlackCount(usize),
    #[error("chyba parsování: {0}")]
    Parse(String),
}

impl Network {
    pub fn from_ron(s: &str) -> Result<Self, ModelError> {
        let net: Network = ron::from_str(s).map_err(|e| ModelError::Parse(e.to_string()))?;
        net.validate()?;
        Ok(net)
    }

    pub fn to_ron(&self) -> String {
        ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default()).unwrap_or_default()
    }

    pub fn validate(&self) -> Result<(), ModelError> {
        let n = self.buses.len();
        if let Some(m) = self.motory.iter().find(|m| m.bus >= n) {
            return Err(ModelError::BadBus(m.name.clone()));
        }
        if let Some(l) = self.loads.iter().find(|l| l.bus >= n) {
            return Err(ModelError::BadBus(l.name.clone()));
        }
        if let Some(g) = self.gens.iter().find(|g| g.bus >= n) {
            return Err(ModelError::BadBus(g.name.clone()));
        }
        for br in &self.branches {
            if br.from >= n || br.to >= n {
                return Err(ModelError::BadBus(br.name.clone()));
            }
        }
        let slacks = self.buses.iter().filter(|b| matches!(b.kind, BusKind::Slack { .. })).count();
        if slacks != 1 {
            return Err(ModelError::SlackCount(slacks));
        }
        Ok(())
    }

    /// Zátěže včetně běžících motorů (motory jako 3f zátěže). Solvery sčítají tohle.
    pub fn all_loads(&self) -> Vec<Load> {
        let mut v = self.loads.clone();
        v.extend(self.motory.iter().map(Motor::as_load));
        v
    }

    /// Základní impedance uzlu [Ω].
    pub fn z_base(&self, bus: BusId) -> f64 {
        let kv = self.buses[bus].v_nom_kv;
        kv * kv / self.base_mva
    }

    /// Základní proud uzlu [A].
    pub fn i_base_a(&self, bus: BusId) -> f64 {
        self.base_mva * 1e3 / (3f64.sqrt() * self.buses[bus].v_nom_kv)
    }

    /// π článek větve v per-unit.
    pub fn pi_pu(&self, br: &Branch) -> PiPu {
        match &br.kind {
            BranchKind::Line(p) => {
                let (z, y) = line_exact_pi(p);
                let zb = self.z_base(br.from);
                PiPu { z: z / zb, y_half: y * zb }
            }
            BranchKind::Transformer(t) => {
                let scale = self.base_mva / t.s_mva;
                let z_abs = t.uk_pct / 100.0;
                let r = (t.pk_kw / 1000.0) / t.s_mva;
                let x = (z_abs * z_abs - r * r).max(0.0).sqrt();
                PiPu { z: C64::new(r, x) * scale, y_half: C64::new(0.0, 0.0) }
            }
            BranchKind::Reactor(p) => {
                let zb = self.z_base(br.from);
                PiPu { z: C64::new(p.r_ohm, p.x_ohm) / zb, y_half: C64::new(0.0, 0.0) }
            }
            // Vypnutý spínač volající kód vynechává (`Branch::in_service`); zde jen obrovská impedance.
            BranchKind::Switch(s) => {
                let z = if s.closed { SWITCH_ON_PU } else { 1e12 };
                PiPu { z: C64::new(z, 0.0), y_half: C64::new(0.0, 0.0) }
            }
        }
    }
}

/// Přesný π článek vedení [Ω, S]. Platí pro libovolnou délku.
///
/// Z = Zc · sinh(γl), Y/2 = tanh(γl/2) / Zc
pub fn line_exact_pi(p: &LineParams) -> (C64, C64) {
    exact_pi(C64::new(p.r_ohm_km, p.x_ohm_km), C64::new(0.0, p.b_us_km * 1e-6), p.length_km)
}

/// Přesný π článek pro měrnou impedanci `z` [Ω/km], admitanci `y` [S/km] a délku `l` [km].
pub fn exact_pi(z: C64, y: C64, l: f64) -> (C64, C64) {
    if y.norm() < 1e-15 {
        return (z * l, C64::new(0.0, 0.0));
    }
    let gamma = (z * y).sqrt();
    let zc = (z / y).sqrt();
    let gl = gamma * l;
    (zc * gl.sinh(), (gl / 2.0).tanh() / zc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ron_roundtrip_reactor_and_switch() {
        let mut net = Network::from_ron(include_str!("../../../examples/ukazka.ron")).unwrap();
        let n = net.branches.len();
        let (a, b) = (net.branches[0].from, net.branches[0].to);
        net.branches.push(Branch {
            name: "TL".into(),
            from: a,
            to: b,
            kind: BranchKind::Reactor(ReactorParams { r_ohm: 0.05, x_ohm: 1.5, in_a: 630.0, un_kv: 22.0 }),
            protection: None,
            from_port: None,
            to_port: None, znacka: None,
        });
        net.branches.push(Branch {
            name: "Q1".into(),
            from: a,
            to: b,
            kind: BranchKind::Switch(SwitchParams { kind: SwitchKind::CircuitBreaker, un_kv: 24.0, in_a: 630.0, icw_ka: 25.0, icn_ka: 25.0, closed: false }),
            protection: None,
            from_port: None,
            to_port: None, znacka: None,
        });
        let back = Network::from_ron(&net.to_ron()).unwrap();
        assert_eq!(back.to_ron(), net.to_ron());
        assert!(matches!(&back.branches[n].kind, BranchKind::Reactor(p) if p.x_ohm == 1.5));
        assert!(matches!(&back.branches[n + 1].kind, BranchKind::Switch(s) if !s.closed && s.kind == SwitchKind::CircuitBreaker));
        assert!(back.branches[n].in_service() && !back.branches[n + 1].in_service());
    }

    #[test]
    fn old_files_still_load() {
        // Starý soubor bez nových druhů větví + částečně vyplněné parametry tlumivky.
        let net = Network::from_ron(include_str!("../../../examples/ukazka.ron")).unwrap();
        assert!(net.branches.iter().all(|b| b.in_service()));
        let s: SwitchParams = ron::from_str("(kind: Contactor)").unwrap();
        assert!(s.closed && s.kind == SwitchKind::Contactor);
        let r: ReactorParams = ron::from_str("(x_ohm: 2.0)").unwrap();
        assert_eq!(r.x_ohm, 2.0);
    }

    #[test]
    fn ron_roundtrip_keeps_ports() {
        let mut net = Network::from_ron(include_str!("../../../examples/ukazka.ron")).unwrap();
        assert!(net.branches.iter().all(|b| b.from_port.is_none()));
        net.branches[0].from_port = Some(Port::Left);
        net.branches[0].to_port = Some(Port::Right);
        let back = Network::from_ron(&net.to_ron()).unwrap();
        assert_eq!(back.branches[0].from_port, Some(Port::Left));
        assert_eq!(back.branches[0].to_port, Some(Port::Right));
    }

    #[test]
    fn ron_roundtrip_keeps_phase_data() {
        let net = Network::from_ron(include_str!("../../../examples/ukazka.ron")).unwrap();
        let back = Network::from_ron(&net.to_ron()).unwrap();
        assert_eq!(back.to_ron(), net.to_ron());
        assert!(back.loads.iter().any(|l| l.conn == LoadConn::LineLine(Ph::B, Ph::C)));
        assert!(back.buses[5].earth_ohm.is_some());
        assert!(back.buses[6].bond_n_pe);
        let pe_cables = back
            .branches
            .iter()
            .filter(|b| matches!(&b.kind, BranchKind::Line(p) if p.pe.is_some()))
            .count();
        assert_eq!(pe_cables, 2);
        assert!(back.branches.iter().any(|b| matches!(b.protection, Some(p) if p.kind == ProtKind::FuseGg)));
    }

    fn mcb(c: McbCurve, in_a: f64) -> Protection {
        Protection { kind: ProtKind::Mcb(c), in_a, icn_ka: 10.0, rcd_ma: None }
    }

    #[test]
    fn gg_table_lookup() {
        assert!((Protection::fuse_gg(16.0).ia_a(0.4) - 90.0).abs() < 1e-9);
        assert!((Protection::fuse_gg(50.0).ia_a(5.0) - 210.0).abs() < 1e-9);
        // Časy nad 0,4 s berou sloupec 5 s
        assert!((Protection::fuse_gg(16.0).ia_a(5.0) - 47.0).abs() < 1e-9);
        // Mimo rozsah: úměrně
        assert!((Protection::fuse_gg(800.0).ia_a(5.0) - 5600.0).abs() < 1e-6);
        assert!((Protection::fuse_gg(3.0).ia_a(5.0) - 8.5).abs() < 1e-9);
    }

    #[test]
    fn gg_interpolation_monotonic() {
        for t in [0.4, 5.0] {
            let mut prev = 0.0;
            let mut i = 6.0;
            while i <= 400.0 {
                let ia = Protection::fuse_gg(i).ia_a(t);
                assert!(ia > prev, "In {i}: {ia} <= {prev}");
                prev = ia;
                i += 1.0;
            }
        }
        let mid = Protection::fuse_gg(56.0).ia_a(5.0);
        assert!(mid > 210.0 && mid < 266.0);
    }

    #[test]
    fn mcb_ia_ignores_time() {
        assert_eq!(mcb(McbCurve::B, 16.0).ia_a(0.4), 80.0);
        assert_eq!(mcb(McbCurve::C, 50.0).ia_a(5.0), 500.0);
    }

    #[test]
    fn i2_factors_and_required_time() {
        assert_eq!(mcb(McbCurve::B, 16.0).i2_factor(), 1.45);
        assert_eq!(Protection::fuse_gg(63.0).i2_factor(), 1.6);
        assert_eq!(Protection::fuse_gg(16.0).i2_factor(), 1.6);
        assert_eq!(Protection::fuse_gg(10.0).i2_factor(), 1.9);
        assert_eq!(Protection::fuse_gg(4.0).i2_factor(), 2.1);
        assert_eq!(mcb(McbCurve::C, 32.0).required_t_s(), 0.4);
        assert_eq!(mcb(McbCurve::C, 50.0).required_t_s(), 5.0);
        assert_eq!(Protection::fuse_gg(63.0).required_t_s(), 5.0);
    }

    #[test]
    fn protection_labels() {
        assert_eq!(mcb(McbCurve::B, 16.0).label(), "B16");
        assert_eq!(mcb(McbCurve::C, 50.0).label(), "C50");
        assert_eq!(Protection::fuse_gg(63.0).label(), "gG 63");
    }

    #[test]
    fn short_line_pi_equals_nominal() {
        let p = LineParams { length_km: 1.0, r_ohm_km: 0.1, x_ohm_km: 0.3, b_us_km: 3.0, ..Default::default() };
        let (z, yh) = line_exact_pi(&p);
        assert!((z - C64::new(0.1, 0.3)).norm() < 1e-6);
        assert!((yh - C64::new(0.0, 1.5e-6)).norm() < 1e-9);
    }

    #[test]
    fn znacka_roundtrip_a_stare_soubory() {
        let mut net = Network::from_ron(include_str!("../../../examples/ukazka.ron")).unwrap();
        assert!(net.loads.iter().all(|l| l.znacka.is_none()) && net.gens.iter().all(|g| g.znacka.is_none()));
        assert!(net.branches.iter().all(|b| b.znacka.is_none()));
        let z = Znacka { tvar: TvarZnacky::Kosoctverec, text: "AB".into() };
        net.branches[0].znacka = Some(z.clone());
        net.loads.push(Load { name: "V".into(), bus: 1, znacka: Some(z.clone()), ..Default::default() });
        net.gens.push(Gen { name: "G".into(), bus: 1, p_mw: 0.1, znacka: Some(z.clone()), profil: Default::default() });
        let back = Network::from_ron(&net.to_ron()).unwrap();
        assert_eq!(back.branches[0].znacka, Some(z.clone()));
        assert_eq!(back.loads.last().unwrap().znacka, Some(z.clone()));
        assert_eq!(back.gens.last().unwrap().znacka, Some(z));
    }

    #[test]
    fn neexistujici_uzel_u_zateze_a_zdroje_neprojde() {
        let ok = Network::from_ron(include_str!("../../../examples/ukazka.ron")).unwrap();
        let mut net = ok.clone();
        net.loads[0].bus = 999;
        assert!(matches!(net.validate(), Err(ModelError::BadBus(_))));
        let mut net = ok.clone();
        net.gens.push(Gen { name: "g".into(), bus: 999, p_mw: 0.1, znacka: None, profil: Profil::Konstantni });
        assert!(matches!(net.validate(), Err(ModelError::BadBus(_))));
    }
}
