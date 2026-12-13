//! Zkraty podle ČSN EN 60909-0 ve fázovém modelu (abc + N).
//!
//! Metoda ekvivalentního zdroje: síť je pasivní (zátěže a zdroje vynechány; asynchronní
//! motory přispívají jen do maximálních proudů, generátory nemají impedanční data),
//! v místě zkratu působí napětí c·Un/√3. Napájecí síť = impedance ZQ = c·Un²/S''k.
//! Poruchu modelujeme vodivostí mezi uzly → funguje pro jakýkoli typ i zapojení.
//!
//! - Ik max: cmax, R vodičů při 20 °C, korekce trafa KT.
//! - Ik min: cmin, R vodičů při θe (výchozí 80 °C, PVC), bez KT.
//! - Zs (impedance smyčky): c = 1, 20 °C — to, co naměří revizák.
//!
//! K1 = porucha fáze L1 na PE (TN-S, je-li v uzlu aktivní PE), jinak na N/PEN (TN-C), jinak na zem.
//! Zpětná cesta proudu (PE → spojka N–PE → PEN → trafo) vyplyne z řešení sítě.

use crate::phase::{assemble, node, node_bases, Mods, N, NODES, PE, STRAY_PU, ZERO};
use crate::selektivita::{vypinaci_cas, vzdalenost_od_zdroje};
use crate::SolveError;
use ems_model::{BranchKind, BusKind, EarthingSystem, LineParams, Network, Protection};
use nalgebra::{DMatrix, DVector, Dyn, LU};
use num_complex::Complex64 as C64;

/// Vodivost zkratu [p.u.] (dokonalý zkrat).
const G_FAULT: f64 = 1e8;

#[derive(Debug, Clone, Copy)]
pub struct ScOptions {
    /// Konečná teplota vodičů pro Ik min [°C]. PVC: 70–80, XLPE: 90.
    pub theta_end_c: f64,
}

impl Default for ScOptions {
    fn default() -> Self {
        Self { theta_end_c: 80.0 }
    }
}

/// Napěťové součinitele (cmax, cmin) podle tab. 1 ČSN EN 60909-0; NN pro toleranci ±10 %.
/// https://www.digsilent.de/en/faq-reader-powerfactory/why-are-the-results-of-short-citcuit-calculation-depending-on-max-voltage-tolerance.html
pub fn c_factors(un_kv: f64) -> (f64, f64) {
    if un_kv <= 1.0 {
        (1.10, 0.90)
    } else {
        (1.10, 1.00)
    }
}

#[derive(Debug, Clone)]
pub struct ScBusResult {
    pub ik3_max_ka: f64,
    pub ik3_min_ka: f64,
    pub ik2_min_ka: f64,
    pub ik1_max_ka: f64,
    pub ik1_min_ka: f64,
    /// Nárazový proud ip = κ·√2·Ik3max [kA].
    pub ip_ka: f64,
    /// R/X v místě zkratu (sousledná složka).
    pub r_x: f64,
    /// Impedance poruchové smyčky L–PE / L–PEN [Ω], jen uzly s vodičem PE nebo N.
    pub zs_ohm: Option<f64>,
    /// Typ sítě NN ostrova (None = VN/VVN nebo neurčeno).
    pub earthing: Option<ems_model::EarthingSystem>,
    /// "L–PE", "L–PEN" nebo "L–E".
    pub k1_kind: &'static str,
}

#[derive(Debug, Clone)]
pub struct ProtectionCheck {
    pub branch: usize,
    /// Požadovaný čas odpojení [s] (ČSN 33 2000-4-41 tab. 41.1).
    pub t_req_s: f64,
    /// Proud zaručeného vypnutí Ia [A] pro čas `t_req_s`.
    pub ia_a: f64,
    /// Ik1 min na konci chráněné větve [A].
    pub ik1_min_a: f64,
    /// Samočinné odpojení: Ik1 min ≥ Ia (ČSN 33 2000-4-41).
    pub disconnects: bool,
    /// Vypínací schopnost: Icn ≥ Ik max na napájecím konci větve.
    pub icn_ok: bool,
    /// Ochrana před přetížením: I2 ≤ 1,45·Iz (ČSN 33 2000-4-43), I2 = k·In.
    pub in_le_iz: Option<bool>,
    /// Kontrola proudového chrániče: RA·IΔn ≤ 50 V (TT), None = bez RCD / nehodnoceno.
    pub rcd_ok: Option<bool>,
    /// Tepelná odolnost kabelu při zkratu I²t ≤ k²S², None = nehodnoceno (chybí data).
    pub thermal_ok: Option<bool>,
    /// Česká poznámka k soustavě (TT/IT, RCD), jinak prázdná.
    pub note: String,
}

impl ProtectionCheck {
    pub fn ok(&self) -> bool {
        self.disconnects
            && self.icn_ok
            && self.in_le_iz.unwrap_or(true)
            && self.rcd_ok.unwrap_or(true)
            && self.thermal_ok.unwrap_or(true)
    }
}

#[derive(Debug, Clone)]
pub struct ScResult {
    pub buses: Vec<ScBusResult>,
    pub checks: Vec<ProtectionCheck>,
}

/// I²t ≤ k²S² pro dané zkratové proudy [A], čas = horní mez vypínací charakteristiky.
/// Vrací (vyhovuje, popis prvního porušení); None = nehodnoceno.
// shortcut: hodnotí jen 0,1–5 s. Pod 0,1 s je nutná propuštěná energie I²t od výrobce (doplnit
// do Protection), nad 5 s adiabatický vzorec neplatí.
fn thermal_check(line: &LineParams, prot: &Protection, currents_a: &[f64]) -> Option<(bool, String)> {
    let limit = (line.k_zkrat? * line.s_mm2?).powi(2);
    let mut evaluated = false;
    for &i in currents_a {
        let Some((_, t)) = vypinaci_cas(prot, i) else { continue };
        if !(0.1..=5.0).contains(&t) {
            continue;
        }
        evaluated = true;
        if i * i * t > limit {
            let text = format!(
                "Zkratové oteplení kabelu: I²t = {:.0} A²s > k²S² = {limit:.0} A²s (I = {i:.0} A, t = {t:.2} s)",
                i * i * t
            );
            return Some((false, text));
        }
    }
    evaluated.then(|| (true, String::new()))
}

/// Faktorizovaná pasivní síť.
struct Passive {
    lu: LU<C64, Dyn, Dyn>,
    /// Globální uzel → index ve volných uzlech (None = uzemněn / mimo výpočet).
    pos: Vec<Option<usize>>,
    m: usize,
    /// Uzel nemá připojenou žádnou větev (např. za vypnutým spínačem): zkratový proud 0.
    isolated: Vec<bool>,
}

fn passive(net: &Network, mods: &Mods, motors: bool) -> Passive {
    let n = net.buses.len() * NODES;
    let vb = node_bases(net);
    let sb_ph = net.base_mva * 1e6 / 3.0;
    let (_, y) = assemble(net, mods);
    let active: Vec<bool> = (0..n).map(|i| y[(i, i)].norm() > 0.0).collect();
    let mut ypu = DMatrix::from_fn(n, n, |i, j| y[(i, j)] * (vb[i] * vb[j] / sb_ph));
    for i in 0..n {
        if active[i] {
            ypu[(i, i)] += C64::new(0.0, STRAY_PU);
        }
    }

    // Asynchronní motory (IEC 60909-0): ZM = UrM / (√3·ILR), Z2 = Z1, Z0 = ∞ (zapojení do D).
    if motors {
        let dead = net.unenergized_buses();
        for m in net.motory.iter().filter(|m| !dead.contains(&m.bus)) {
            let z = m.un_kv * 1e3 / (3f64.sqrt() * m.ia_in * m.in_a());
            if !(z.is_finite() && z > 0.0) {
                continue; // neúplný štítek motoru nesmí rozbít celý výpočet
            }
            // shortcut: motory na měniči se počítají jako přímé (na straně bezpečnosti pro Icn).
            // shortcut: VN bez počtu pólpárů bere R/X = 0,15 (< 1 MW na pólpár); NN R/X = 0,42.
            let rx: f64 = if m.un_kv <= 1.0 { 0.42 } else { 0.15 };
            let x = z / (1.0 + rx * rx).sqrt();
            let y = 1.0 / C64::new(rx * x, x) * (vb[node(m.bus, 0)].powi(2) / sb_ph);
            for (a, b) in [(0, 1), (1, 2), (2, 0)] {
                let (a, b) = (node(m.bus, a), node(m.bus, b));
                if active[a] && active[b] {
                    ypu[(a, a)] += y / 3.0;
                    ypu[(b, b)] += y / 3.0;
                    ypu[(a, b)] -= y / 3.0;
                    ypu[(b, a)] -= y / 3.0;
                }
            }
        }
    }

    let mut grounded = vec![false; n];
    for (b, bus) in net.buses.iter().enumerate() {
        if let BusKind::Slack { .. } = bus.kind {
            grounded[node(b, N)] = true;
            grounded[node(b, PE)] = true;
            match bus.sk_mva {
                Some(sk) if sk > 0.0 => {
                    // ZQ = cQ·Un²/S''k → v p.u. (základ Un²/Sbase): cQ·Sbase/S''k
                    let (cq, _) = c_factors(bus.v_nom_kv);
                    let zq = cq * net.base_mva / sk;
                    let rx = bus.rx.unwrap_or(0.1);
                    let x = zq / (1.0 + rx * rx).sqrt();
                    let yq = 1.0 / C64::new(rx * x, x);
                    for k in 0..3 {
                        ypu[(node(b, k), node(b, k))] += yq;
                    }
                }
                // Tvrdá síť: fáze jsou v pasivní síti zkratované na zem.
                _ => (0..3).for_each(|k| grounded[node(b, k)] = true),
            }
        }
    }
    let free: Vec<usize> = (0..n).filter(|&i| active[i] && !grounded[i]).collect();
    let mut pos = vec![None; n];
    for (r, &i) in free.iter().enumerate() {
        pos[i] = Some(r);
    }
    let m = free.len();
    let lu = DMatrix::from_fn(m, m, |r, c| ypu[(free[r], free[c])]).lu();
    let isolated = (0..net.buses.len())
        .map(|b| !matches!(net.buses[b].kind, BusKind::Slack { .. }) && !(0..3).any(|k| active[node(b, k)]))
        .collect();
    Passive { lu, pos, m, isolated }
}

#[derive(Clone, Copy)]
enum Fault {
    K3,
    K2,
    K1,
}

/// Proud poruchy [p.u.] v bodě `bus` pro napětí c. None = nekonečno (tvrdá síť).
fn fault_current(p: &Passive, bus: usize, fault: Fault, c: f64) -> Result<Option<C64>, SolveError> {
    // Uzly poruchy: a, b, c (+ n, pe).
    let nodes: Vec<usize> = (0..NODES).map(|k| node(bus, k)).collect();
    let local: Vec<Option<usize>> = nodes.iter().map(|&g| p.pos[g]).collect();
    if p.isolated[bus] {
        return Ok(Some(ZERO));
    }
    if local[..3].iter().any(|x| x.is_none()) {
        return Ok(None);
    }
    let has_n = local[N].is_some();
    let has_pe = local[PE].is_some();
    let idx: Vec<usize> = (0..NODES).filter(|&k| local[k].is_some()).collect();
    let mf = idx.len();

    // Theveninova matice v místě poruchy.
    let mut zth = DMatrix::from_element(mf, mf, ZERO);
    for (j, &kj) in idx.iter().enumerate() {
        let mut e = DVector::from_element(p.m, ZERO);
        e[local[kj].unwrap()] = C64::new(1.0, 0.0);
        let x = p.lu.solve(&e).ok_or(SolveError::Singular)?;
        for (i, &ki) in idx.iter().enumerate() {
            zth[(i, j)] = x[local[ki].unwrap()];
        }
    }

    // Vodivost poruchy (lokální indexy; None = zem).
    let li = |k: usize| idx.iter().position(|&x| x == k);
    let mut yf = DMatrix::from_element(mf, mf, ZERO);
    let mut add = |a: Option<usize>, b: Option<usize>| {
        let g = C64::new(G_FAULT, 0.0);
        if let Some(a) = a {
            yf[(a, a)] += g;
        }
        if let Some(b) = b {
            yf[(b, b)] += g;
        }
        if let (Some(a), Some(b)) = (a, b) {
            yf[(a, b)] -= g;
            yf[(b, a)] -= g;
        }
    };
    match fault {
        Fault::K3 => {
            add(li(0), li(1));
            add(li(1), li(2));
        }
        Fault::K2 => add(li(1), li(2)),
        // TN-S: L–PE, TN-C: L–PEN, jinak L–země
        Fault::K1 => add(
            li(0),
            if has_pe {
                li(PE)
            } else if has_n {
                li(N)
            } else {
                None
            },
        ),
    }

    let vpre = DVector::from_fn(mf, |i, _| {
        let k = idx[i];
        if k < 3 {
            C64::from_polar(c, -(k as f64) * 2.0 * std::f64::consts::PI / 3.0)
        } else {
            ZERO
        }
    });
    let a = DMatrix::identity(mf, mf) + &yf * &zth;
    let rhs = &yf * vpre;
    let i_f = a.lu().solve(&rhs).ok_or(SolveError::Singular)?;
    let ph = match fault {
        Fault::K2 => 1,
        _ => 0,
    };
    Ok(Some(i_f[li(ph).unwrap()]))
}

/// R/X sousledné složky z Theveninovy matice fází.
fn r_over_x(p: &Passive, bus: usize) -> Option<f64> {
    let loc: Vec<usize> = (0..3).map(|k| p.pos[node(bus, k)]).collect::<Option<_>>()?;
    let mut z = [[ZERO; 3]; 3];
    for j in 0..3 {
        let mut e = DVector::from_element(p.m, ZERO);
        e[loc[j]] = C64::new(1.0, 0.0);
        let x = p.lu.solve(&e)?;
        for i in 0..3 {
            z[i][j] = x[loc[i]];
        }
    }
    let self_ = (z[0][0] + z[1][1] + z[2][2]) / 3.0;
    let mutual = (z[0][1] + z[1][2] + z[2][0] + z[1][0] + z[2][1] + z[0][2]) / 6.0;
    let z1 = self_ - mutual;
    Some(z1.re / z1.im)
}

/// Zemní odpor spotřebitele RA [Ω] pro uzel `bus` (TT, IT): vlastní uzemnění uzlu,
/// jinak nejbližší uzel ostrova, jehož uzemnění je na PE; jinak libovolné uzemnění; jinak ∞.
fn ra_for(net: &Network, p: &Passive, bus: usize) -> f64 {
    if let Some(r) = net.buses[bus].earth_ohm {
        return r;
    }
    let island = net.galvanic_island(bus);
    let pick = |on_pe: bool| {
        island.iter().find_map(|&b| {
            let r = net.buses[b].earth_ohm?;
            (p.pos[node(b, PE)].is_some() == on_pe).then_some(r)
        })
    };
    pick(true).or_else(|| pick(false)).unwrap_or(f64::INFINITY)
}

pub fn solve_short_circuit(net: &Network, opt: ScOptions) -> Result<ScResult, SolveError> {
    net.validate()?;
    let sb_ph = net.base_mva * 1e6 / 3.0;
    let vb = node_bases(net);

    let p_max = passive(
        net,
        &Mods {
            drop_pos_shunt: true,
            rated_ratio: true,
            trafo_kt: true,
            ..Mods::default()
        },
        true,
    );
    let p_min = passive(
        net,
        &Mods {
            drop_pos_shunt: true,
            rated_ratio: true,
            line_r_factor: 1.0 + 0.004 * (opt.theta_end_c - 20.0),
            ..Mods::default()
        },
        false,
    );
    let p_nom = passive(
        net,
        &Mods {
            drop_pos_shunt: true,
            rated_ratio: true,
            ..Mods::default()
        },
        false,
    );

    let mut buses = Vec::with_capacity(net.buses.len());
    for (b, bus) in net.buses.iter().enumerate() {
        let (cmax, cmin) = c_factors(bus.v_nom_kv);
        let to_ka =
            |i: Option<C64>| i.map_or(f64::INFINITY, |i| i.norm() * sb_ph / vb[node(b, 0)] / 1e3);
        let ik3_max = to_ka(fault_current(&p_max, b, Fault::K3, cmax)?);
        let ik3_min = to_ka(fault_current(&p_min, b, Fault::K3, cmin)?);
        let ik2_min = to_ka(fault_current(&p_min, b, Fault::K2, cmin)?);
        let ik1_max = to_ka(fault_current(&p_max, b, Fault::K1, cmax)?);
        let ik1_min = to_ka(fault_current(&p_min, b, Fault::K1, cmin)?);
        let has_n = p_nom.pos[node(b, N)].is_some();
        let has_pe = p_nom.pos[node(b, PE)].is_some();
        let zs_ohm = if has_n || has_pe {
            let ik1 = to_ka(fault_current(&p_nom, b, Fault::K1, 1.0)?);
            Some(vb[node(b, 0)] / (ik1 * 1e3))
        } else {
            None
        };
        let r_x = r_over_x(&p_max, b).unwrap_or(0.0);
        let kappa = 1.02 + 0.98 * (-3.0 * r_x).exp();
        buses.push(ScBusResult {
            ik3_max_ka: ik3_max,
            ik3_min_ka: ik3_min,
            ik2_min_ka: ik2_min,
            ik1_max_ka: ik1_max,
            ik1_min_ka: ik1_min,
            ip_ka: kappa * 2f64.sqrt() * ik3_max,
            r_x,
            zs_ohm,
            earthing: net.detect_earthing(b),
            k1_kind: if has_pe {
                "L–PE"
            } else if has_n {
                "L–PEN"
            } else {
                "L–E"
            },
        });
    }

    let (dist, _) = vzdalenost_od_zdroje(net);
    let checks = net
        .branches
        .iter()
        .enumerate()
        .filter_map(|(k, br)| {
            let prot = br.protection?;
            let t_req = prot.required_t_s();
            let ia = prot.ia_a(t_req);
            // Napájecí konec = blíž ke zdroji (vedení může být nakresleno od zátěže).
            let (supply, far) = if dist[br.to] < dist[br.from] { (br.to, br.from) } else { (br.from, br.to) };
            let ik1_min_a = buses[far].ik1_min_ka * 1e3;
            let ik_max = buses[supply].ik3_max_ka.max(buses[supply].ik1_max_ka);
            let in_le_iz = match &br.kind {
                BranchKind::Line(p) => p.i_max_a.map(|iz| prot.i2_factor() * prot.in_a <= 1.45 * iz),
                BranchKind::Transformer(_) | BranchKind::Reactor(_) | BranchKind::Switch(_) => None,
            };
            let mut disconnects = ik1_min_a >= ia;
            let mut rcd_ok = None;
            let mut note = String::new();
            let rcd_a = prot.rcd_ma.map(|ma| ma / 1e3);
            match buses[far].earthing {
                Some(EarthingSystem::TT) => {
                    let ra = ra_for(net, &p_nom, far);
                    match rcd_a {
                        Some(i_dn) => {
                            let u = ra * i_dn;
                            let ok = u <= 50.0;
                            rcd_ok = Some(ok);
                            disconnects = ok && ik1_min_a >= 5.0 * i_dn;
                            note = format!("TT: ochrana RCD, RA·IΔn = {u:.1} V {} 50 V", if ok { "≤" } else { ">" });
                        }
                        None if disconnects => note = "TT: bez RCD vypíná jen nadproudová ochrana (neobvyklé, ověř smyčku)".into(),
                        None => note = "TT: bez RCD nevyhoví – doplň proudový chránič".into(),
                    }
                }
                Some(EarthingSystem::IT) => {
                    // První porucha: proud Id jen přes kapacity/impedance, nevypíná.
                    let ra = ra_for(net, &p_nom, far);
                    let id = ik1_min_a;
                    let u = ra * id;
                    disconnects = u <= 50.0;
                    note = format!(
                        "IT: 1. porucha Id = {:.2} mA, RA·Id = {u:.3} V – nevypíná, nutná hlídka izolace (IMD)",
                        id * 1e3
                    );
                }
                _ => {
                    if let Some(i_dn) = rcd_a {
                        let ok = ik1_min_a >= 5.0 * i_dn;
                        rcd_ok = Some(ok);
                        disconnects = disconnects || ok;
                        note = format!("RCD {:.0} mA: Ik1min ≥ 5·IΔn {}", i_dn * 1e3, if ok { "splněno" } else { "nesplněno" });
                    }
                }
            }
            let thermal = match &br.kind {
                BranchKind::Line(p) => thermal_check(
                    p,
                    &prot,
                    &[ik_max * 1e3, buses[far].ik2_min_ka * 1e3, ik1_min_a],
                ),
                _ => None,
            };
            if let Some((false, text)) = &thermal {
                if !note.is_empty() {
                    note.push_str("; ");
                }
                note.push_str(text);
            }
            Some(ProtectionCheck {
                branch: k,
                t_req_s: t_req,
                ia_a: ia,
                ik1_min_a,
                disconnects,
                icn_ok: prot.icn_ka >= ik_max,
                in_le_iz,
                rcd_ok,
                thermal_ok: thermal.map(|t| t.0),
                note,
            })
        })
        .collect();

    Ok(ScResult { buses, checks })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ems_model::*;

    fn bus(name: &str, kv: f64, kind: BusKind, earth: Option<f64>) -> Bus {
        Bus {
            list: String::new(),
            name: name.into(),
            v_nom_kv: kv,
            kind,
            pos: [0.0, 0.0],
            earth_ohm: earth,
            bond_n_pe: false,
            sk_mva: None,
            rx: None,
            earthing: None,
        }
    }
    const SLACK: BusKind = BusKind::Slack {
        v_pu: 1.0,
        angle_deg: 0.0,
    };

    fn trafo() -> TrafoParams {
        TrafoParams {
            s_mva: 0.63,
            u_hv_kv: 22.0,
            u_lv_kv: 0.4,
            uk_pct: 6.0,
            pk_kw: 6.5,
            vector_group: VectorGroup::Dyn11,
            ..Default::default()
        }
    }

    fn cable(len_km: f64, r: f64, prot: Option<Protection>) -> Branch {
        Branch { from_port: None, to_port: None, znacka: None,
            name: "K".into(),
            from: 1,
            to: 2,
            kind: BranchKind::Line(LineParams {
                length_km: len_km,
                r_ohm_km: r,
                x_ohm_km: 0.08,
                neutral: Some(NeutralParams {
                    r_ohm_km: r,
                    x_ohm_km: 0.08,
                }),
                i_max_a: Some(27.0),
                ..Default::default()
            }),
            protection: prot,
        }
    }

    fn net(cable_br: Branch) -> Network {
        Network {
            name: "t".into(),
            base_mva: 100.0,
            f_hz: 50.0,
            buses: vec![
                bus("VN", 22.0, SLACK, None),
                bus("TS", 0.4, BusKind::Pq, Some(2.0)),
                bus("RD", 0.4, BusKind::Pq, None),
            ],
            branches: vec![
                Branch { from_port: None, to_port: None, znacka: None,
                    name: "T".into(),
                    from: 0,
                    to: 1,
                    kind: BranchKind::Transformer(trafo()),
                    protection: None,
                },
                cable_br,
            ],
            loads: vec![],
            gens: vec![],
            motory: vec![],
            podklad: None,
        }
    }

    fn zt_ohm(kt: f64) -> C64 {
        let t = trafo();
        let z = t.uk_pct / 100.0 * 0.4f64.powi(2) / t.s_mva;
        let r = t.pk_kw / 1e3 * 0.4f64.powi(2) / t.s_mva.powi(2);
        let x = (z * z - r * r).sqrt();
        C64::new(r, x) * kt
    }

    /// Tvrdá síť + trafo: Ik3 = c·Un / (√3·KT·ZT).
    #[test]
    fn ik3_behind_transformer() {
        let n = net(cable(0.05, 1.15, None));
        let r = solve_short_circuit(&n, ScOptions::default()).unwrap();
        let t = trafo();
        let zt = zt_ohm(1.0);
        let xt = zt.im / (t.uk_pct / 100.0 * 0.16 / t.s_mva) * t.uk_pct / 100.0;
        let kt = 0.95 * 1.10 / (1.0 + 0.6 * xt);
        let expected = 1.10 * 400.0 / (3f64.sqrt() * (zt * kt).norm()) / 1e3;
        assert!(
            (r.buses[1].ik3_max_ka - expected).abs() / expected < 1e-5,
            "{} vs {expected}",
            r.buses[1].ik3_max_ka
        );
        // Dyn: Z0 = Z1 → Ik1 ≈ Ik3 na svorkách trafa
        assert!((r.buses[1].ik1_max_ka / r.buses[1].ik3_max_ka - 1.0).abs() < 1e-3);
    }

    /// Ik2 = √3/2 · Ik3 (vzdálený zkrat).
    #[test]
    fn ik2_ratio() {
        let r = solve_short_circuit(&net(cable(0.1, 1.15, None)), ScOptions::default()).unwrap();
        let b = &r.buses[2];
        assert!((b.ik2_min_ka / b.ik3_min_ka - 3f64.sqrt() / 2.0).abs() < 1e-4);
    }

    /// Smyčka L–N: Ik1 min = cmin·U0 / |ZT + 1,24·(ZL + ZN)| a Zs = |ZT + ZL + ZN|.
    #[test]
    fn loop_impedance_matches_hand_calc() {
        let (len, rr) = (0.1, 7.41);
        let r = solve_short_circuit(&net(cable(len, rr, None)), ScOptions::default()).unwrap();
        let u0 = 400.0 / 3f64.sqrt();
        let zl = |f: f64| C64::new(rr * f, 0.08) * len;
        let ik1 = 0.90 * u0 / (zt_ohm(1.0) + zl(1.24) * 2.0).norm();
        let zs = (zt_ohm(1.0) + zl(1.0) * 2.0).norm();
        let b = &r.buses[2];
        assert!(
            (b.ik1_min_ka * 1e3 - ik1).abs() / ik1 < 1e-4,
            "{} vs {ik1}",
            b.ik1_min_ka * 1e3
        );
        assert!((b.zs_ohm.unwrap() - zs).abs() / zs < 1e-4);
        assert_eq!(b.k1_kind, "L–PEN");
    }

    /// Jen napájecí síť: Ik3 = S''k / (√3·Un).
    #[test]
    fn feeder_sk() {
        let mut b0 = bus("Síť", 110.0, SLACK, None);
        b0.sk_mva = Some(3000.0);
        let mut b1 = bus("X", 110.0, BusKind::Pq, None);
        b1.pos = [1.0, 0.0];
        let n = Network {
            name: "q".into(),
            base_mva: 100.0,
            f_hz: 50.0,
            buses: vec![b0, b1],
            branches: vec![Branch { from_port: None, to_port: None, znacka: None,
                name: "V".into(),
                from: 0,
                to: 1,
                kind: BranchKind::Line(LineParams {
                    length_km: 1e-6,
                    r_ohm_km: 0.1,
                    x_ohm_km: 0.4,
                    ..Default::default()
                }),
                protection: None,
            }],
            loads: vec![],
            gens: vec![],
            motory: vec![],
            podklad: None,
        };
        let r = solve_short_circuit(&n, ScOptions::default()).unwrap();
        let expected = 3000.0 / (3f64.sqrt() * 110.0);
        assert!((r.buses[0].ik3_max_ka - expected).abs() / expected < 1e-5);
        assert!(r.buses[0].ip_ka > 2f64.sqrt() * expected * 1.7);
    }

    /// Jistič B16 na dlouhém tenkém kabelu nevypne, na krátkém ano.
    #[test]
    fn breaker_disconnection_check() {
        let b16 = Some(Protection {
            kind: ProtKind::Mcb(McbCurve::B),
            in_a: 16.0,
            icn_ka: 6.0,
            rcd_ma: None,
        });
        let short =
            solve_short_circuit(&net(cable(0.03, 7.41, b16)), ScOptions::default()).unwrap();
        assert!(short.checks[0].disconnects);
        assert_eq!(short.checks[0].in_le_iz, Some(true));
        let long = solve_short_circuit(&net(cable(0.25, 7.41, b16)), ScOptions::default()).unwrap();
        assert!(
            !long.checks[0].disconnects,
            "Ik1min = {}",
            long.checks[0].ik1_min_a
        );
        // Icn 6 kA < Ik3 na svorkách trafa 630 kVA (~16 kA)
        assert!(!short.checks[0].icn_ok);
        assert!(!short.checks[0].ok());
    }

    /// TN-S: PEN kabel TS→RD, rozdělení v RD, kabel s N a PE RD→X.
    /// Zs = |ZT + 2·ZL(PEN kabel) + ZL + ZPE|, vše při 20 °C.
    #[test]
    fn tns_loop_impedance() {
        let (l1, r1) = (0.2, 0.206);
        let (l2, r2) = (0.04, 1.15);
        let pen = Branch { from_port: None, to_port: None, znacka: None,
            name: "PEN".into(),
            from: 1,
            to: 2,
            kind: BranchKind::Line(LineParams {
                length_km: l1,
                r_ohm_km: r1,
                x_ohm_km: 0.08,
                neutral: Some(NeutralParams {
                    r_ohm_km: r1,
                    x_ohm_km: 0.08,
                }),
                ..Default::default()
            }),
            protection: None,
        };
        let tns = Branch { from_port: None, to_port: None, znacka: None,
            name: "TNS".into(),
            from: 2,
            to: 3,
            kind: BranchKind::Line(LineParams {
                length_km: l2,
                r_ohm_km: r2,
                x_ohm_km: 0.08,
                neutral: Some(NeutralParams {
                    r_ohm_km: r2,
                    x_ohm_km: 0.08,
                }),
                pe: Some(NeutralParams {
                    r_ohm_km: r2,
                    x_ohm_km: 0.08,
                }),
                ..Default::default()
            }),
            protection: None,
        };
        let mut n = net(pen);
        n.buses[2].bond_n_pe = true;
        n.buses.push(bus("X", 0.4, BusKind::Pq, None));
        n.branches.push(tns);
        let r = solve_short_circuit(&n, ScOptions::default()).unwrap();
        let x = &r.buses[3];
        assert_eq!(x.k1_kind, "L–PE");
        let z = |l: f64, rr: f64| C64::new(rr, 0.08) * l;
        let expected = (zt_ohm(1.0) + z(l1, r1) * 2.0 + z(l2, r2) * 2.0).norm();
        let zs = x.zs_ohm.unwrap();
        assert!(
            (zs - expected).abs() / expected < 1e-3,
            "{zs} vs {expected}"
        );
        // Spojka RD je sama L–PE, předchozí uzel TN-C
        assert_eq!(r.buses[2].k1_kind, "L–PE");
        assert_eq!(r.buses[1].k1_kind, "L–PEN");
    }

    /// gG 63 A (> 32 A) chrání dlouhý kabel: požadovaný čas 5 s, Ia = 266 A.
    #[test]
    fn fuse_check_uses_five_seconds() {
        let f = Some(Protection::fuse_gg(63.0));
        let r = solve_short_circuit(&net(cable(0.05, 1.15, f)), ScOptions::default()).unwrap();
        let c = &r.checks[0];
        assert_eq!(c.t_req_s, 5.0);
        assert_eq!(c.ia_a, 266.0);
        // I2 = 1,6·63 = 100,8 A ≤ 1,45·27 = 39 A neplatí
        assert_eq!(c.in_le_iz, Some(false));
    }

    /// TS(1) – RD(2, místo rozdělení / RA) – X(3) s ochranou na RD→X.
    fn earthing_net(sys: EarthingSystem, rcd_ma: Option<f64>) -> Network {
        let mut n = net(cable(0.05, 1.15, None));
        n.buses.push(bus("X", 0.4, BusKind::Pq, None));
        let mut k = cable(
            0.04,
            1.15,
            Some(Protection {
                kind: ProtKind::Mcb(McbCurve::B),
                in_a: 16.0,
                icn_ka: 6.0,
                rcd_ma,
            }),
        );
        k.from = 2;
        k.to = 3;
        n.branches.push(k);
        n.apply_earthing(
            1,
            sys,
            EarthingParams {
                rb_ohm: 2.0,
                ra_ohm: 30.0,
                split_bus: None,
            },
        )
        .unwrap();
        n
    }

    #[test]
    fn tt_rcd_30ma_disconnects() {
        let r = solve_short_circuit(
            &earthing_net(EarthingSystem::TT, Some(30.0)),
            ScOptions::default(),
        )
        .unwrap();
        assert_eq!(r.buses[3].earthing, Some(EarthingSystem::TT));
        let c = &r.checks[0];
        assert_eq!(c.rcd_ok, Some(true), "{c:?}");
        assert!(c.disconnects, "{c:?}");
        assert!(c.note.contains("RA·IΔn"), "{}", c.note);
        // RA = 30 Ω → Ik1 řádově jednotky A, daleko pod Ia jističe
        assert!(c.ik1_min_a < c.ia_a);
    }

    #[test]
    fn tt_without_rcd_fails() {
        let r = solve_short_circuit(
            &earthing_net(EarthingSystem::TT, None),
            ScOptions::default(),
        )
        .unwrap();
        let c = &r.checks[0];
        assert!(!c.disconnects, "{c:?}");
        assert_eq!(c.rcd_ok, None);
        assert!(c.note.contains("RCD"));
        assert!(!c.ok());
    }

    #[test]
    fn tt_rcd_300ma_too_high_ra() {
        // 30 Ω · 0,3 A = 9 V OK; 30 Ω · 3 A = 90 V > 50 V
        let r = solve_short_circuit(
            &earthing_net(EarthingSystem::TT, Some(3000.0)),
            ScOptions::default(),
        )
        .unwrap();
        assert_eq!(r.checks[0].rcd_ok, Some(false));
        assert!(!r.checks[0].disconnects);
    }

    #[test]
    fn it_first_fault_is_tiny() {
        let r = solve_short_circuit(
            &earthing_net(EarthingSystem::IT, None),
            ScOptions::default(),
        )
        .unwrap();
        let c = &r.checks[0];
        assert!(c.ik1_min_a < 1.0, "Id = {} A", c.ik1_min_a);
        assert!(c.note.contains("IMD"), "{}", c.note);
        assert!(c.disconnects, "RA·Id má být ≤ 50 V");
    }

    #[test]
    fn tn_with_rcd_passes_via_rcd() {
        let mut n = net(cable(
            0.25,
            7.41,
            Some(Protection {
                kind: ProtKind::Mcb(McbCurve::B),
                in_a: 16.0,
                icn_ka: 20.0,
                rcd_ma: Some(30.0),
            }),
        ));
        n.apply_earthing(1, EarthingSystem::TnC, EarthingParams::default())
            .unwrap();
        let c = &solve_short_circuit(&n, ScOptions::default())
            .unwrap()
            .checks[0];
        assert_eq!(c.rcd_ok, Some(true));
        assert!(c.disconnects);
    }

    /// Vedení nakreslené od zátěže ke zdroji dá stejné kontroly jako správně orientované.
    #[test]
    fn reversed_line_uses_topology() {
        let b16 = Some(Protection { kind: ProtKind::Mcb(McbCurve::B), in_a: 16.0, icn_ka: 6.0, rcd_ma: None });
        let fwd = solve_short_circuit(&net(cable(0.25, 7.41, b16)), ScOptions::default()).unwrap();
        let mut k = cable(0.25, 7.41, b16);
        (k.from, k.to) = (k.to, k.from);
        let rev = solve_short_circuit(&net(k), ScOptions::default()).unwrap();
        let (f, r) = (&fwd.checks[0], &rev.checks[0]);
        assert!(!r.disconnects && !r.icn_ok, "{r:?}");
        assert_eq!((f.ik1_min_a, f.icn_ok), (r.ik1_min_a, r.icn_ok));
    }

    /// Motor zvedne Ik3max (paralelní ZM k síti), minimální proudy nechá beze změny.
    #[test]
    fn motor_raises_max_only() {
        let plain = net(cable(0.05, 1.15, None));
        let mut with = plain.clone();
        let m = Motor {
            name: "M".into(),
            bus: 2,
            p_kw: 22.0,
            un_kv: 0.4,
            cos_phi: 0.85,
            ucinnost: 0.93,
            ia_in: 7.0,
            cos_rozbeh: 0.3,
            rozbeh: Default::default(),
            znacka: None,
        };
        // Ruční výpočet: Ik3 = c·U0·|1/Zsítě + 1/ZM|, RM/XM = 0,42.
        let zm_abs = 400.0 / (3f64.sqrt() * m.ia_in * m.in_a());
        let zm = C64::new(0.42, 1.0) * (zm_abs / 0.42f64.hypot(1.0));
        let xt = {
            let t = trafo();
            zt_ohm(1.0).im / (t.uk_pct / 100.0 * 0.16 / t.s_mva) * t.uk_pct / 100.0
        };
        let zn = zt_ohm(0.95 * 1.10 / (1.0 + 0.6 * xt)) + C64::new(1.15, 0.08) * 0.05;
        let expected = 1.10 * 400.0 / 3f64.sqrt() * (zn.inv() + zm.inv()).norm() / 1e3;
        with.motory.push(m);
        let a = solve_short_circuit(&plain, ScOptions::default()).unwrap();
        let b = solve_short_circuit(&with, ScOptions::default()).unwrap();
        let (a, b) = (&a.buses[2], &b.buses[2]);
        assert!(b.ik3_max_ka > a.ik3_max_ka);
        assert!((b.ik3_max_ka - expected).abs() / expected < 1e-4, "{} vs {expected}", b.ik3_max_ka);
        assert!(b.ip_ka > a.ip_ka && b.ik1_max_ka >= a.ik1_max_ka);
        assert_eq!((a.ik1_min_ka, a.ik3_min_ka, a.zs_ohm), (b.ik1_min_ka, b.ik3_min_ka, b.zs_ohm));
    }

    /// Pojistka gG 63 A na 1,5 mm² PVC: pomalé vypnutí přehřeje kabel.
    #[test]
    fn cable_thermal_check() {
        let check = |len: f64, s_mm2: Option<f64>| {
            let mut k = cable(len, 12.1, Some(Protection::fuse_gg(63.0)));
            if let BranchKind::Line(p) = &mut k.kind {
                (p.s_mm2, p.k_zkrat) = (s_mm2, Some(115.0));
            }
            solve_short_circuit(&net(k), ScOptions::default()).unwrap().checks.remove(0)
        };
        // ~30 m: Ik min v řádu stovek A, t desetiny sekund až sekundy, k²S² = 29 756 A²s
        let bad = check(0.03, Some(1.5));
        assert_eq!(bad.thermal_ok, Some(false), "{bad:?}");
        assert!(!bad.ok() && bad.note.contains("I²t"), "{}", bad.note);
        assert_eq!(check(0.03, Some(50.0)).thermal_ok, Some(true));
        assert_eq!(check(0.03, None).thermal_ok, None);
    }
}
