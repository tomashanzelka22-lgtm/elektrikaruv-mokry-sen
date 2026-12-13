//! Fázový load flow: každá přípojnice má 5 uzlů (a, b, c, n, pe), zem = reference 0 V.
//!
//! - Vedení bez N: přesný π článek zvlášť pro sousled. a netočivou složku → abc.
//! - Kabel s N a/nebo PE: diagonální, fáze z1, N zN, PE zPE (netočivá smyčka = z1 + 3·zN, jako v ČSN).
//! - Rozdělení PEN: uzel s `bond_n_pe` spojí N a PE téměř nulovou impedancí.
//! - Trafo: 3 jednofázové jednotky zapojené podle skupiny spojení.
//! - Zátěže: konstantní výkon mezi libovolnými dvěma uzly.
//! - Řešení: proudová injekce, pevný bod (jako OpenDSS). Matice se faktorizuje jednou.
//!
//! Interně per-unit: každý uzel má základ = fázové napětí své přípojnice,
//! výkonový základ = base_mva / 3 na fázi.

use crate::SolveError;
use ems_model::{exact_pi, BranchKind, BusKind, LineParams, LoadConn, Network, TrafoParams};
use nalgebra::{DMatrix, DVector};
use num_complex::Complex64 as C64;

/// Uzlů na přípojnici: a, b, c, n, pe.
pub const NODES: usize = 5;
pub const N: usize = 3;
pub const PE: usize = 4;
/// Impedance spojky N–PE v místě rozdělení PEN [Ω].
const BOND_OHM: f64 = 1e-4;

pub(crate) const ZERO: C64 = C64::new(0.0, 0.0);
/// Parazitní admitance fáze proti zemi [p.u.]. Drží napětí izolovaných soustav
/// (např. NN strana YNd), jinak by matice byla singulární. Na výsledek nemá vliv.
pub(crate) const STRAY_PU: f64 = 1e-8;

#[derive(Debug, Clone, Copy)]
pub struct PhaseOptions {
    pub tol_pu: f64,
    pub max_iter: usize,
}

impl Default for PhaseOptions {
    fn default() -> Self {
        Self { tol_pu: 1e-10, max_iter: 200 }
    }
}

#[derive(Debug, Clone)]
pub struct PhaseBusResult {
    /// Uzel N je ve výpočtu (je k němu něco připojeno).
    pub has_neutral: bool,
    /// Fázové napětí L–N [V] (bez N proti zemi).
    pub u_ln_v: [f64; 3],
    pub angle_deg: [f64; 3],
    /// Sdružené napětí ab, bc, ca [V].
    pub u_ll_v: [f64; 3],
    /// Napětí N proti zemi [V].
    pub u_n_v: f64,
    /// Úbytek L–N proti jmenovitému [%].
    pub drop_pct: [f64; 3],
    /// Nesymetrie napětí U2/U1 [%]. Mez ČSN EN 50160: 2 %.
    pub vuf_pct: f64,
}

impl PhaseBusResult {
    /// Nejhorší úbytek (podle absolutní hodnoty, se znaménkem).
    pub fn worst_drop_pct(&self) -> f64 {
        self.drop_pct.iter().copied().fold(0.0, |a: f64, b| if b.abs() > a.abs() { b } else { a })
    }
}

#[derive(Debug, Clone)]
pub struct PhaseBranchResult {
    /// Proudy na začátku: a, b, c (+ n, pokud vodič N existuje) [A].
    pub i_from_a: Vec<f64>,
    /// Proudy na konci [A]. U trafa: a, b, c, n strany NN.
    pub i_to_a: Vec<f64>,
    /// Proud vodičem N (u trafa: uzel hvězdy NN) [A], větší z obou konců.
    pub i_n_a: Option<f64>,
    /// Proud vodičem PE [A], větší z obou konců.
    pub i_pe_a: Option<f64>,
    pub p_from_mw: f64,
    pub q_from_mvar: f64,
    pub loss_mw: f64,
    pub loading_pct: Option<f64>,
}

impl PhaseBranchResult {
    pub fn max_phase_a(&self) -> f64 {
        self.i_from_a.iter().take(3).chain(self.i_to_a.iter().take(3)).copied().fold(0.0, f64::max)
    }
    /// Proud vodičem N (u trafa: uzel hvězdy NN).
    pub fn neutral_a(&self) -> Option<f64> {
        self.i_n_a
    }
}

#[derive(Debug, Clone)]
pub struct PhaseLfResult {
    pub iterations: usize,
    pub buses: Vec<PhaseBusResult>,
    pub branches: Vec<PhaseBranchResult>,
    pub slack_p_mw: f64,
    pub slack_q_mvar: f64,
    pub total_loss_mw: f64,
}

/// Lokální matice větve v SI. Uzel `None` = zem.
pub(crate) struct Local {
    pub nodes: Vec<Option<usize>>,
    pub y: DMatrix<C64>,
    /// Kolik prvních uzlů patří začátku větve.
    pub n_from: usize,
}

pub(crate) fn node(bus: usize, k: usize) -> usize {
    bus * NODES + k
}

/// Úpravy prvků pro různé výpočty (load flow = žádné, zkraty podle IEC 60909).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Mods {
    /// Násobek odporu vedení (IEC 60909 Ik min: 1 + 0,004·(θe − 20)).
    pub line_r_factor: f64,
    /// Zanedbat sousledné kapacity vedení (IEC 60909).
    pub drop_pos_shunt: bool,
    /// Korekce impedance trafa KT (IEC 60909 Ik max), cmax podle NN strany trafa.
    pub trafo_kt: bool,
    /// Jmenovitý převod trafa bez ohledu na odbočku (IEC 60909: rozsah odboček kryje KT).
    pub rated_ratio: bool,
}

impl Default for Mods {
    fn default() -> Self {
        Self { line_r_factor: 1.0, drop_pos_shunt: false, trafo_kt: false, rated_ratio: false }
    }
}

fn line_local(from: usize, to: usize, p: &LineParams, m: &Mods) -> Local {
    let l = p.length_km;
    let rf = m.line_r_factor;
    let z1 = C64::new(p.r_ohm_km * rf, p.x_ohm_km);
    let y1 = if m.drop_pos_shunt { ZERO } else { C64::new(0.0, p.b_us_km * 1e-6) };
    let (zs1, yh1) = exact_pi(z1, y1, l);
    let ys1 = 1.0 / zs1;

    // Vodiče: fáze, + N, + PE (uzly přípojnice).
    let mut cond: Vec<usize> = vec![0, 1, 2];
    let mut extra: Vec<C64> = Vec::new();
    for (idx, par) in [(N, p.neutral), (PE, p.pe)] {
        if let Some(c) = par {
            cond.push(idx);
            // N a PE: jen podélná impedance, bez příčné větve.
            extra.push(C64::new(c.r_ohm_km * rf, c.x_ohm_km) * l);
        }
    }
    let k = cond.len();

    let (ys, yh) = if extra.is_empty() {
        let z0 = C64::new(p.r0_ohm_km.unwrap_or(3.0 * p.r_ohm_km) * rf, p.x0_ohm_km.unwrap_or(3.0 * p.x_ohm_km));
        let y0 = C64::new(0.0, p.b0_us_km.unwrap_or(p.b_us_km) * 1e-6);
        let (zs0, yh0) = exact_pi(z0, y0, l);
        let ys0 = 1.0 / zs0;
        // Složky → abc: vlastní = (m0 + 2 m1)/3, vzájemná = (m0 − m1)/3
        let abc = |m0: C64, m1: C64| {
            DMatrix::from_fn(3, 3, |r, c| if r == c { (m0 + 2.0 * m1) / 3.0 } else { (m0 - m1) / 3.0 })
        };
        (abc(ys0, ys1), abc(yh0, yh1))
    } else {
        // Diagonální: fáze a N/PE bez vzájemných vazeb.
        let mut ys = DMatrix::from_element(k, k, ZERO);
        let mut yh = DMatrix::from_element(k, k, ZERO);
        for i in 0..3 {
            ys[(i, i)] = ys1;
            yh[(i, i)] = yh1;
        }
        for (e, z) in extra.iter().enumerate() {
            ys[(3 + e, 3 + e)] = 1.0 / z;
        }
        (ys, yh)
    };

    let mut y = DMatrix::from_element(2 * k, 2 * k, ZERO);
    for r in 0..k {
        for c in 0..k {
            y[(r, c)] = ys[(r, c)] + yh[(r, c)];
            y[(k + r, k + c)] = ys[(r, c)] + yh[(r, c)];
            y[(r, k + c)] = -ys[(r, c)];
            y[(k + r, c)] = -ys[(r, c)];
        }
    }
    let nodes = cond.iter().map(|&c| Some(node(from, c))).chain(cond.iter().map(|&c| Some(node(to, c)))).collect();
    Local { nodes, y, n_from: k }
}

fn trafo_local(hv: usize, lv: usize, t: &TrafoParams, m: &Mods) -> Local {
    let vg = t.vector_group;
    let s3 = 3f64.sqrt();
    let tap = if m.rated_ratio { 1.0 } else { t.tap_ratio() };
    let u_w_hv = t.u_hv_kv * tap * 1e3 / if vg.hv_delta() { 1.0 } else { s3 };
    let u_w_lv = t.u_lv_kv * 1e3 / if vg.lv_delta() { 1.0 } else { s3 };
    let ratio = u_w_hv / u_w_lv;
    let s_ph = t.s_mva * 1e6 / 3.0;
    let z = t.uk_pct / 100.0 * u_w_lv * u_w_lv / s_ph;
    let i_w = s_ph / u_w_lv;
    let r = t.pk_kw * 1e3 / 3.0 / (i_w * i_w);
    let x = (z * z - r * r).max(0.0).sqrt();
    // KT = 0,95 · cmax / (1 + 0,6 · xT), xT v poměrných jednotkách trafa
    let kt = if m.trafo_kt {
        let cmax = crate::shortcircuit::c_factors(t.u_lv_kv).0;
        0.95 * cmax / (1.0 + 0.6 * x / z.max(1e-12) * t.uk_pct / 100.0)
    } else {
        1.0
    };
    let y = 1.0 / (C64::new(r, x) * kt);
    // Primitivní admitance jednotky v napětích vinutí (VN, NN).
    let prim = [[y / (ratio * ratio), -y / ratio], [-y / ratio, y]];

    // Lokální uzly: VN a, b, c | NN a, b, c, n
    let nodes: Vec<Option<usize>> =
        (0..3).map(|i| Some(node(hv, i))).chain((0..4).map(|i| Some(node(lv, i)))).collect();
    let hv_l = |k: usize| Some(k % 3);
    let lv_l = |k: usize| Some(3 + k % 3);
    // Hvězda NN strany: v NN soustavě na vodič N/PEN přípojnice (uzemní se přes earth_ohm),
    // nad 1 kV vodič N není → hvězda přímo uzemněná.
    let lv_n = if t.u_lv_kv <= 1.0 { Some(6) } else { None };

    let mut ym = DMatrix::from_element(7, 7, ZERO);
    for k in 0..3 {
        // Svorky vinutí: (+, −). None = zem.
        let (h1, h2) = match vg {
            // D: vinutí mezi fázemi. Dyn11: A–B (NN předbíhá o 30°), Dyn1: A–C.
            ems_model::VectorGroup::Dyn11 => (hv_l(k), hv_l(k + 1)),
            ems_model::VectorGroup::Dyn1 => (hv_l(k), hv_l(k + 2)),
            // YN: hvězda VN přímo uzemněná.
            _ => (hv_l(k), None),
        };
        let (l1, l2) = match vg {
            // d11 na NN: vinutí a–c, NN předbíhá o 30°.
            ems_model::VectorGroup::YNd11 => (lv_l(k), lv_l(k + 2)),
            _ => (lv_l(k), lv_n),
        };
        let terms = [(h1, 1.0, 0), (h2, -1.0, 0), (l1, 1.0, 1), (l2, -1.0, 1)];
        for &(a, sa, wa) in &terms {
            for &(b, sb, wb) in &terms {
                if let (Some(a), Some(b)) = (a, b) {
                    ym[(a, b)] += prim[wa][wb] * (sa * sb);
                }
            }
        }
    }
    Local { nodes, y: ym, n_from: 3 }
}

/// Sériová impedance `z` [Ω] ve všech třech fázích, bez vzájemných vazeb, bez N/PE
/// a bez příčné větve (netočivá složka = sousledná).
fn series_local(from: usize, to: usize, z: C64) -> Local {
    let ys = 1.0 / z;
    let mut y = DMatrix::from_element(6, 6, ZERO);
    for i in 0..3 {
        y[(i, i)] = ys;
        y[(3 + i, 3 + i)] = ys;
        y[(i, 3 + i)] = -ys;
        y[(3 + i, i)] = -ys;
    }
    let nodes = (0..3).map(|i| Some(node(from, i))).chain((0..3).map(|i| Some(node(to, i)))).collect();
    Local { nodes, y, n_from: 3 }
}

fn branch_local(net: &Network, k: usize, m: &Mods) -> Local {
    let br = &net.branches[k];
    // Vypnutý spínač: větev ve výpočtu není (prázdná lokální matice).
    if !br.in_service() {
        return Local { nodes: Vec::new(), y: DMatrix::from_element(0, 0, ZERO), n_from: 0 };
    }
    match &br.kind {
        BranchKind::Reactor(p) => series_local(br.from, br.to, C64::new(p.r_ohm * m.line_r_factor, p.x_ohm)),
        BranchKind::Switch(_) => series_local(br.from, br.to, C64::new(ems_model::SWITCH_ON_PU * net.z_base(br.from), 0.0)),
        BranchKind::Line(p) => line_local(br.from, br.to, p, m),
        BranchKind::Transformer(t) => trafo_local(br.from, br.to, t, m),
    }
}

/// Ybus v SI (větve + uzemnění N). Bez zdrojů a zátěží.
pub(crate) fn assemble(net: &Network, m: &Mods) -> (Vec<Local>, DMatrix<C64>) {
    let n = net.buses.len() * NODES;
    let locals: Vec<Local> = (0..net.branches.len()).map(|k| branch_local(net, k, m)).collect();
    let mut y = DMatrix::from_element(n, n, ZERO);
    for loc in &locals {
        for (a, na) in loc.nodes.iter().enumerate() {
            for (b, nb) in loc.nodes.iter().enumerate() {
                if let (Some(i), Some(j)) = (na, nb) {
                    y[(*i, *j)] += loc.y[(a, b)];
                }
            }
        }
    }
    // PE uzel je použit, když se ho dotýká větev nebo je v uzlu spojka N–PE.
    let mut pe_used: Vec<bool> = net.buses.iter().map(|b| b.bond_n_pe).collect();
    for loc in &locals {
        for nd in loc.nodes.iter().flatten() {
            if nd % NODES == PE {
                pe_used[nd / NODES] = true;
            }
        }
    }
    for (b, bus) in net.buses.iter().enumerate() {
        if bus.bond_n_pe {
            let g = C64::new(1.0 / BOND_OHM, 0.0);
            let (nn, pe) = (node(b, N), node(b, PE));
            y[(nn, nn)] += g;
            y[(pe, pe)] += g;
            y[(nn, pe)] -= g;
            y[(pe, nn)] -= g;
        }
        if let Some(r) = bus.earth_ohm {
            let t = if pe_used[b] { node(b, PE) } else { node(b, N) };
            y[(t, t)] += C64::new(1.0 / r.max(1e-6), 0.0);
        }
    }
    (locals, y)
}

/// Základní napětí uzlů [V] = fázové napětí přípojnice.
pub(crate) fn node_bases(net: &Network) -> Vec<f64> {
    (0..net.buses.len() * NODES).map(|i| net.buses[i / NODES].v_nom_kv * 1e3 / 3f64.sqrt()).collect()
}

/// Zátěž jako konstantní výkon mezi uzly `p` a `q` (None = zem). Výkon v p.u.
struct PowerElement {
    p: usize,
    q: Option<usize>,
    s_pu: C64,
}

pub fn solve_phase_load_flow(net: &Network, opt: PhaseOptions) -> Result<PhaseLfResult, SolveError> {
    net.validate()?;
    let nb = net.buses.len();
    let n = nb * NODES;
    let sb_ph = net.base_mva * 1e6 / 3.0;
    let vb = node_bases(net);
    let (locals, y) = assemble(net, &Mods::default());

    // Aktivní uzly = něco je k nim připojeno.
    let mut active: Vec<bool> = (0..n).map(|i| y[(i, i)].norm() > 0.0).collect();
    let slack_bus = net.buses.iter().position(|b| matches!(b.kind, BusKind::Slack { .. })).unwrap();
    for k in 0..3 {
        active[node(slack_bus, k)] = true;
    }

    // Do p.u.
    let mut ypu = DMatrix::from_fn(n, n, |i, j| y[(i, j)] * (vb[i] * vb[j] / sb_ph));
    for i in 0..n {
        if active[i] {
            ypu[(i, i)] += C64::new(0.0, STRAY_PU);
        }
    }

    // Zátěže a zdroje → prvky s konstantním výkonem.
    let nref = |b: usize| if active[node(b, N)] { Some(node(b, N)) } else { None };
    let mut elems: Vec<PowerElement> = Vec::new();
    let to_pu = |mw: f64, mvar: f64| C64::new(mw, mvar) / (net.base_mva / 3.0);
    for l in &net.all_loads() {
        let s = to_pu(l.p_mw, l.q_mvar);
        let b = l.bus;
        // Hvězda bez vodiče N (VN/VVN, izolovaná soustava) = plovoucí hvězda → ekvivalentní trojúhelník.
        // Hvězda proti zemi by v izolované soustavě rozkmitala netočivou složku.
        let conn = match (l.conn, nref(b)) {
            (LoadConn::Wye, None) => LoadConn::Delta,
            (c, _) => c,
        };
        match conn {
            LoadConn::Wye => (0..3).for_each(|k| elems.push(PowerElement { p: node(b, k), q: nref(b), s_pu: s / 3.0 })),
            LoadConn::Delta => (0..3)
                .for_each(|k| elems.push(PowerElement { p: node(b, k), q: Some(node(b, (k + 1) % 3)), s_pu: s / 3.0 })),
            LoadConn::Phase(ph) => elems.push(PowerElement { p: node(b, ph.idx()), q: nref(b), s_pu: s }),
            LoadConn::LineLine(a, c) => elems.push(PowerElement { p: node(b, a.idx()), q: Some(node(b, c.idx())), s_pu: s }),
        }
    }
    for g in &net.gens {
        let s = -to_pu(g.p_mw, 0.0);
        let b = g.bus;
        match nref(b) {
            Some(nn) => (0..3).for_each(|k| elems.push(PowerElement { p: node(b, k), q: Some(nn), s_pu: s / 3.0 })),
            None => (0..3)
                .for_each(|k| elems.push(PowerElement { p: node(b, k), q: Some(node(b, (k + 1) % 3)), s_pu: s / 3.0 })),
        }
    }

    // Pevné uzly: fáze bilančního uzlu (+ jeho N = 0 V, je-li aktivní).
    let mut v = DVector::from_element(n, ZERO);
    let mut fixed = vec![false; n];
    if let BusKind::Slack { v_pu, angle_deg } = net.buses[slack_bus].kind {
        for k in 0..3 {
            let ang = angle_deg.to_radians() - k as f64 * 2.0 * std::f64::consts::PI / 3.0;
            v[node(slack_bus, k)] = C64::from_polar(v_pu, ang);
            fixed[node(slack_bus, k)] = true;
        }
        fixed[node(slack_bus, N)] = true;
        fixed[node(slack_bus, PE)] = true;
    }
    let free: Vec<usize> = (0..n).filter(|&i| active[i] && !fixed[i]).collect();
    let fixed_idx: Vec<usize> = (0..n).filter(|&i| fixed[i]).collect();
    let m = free.len();

    let y_ff = DMatrix::from_fn(m, m, |r, c| ypu[(free[r], free[c])]);
    let y_fs_vs = DVector::from_fn(m, |r, _| fixed_idx.iter().map(|&j| ypu[(free[r], j)] * v[j]).sum::<C64>());
    let lu = y_ff.lu();

    // PV uzly: 3f jalový výkon navíc drží sousledné napětí na zadané hodnotě.
    // shortcut: PV bez Q limitů (Gen nemá Qmin/Qmax), doplnit spolu s poli limitů.
    let dead = net.unenergized_buses();
    let pv: Vec<(usize, f64)> = (0..nb)
        .filter_map(|b| match net.buses[b].kind {
            BusKind::Pv { v_pu } if !dead.contains(&b) => Some((b, v_pu)),
            _ => None,
        })
        .collect();
    let a = C64::from_polar(1.0, 2.0 * std::f64::consts::PI / 3.0);
    let rot = [C64::new(1.0, 0.0), a * a, a];
    let v1 = |v: &DVector<C64>, b: usize| (v[node(b, 0)] + a * v[node(b, 1)] + a * a * v[node(b, 2)]) / 3.0;
    // Citlivost |V1| na jalový výkon na fázi = imaginární část sousledné Theveninovy matice PV uzlů.
    let mut xth = DMatrix::<f64>::zeros(pv.len(), pv.len());
    for (c, &(bc, _)) in pv.iter().enumerate() {
        let e = DVector::from_fn(m, |r, _| {
            let i = free[r];
            if i / NODES == bc && i % NODES < 3 { rot[i % NODES] } else { ZERO }
        });
        let x = lu.solve(&e).ok_or(SolveError::Singular)?;
        let mut full = DVector::from_element(n, ZERO);
        for (r, &i) in free.iter().enumerate() {
            full[i] = x[r];
        }
        for (r, &(br, _)) in pv.iter().enumerate() {
            xth[(r, c)] = v1(&full, br).im;
        }
    }
    let xth = xth.lu();
    let mut q_pv = DVector::<f64>::zeros(pv.len());
    let pv_elems: Vec<[PowerElement; 3]> = pv
        .iter()
        .map(|&(b, _)| {
            [0, 1, 2].map(|k| PowerElement { p: node(b, k), q: nref(b).or(Some(node(b, (k + 1) % 3))), s_pu: ZERO })
        })
        .collect();

    let injections = |v: &DVector<C64>, q_pv: &DVector<f64>| {
        let mut inj = DVector::from_element(n, ZERO);
        let pv = pv_elems.iter().zip(q_pv.iter()).flat_map(|(es, &q)| {
            es.iter().map(move |e| (e, C64::new(0.0, -q)))
        });
        for (e, s_pu) in elems.iter().map(|e| (e, e.s_pu)).chain(pv) {
            let vq = e.q.map(|q| v[q]).unwrap_or(ZERO);
            let dv = v[e.p] - vq;
            if dv.norm() < 1e-6 {
                continue;
            }
            let i = (s_pu / dv).conj();
            inj[e.p] -= i;
            if let Some(q) = e.q {
                inj[q] += i;
            }
        }
        inj
    };

    // Start = stav naprázdno, pak pevný bod.
    let mut iterations = 0;
    let mut inj = DVector::from_element(n, ZERO);
    loop {
        let rhs = DVector::from_fn(m, |r, _| inj[free[r]] - y_fs_vs[r]);
        let vf = lu.solve(&rhs).ok_or(SolveError::Singular)?;
        let mut diff: f64 = 0.0;
        for (r, &i) in free.iter().enumerate() {
            diff = diff.max((vf[r] - v[i]).norm());
            v[i] = vf[r];
        }
        if !vf.iter().all(|x| x.re.is_finite() && x.im.is_finite()) {
            return Err(SolveError::Singular);
        }
        let dv = DVector::from_fn(pv.len(), |r, _| (pv[r].1 - v1(&v, pv[r].0).norm()) * v1(&v, pv[r].0).norm());
        let pv_err = dv.iter().fold(0.0, |e: f64, x| e.max(x.abs()));
        // nalgebra padá na řešení s nulovým rozměrem
        if !pv.is_empty() {
            q_pv += xth.solve(&dv).ok_or(SolveError::Singular)?;
        }
        diff = diff.max(pv_err);
        inj = injections(&v, &q_pv);
        if iterations > 0 && diff < opt.tol_pu {
            break;
        }
        if iterations >= opt.max_iter {
            return Err(SolveError::NoConvergence(iterations, diff));
        }
        iterations += 1;
    }

    // Výsledky
    let v_si: Vec<C64> = (0..n).map(|i| v[i] * vb[i]).collect();
    let buses = (0..nb)
        .map(|b| {
            let has_neutral = active[node(b, N)];
            let vn = v_si[node(b, N)];
            let ph = |k: usize| v_si[node(b, k)] - if has_neutral { vn } else { ZERO };
            let u_nom = net.buses[b].v_nom_kv * 1e3 / 3f64.sqrt();
            let vab = v_si[node(b, 0)] - v_si[node(b, 1)];
            let vbc = v_si[node(b, 1)] - v_si[node(b, 2)];
            let vca = v_si[node(b, 2)] - v_si[node(b, 0)];
            let u1 = (vab + a * vbc + a * a * vca) / 3.0;
            let v2 = (vab + a * a * vbc + a * vca) / 3.0;
            PhaseBusResult {
                has_neutral,
                u_ln_v: [ph(0).norm(), ph(1).norm(), ph(2).norm()],
                angle_deg: [ph(0).arg().to_degrees(), ph(1).arg().to_degrees(), ph(2).arg().to_degrees()],
                u_ll_v: [vab.norm(), vbc.norm(), vca.norm()],
                u_n_v: if has_neutral { vn.norm() } else { 0.0 },
                drop_pct: [0, 1, 2].map(|k| (1.0 - ph(k).norm() / u_nom) * 100.0),
                vuf_pct: if u1.norm() > 0.0 { v2.norm() / u1.norm() * 100.0 } else { 0.0 },
            }
        })
        .collect();

    let mut total_loss = 0.0;
    let branches = locals
        .iter()
        .enumerate()
        .map(|(k, loc)| {
            let vl = DVector::from_iterator(loc.nodes.len(), loc.nodes.iter().map(|nd| nd.map(|i| v_si[i]).unwrap_or(ZERO)));
            let il = &loc.y * &vl;
            let s_side = |range: std::ops::Range<usize>| range.map(|i| vl[i] * il[i].conj()).sum::<C64>();
            let s_from = s_side(0..loc.n_from);
            let s_to = s_side(loc.n_from..loc.nodes.len());
            let mut i_from_a: Vec<f64> = (0..loc.n_from).map(|i| il[i].norm()).collect();
            let mut i_to_a: Vec<f64> = (loc.n_from..loc.nodes.len()).map(|i| il[i].norm()).collect();
            if loc.nodes.is_empty() {
                // Vypnutý spínač: nulové proudy ve třech fázích (uživatelé indexují L1–L3).
                i_from_a = vec![0.0; 3];
                i_to_a = vec![0.0; 3];
            }
            let loss = (s_from + s_to).re / 1e6;
            total_loss += loss;
            let (i_n_a, i_pe_a) = match &net.branches[k].kind {
                BranchKind::Line(p) => {
                    let at = |idx: usize| il[idx].norm().max(il[loc.n_from + idx].norm());
                    let n_pos = p.neutral.map(|_| 3);
                    let pe_pos = p.pe.map(|_| 3 + p.neutral.is_some() as usize);
                    (n_pos.map(at), pe_pos.map(at))
                }
                // Trafo: uzel hvězdy NN je 4. uzel strany NN.
                // Nad 1 kV je hvězda NN uzemněná přímo, vodič N není.
                BranchKind::Transformer(t) => (if t.u_lv_kv <= 1.0 { i_to_a.get(3).copied() } else { None }, None),
                BranchKind::Reactor(_) | BranchKind::Switch(_) => (None, None),
            };
            let max_ph = i_from_a.iter().take(3).chain(i_to_a.iter().take(3)).copied().fold(0.0, f64::max);
            let loading_pct = match &net.branches[k].kind {
                BranchKind::Line(p) => p.i_max_a.map(|im| max_ph / im * 100.0),
                BranchKind::Reactor(p) => (p.in_a > 0.0).then(|| max_ph / p.in_a * 100.0),
                BranchKind::Switch(p) => (p.in_a > 0.0).then(|| max_ph / p.in_a * 100.0),
                BranchKind::Transformer(t) => {
                    let i_lv = t.s_mva * 1e6 / (3f64.sqrt() * t.u_lv_kv * 1e3);
                    let max_lv = i_to_a.iter().take(3).copied().fold(0.0, f64::max);
                    Some(max_lv / i_lv * 100.0)
                }
            };
            PhaseBranchResult {
                i_from_a,
                i_to_a,
                i_n_a,
                i_pe_a,
                p_from_mw: s_from.re / 1e6,
                q_from_mvar: s_from.im / 1e6,
                loss_mw: loss,
                loading_pct,
            }
        })
        .collect();

    // Výkon ze zdroje: I_zdroj = (Y·V) − injekce zátěží.
    let yv = &ypu * &v;
    let s_slack: C64 = (0..3)
        .map(|k| {
            let i = node(slack_bus, k);
            v[i] * (yv[i] - inj[i]).conj()
        })
        .sum::<C64>()
        * (net.base_mva / 3.0);

    Ok(PhaseLfResult {
        iterations,
        buses,
        branches,
        slack_p_mw: s_slack.re,
        slack_q_mvar: s_slack.im,
        total_loss_mw: total_loss,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{solve_load_flow, LfOptions};
    use ems_model::*;

    fn bus(name: &str, kv: f64, kind: BusKind, earth: Option<f64>) -> Bus {
        Bus { list: String::new(), name: name.into(), v_nom_kv: kv, kind, pos: [0.0, 0.0], earth_ohm: earth, bond_n_pe: false, sk_mva: None, rx: None, earthing: None }
    }
    const SLACK: BusKind = BusKind::Slack { v_pu: 1.0, angle_deg: 0.0 };

    /// Symetrická síť: fázový výpočet musí dát stejné velikosti napětí jako symetrický NR.
    #[test]
    fn balanced_matches_symmetric() {
        let mut net = Network::from_ron(include_str!("../../../examples/ukazka.ron")).unwrap();
        for l in &mut net.loads {
            l.conn = LoadConn::Wye;
        }
        let sym = solve_load_flow(&net, LfOptions::default()).unwrap();
        let abc = solve_phase_load_flow(&net, PhaseOptions::default()).unwrap();
        for (i, (s, p)) in sym.buses.iter().zip(&abc.buses).enumerate() {
            let u_nom = net.buses[i].v_nom_kv * 1e3 / 3f64.sqrt();
            for k in 0..3 {
                let vpu = p.u_ln_v[k] / u_nom;
                assert!((vpu - s.v_pu).abs() < 1e-6, "uzel {i} fáze {k}: {vpu} vs {}", s.v_pu);
            }
            assert!(p.vuf_pct < 1e-6);
        }
        assert!((sym.total_loss_mw - abc.total_loss_mw).abs() < 1e-6);
    }

    fn assert_abc_matches_nr(net: &Network) -> crate::LfResult {
        let sym = solve_load_flow(net, LfOptions::default()).unwrap();
        let abc = solve_phase_load_flow(net, PhaseOptions::default()).unwrap();
        for (i, (s, p)) in sym.buses.iter().zip(&abc.buses).enumerate() {
            let u_nom = net.buses[i].v_nom_kv * 1e3 / 3f64.sqrt();
            for k in 0..3 {
                let vpu = p.u_ln_v[k] / u_nom;
                assert!((vpu - s.v_pu).abs() < 1e-6, "uzel {i} fáze {k}: {vpu} vs {}", s.v_pu);
            }
        }
        assert!((sym.total_loss_mw - abc.total_loss_mw).abs() < 1e-6);
        // parazitní admitance ve fázovém modelu posouvá Q o ~1e-5 Mvar
        assert!((sym.slack_q_mvar - abc.slack_q_mvar).abs() < 1e-3);
        sym
    }

    fn balanced_example() -> Network {
        let mut net = Network::from_ron(include_str!("../../../examples/ukazka.ron")).unwrap();
        net.loads.iter_mut().for_each(|l| l.conn = LoadConn::Wye);
        net
    }

    #[test]
    fn pv_bus_holds_voltage_like_symmetric() {
        let mut net = balanced_example();
        // Rozvodna a trafostanice 22 kV: dva PV uzly = i vzájemná vazba regulátorů.
        let pv = [3, 4];
        for i in pv {
            net.buses[i].kind = BusKind::Pv { v_pu: 1.01 };
        }
        let r = assert_abc_matches_nr(&net);
        for i in pv {
            assert!((r.buses[i].v_pu - 1.01).abs() < 1e-8);
        }
    }

    #[test]
    fn tap_lowers_lv_voltage() {
        let mut net = balanced_example();
        let k = net.branches.iter().position(|b| matches!(b.kind, BranchKind::Transformer(_))).unwrap();
        let lv = net.branches[k].to;
        let u0 = assert_abc_matches_nr(&net).buses[lv].v_pu;
        if let BranchKind::Transformer(t) = &mut net.branches[k].kind {
            t.tap_pos = 2;
        }
        let u2 = assert_abc_matches_nr(&net).buses[lv].v_pu;
        assert!((u2 / u0 - 1.0 / 1.05).abs() < 0.01, "{u0} -> {u2}");
    }

    /// Ferrantiho jev i ve fázovém modelu.
    #[test]
    fn ferranti_phase() {
        let lp = LineParams { length_km: 1000.0, r_ohm_km: 0.03, x_ohm_km: 0.33, b_us_km: 3.5, ..Default::default() };
        let net = Network {
            name: "f".into(),
            base_mva: 100.0,
            f_hz: 50.0,
            buses: vec![bus("A", 400.0, SLACK, None), bus("B", 400.0, BusKind::Pq, None)],
            branches: vec![Branch { from_port: None, to_port: None, znacka: None, protection: None, name: "V".into(), from: 0, to: 1, kind: BranchKind::Line(lp.clone()) }],
            loads: vec![],
            gens: vec![],
            motory: vec![],
            podklad: None,
        };
        let r = solve_phase_load_flow(&net, PhaseOptions::default()).unwrap();
        let z = C64::new(lp.r_ohm_km, lp.x_ohm_km);
        let yy = C64::new(0.0, lp.b_us_km * 1e-6);
        let expected = 1.0 / ((z * yy).sqrt() * lp.length_km).cosh().norm();
        let u_nom = 400e3 / 3f64.sqrt();
        for k in 0..3 {
            assert!((r.buses[1].u_ln_v[k] / u_nom - expected).abs() < 1e-6);
        }
    }

    fn trafo_cable_net(load: Load, vg: VectorGroup) -> Network {
        Network {
            name: "nn".into(),
            base_mva: 1.0,
            f_hz: 50.0,
            buses: vec![
                bus("VN", 22.0, SLACK, None),
                bus("TS", 0.4, BusKind::Pq, Some(2.0)),
                bus("RD", 0.4, BusKind::Pq, None),
            ],
            branches: vec![
                Branch { from_port: None, to_port: None, znacka: None, protection: None,
                    name: "T".into(),
                    from: 0,
                    to: 1,
                    kind: BranchKind::Transformer(TrafoParams {
                        s_mva: 0.4,
                        u_hv_kv: 22.0,
                        u_lv_kv: 0.4,
                        uk_pct: 4.0,
                        pk_kw: 4.6,
                        vector_group: vg,
                        ..Default::default()
                    }),
                },
                Branch { from_port: None, to_port: None, znacka: None, protection: None,
                    name: "K".into(),
                    from: 1,
                    to: 2,
                    kind: BranchKind::Line(LineParams {
                        length_km: 0.1,
                        r_ohm_km: 1.15,
                        x_ohm_km: 0.08,
                        neutral: Some(NeutralParams { r_ohm_km: 1.15, x_ohm_km: 0.08 }),
                        i_max_a: Some(75.0),
                        ..Default::default()
                    }),
                },
            ],
            loads: vec![load],
            gens: vec![],
            motory: vec![],
            podklad: None,
        }
    }

    /// 1f zátěž na fázi A: proud N = proud A, fáze A padá nejvíc, vzniká nesymetrie.
    #[test]
    fn single_phase_load_returns_through_neutral() {
        let load = Load { name: "Z".into(), bus: 2, p_mw: 0.01, q_mvar: 0.0, conn: LoadConn::Phase(Ph::A), znacka: None, profil: Default::default() };
        let net = trafo_cable_net(load, VectorGroup::Dyn11);
        let r = solve_phase_load_flow(&net, PhaseOptions::default()).unwrap();
        let k = &r.branches[1];
        let (ia, ib, inn) = (k.i_from_a[0], k.i_from_a[1], k.i_from_a[3]);
        assert!(ia > 40.0, "Ia = {ia}");
        assert!(ib < 1e-3, "Ib = {ib}");
        assert!((inn - ia).abs() / ia < 1e-6, "In = {inn}, Ia = {ia}");
        let rd = &r.buses[2];
        assert!(rd.drop_pct[0] > rd.drop_pct[1] + 1.0);
        assert!(rd.vuf_pct > 0.1);
        // Úbytek A ≈ I·(R_L + R_N) — smyčka L–N
        let u_drop = 230.94 - rd.u_ln_v[0];
        assert!(u_drop > ia * 0.2 * 0.9, "úbytek {u_drop} V");
        // Bilance: zdroj = zátěž + ztráty
        assert!((r.slack_p_mw - 0.01 - r.total_loss_mw).abs() < 1e-7);
    }

    /// Dyn11: NN předbíhá VN o 30°, Dyn1 se zpožďuje o 30°.
    #[test]
    fn vector_group_phase_shift() {
        for (vg, shift) in [(VectorGroup::Dyn11, 30.0), (VectorGroup::Dyn1, -30.0), (VectorGroup::YNyn0, 0.0)] {
            let load = Load { name: "Z".into(), bus: 2, p_mw: 0.0, q_mvar: 0.0, conn: LoadConn::Wye, znacka: None, profil: Default::default() };
            let net = trafo_cable_net(load, vg);
            let r = solve_phase_load_flow(&net, PhaseOptions::default()).unwrap();
            let d = r.buses[1].angle_deg[0] - r.buses[0].angle_deg[0];
            assert!((d - shift).abs() < 1e-6, "{vg:?}: {d}");
            assert!((r.buses[1].u_ln_v[0] / 230.94 - 1.0).abs() < 1e-3);
        }
    }

    /// TN-S kabel + 1f zátěž L–N: PE bez proudu, N nese proud fáze.
    #[test]
    fn tns_pe_carries_no_load_current() {
        let load = Load { name: "Z".into(), bus: 2, p_mw: 0.01, q_mvar: 0.0, conn: LoadConn::Phase(Ph::A), znacka: None, profil: Default::default() };
        let mut net = trafo_cable_net(load, VectorGroup::Dyn11);
        net.buses[1].bond_n_pe = true;
        if let BranchKind::Line(p) = &mut net.branches[1].kind {
            p.pe = Some(NeutralParams { r_ohm_km: 1.15, x_ohm_km: 0.08 });
        }
        let r = solve_phase_load_flow(&net, PhaseOptions::default()).unwrap();
        let k = &r.branches[1];
        let ia = k.i_from_a[0];
        assert!(k.i_pe_a.unwrap() < 1e-6, "I_PE = {:?}", k.i_pe_a);
        assert!((k.i_n_a.unwrap() - ia).abs() / ia < 1e-6);
        assert!((k.neutral_a().unwrap() - ia).abs() / ia < 1e-6);
    }
}
