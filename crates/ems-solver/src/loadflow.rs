//! Newton-Raphson load flow. Vzorce Jacobiánu podle MATPOWER (dSbus_dV).

use crate::{build_ybus, initial_voltages, SolveError};
use ems_model::{BranchKind, BusKind, Network};
use nalgebra::{DMatrix, DVector};
use num_complex::Complex64 as C64;

#[derive(Debug, Clone, Copy)]
pub struct LfOptions {
    pub tol_pu: f64,
    pub max_iter: usize,
}

impl Default for LfOptions {
    fn default() -> Self {
        Self { tol_pu: 1e-9, max_iter: 30 }
    }
}

#[derive(Debug, Clone)]
pub struct BusResult {
    pub v_pu: f64,
    pub angle_deg: f64,
    pub v_kv: f64,
    /// Úbytek proti jmenovitému napětí [%]. Záporný = přepětí.
    pub drop_pct: f64,
}

#[derive(Debug, Clone)]
pub struct BranchResult {
    pub p_from_mw: f64,
    pub q_from_mvar: f64,
    pub p_to_mw: f64,
    pub q_to_mvar: f64,
    pub loss_mw: f64,
    pub i_from_a: f64,
    pub i_to_a: f64,
    /// Zatížení proti `i_max_a` [%].
    pub loading_pct: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct LfResult {
    pub iterations: usize,
    pub buses: Vec<BusResult>,
    pub branches: Vec<BranchResult>,
    pub slack_p_mw: f64,
    pub slack_q_mvar: f64,
    pub total_loss_mw: f64,
}

pub fn solve_load_flow(net: &Network, opt: LfOptions) -> Result<LfResult, SolveError> {
    net.validate()?;
    let n = net.buses.len();
    let base = net.base_mva;
    let ybus = build_ybus(net);
    let mut v = initial_voltages(net, &ybus);

    // Zadaný výkon v uzlech [p.u.]
    let mut s_spec = vec![C64::new(0.0, 0.0); n];
    for l in &net.all_loads() {
        s_spec[l.bus] -= C64::new(l.p_mw, l.q_mvar) / base;
    }
    for g in &net.gens {
        s_spec[g.bus] += C64::new(g.p_mw, 0.0) / base;
    }

    let pvpq: Vec<usize> = (0..n).filter(|&i| !matches!(net.buses[i].kind, BusKind::Slack { .. })).collect();
    let pq: Vec<usize> = (0..n).filter(|&i| matches!(net.buses[i].kind, BusKind::Pq)).collect();
    let (npv, npq) = (pvpq.len(), pq.len());
    let dim = npv + npq;

    let mut iterations = 0;
    loop {
        let i_bus = &ybus * &v;
        let s_calc: Vec<C64> = (0..n).map(|i| v[i] * i_bus[i].conj()).collect();

        let mut f = DVector::<f64>::zeros(dim);
        for (k, &i) in pvpq.iter().enumerate() {
            f[k] = s_calc[i].re - s_spec[i].re;
        }
        for (k, &i) in pq.iter().enumerate() {
            f[npv + k] = s_calc[i].im - s_spec[i].im;
        }
        let err = f.amax();
        if err < opt.tol_pu {
            break;
        }
        if iterations >= opt.max_iter {
            return Err(SolveError::NoConvergence(iterations, err));
        }
        iterations += 1;

        // dS/dθ a dS/d|V|
        let j = C64::new(0.0, 1.0);
        let vn: Vec<C64> = v.iter().map(|x| x / x.norm()).collect();
        let ds_da = |r: usize, c: usize| {
            let d = if r == c { i_bus[r] } else { C64::new(0.0, 0.0) };
            j * v[r] * (d - ybus[(r, c)] * v[c]).conj()
        };
        let ds_dm = |r: usize, c: usize| {
            let d = if r == c { i_bus[r].conj() * vn[c] } else { C64::new(0.0, 0.0) };
            v[r] * (ybus[(r, c)] * vn[c]).conj() + d
        };

        let mut jac = DMatrix::<f64>::zeros(dim, dim);
        for (a, &r) in pvpq.iter().enumerate() {
            for (b, &c) in pvpq.iter().enumerate() {
                jac[(a, b)] = ds_da(r, c).re;
            }
            for (b, &c) in pq.iter().enumerate() {
                jac[(a, npv + b)] = ds_dm(r, c).re;
            }
        }
        for (a, &r) in pq.iter().enumerate() {
            for (b, &c) in pvpq.iter().enumerate() {
                jac[(npv + a, b)] = ds_da(r, c).im;
            }
            for (b, &c) in pq.iter().enumerate() {
                jac[(npv + a, npv + b)] = ds_dm(r, c).im;
            }
        }

        let dx = jac.lu().solve(&(-f)).ok_or(SolveError::Singular)?;
        let mut va: Vec<f64> = v.iter().map(|x| x.arg()).collect();
        let mut vm: Vec<f64> = v.iter().map(|x| x.norm()).collect();
        for (k, &i) in pvpq.iter().enumerate() {
            va[i] += dx[k];
        }
        for (k, &i) in pq.iter().enumerate() {
            vm[i] += dx[npv + k];
        }
        for i in 0..n {
            v[i] = C64::from_polar(vm[i], va[i]);
        }
    }

    Ok(build_result(net, &ybus, &v, iterations))
}

fn build_result(net: &Network, ybus: &DMatrix<C64>, v: &DVector<C64>, iterations: usize) -> LfResult {
    let base = net.base_mva;
    let buses = net
        .buses
        .iter()
        .enumerate()
        .map(|(i, b)| BusResult {
            v_pu: v[i].norm(),
            angle_deg: v[i].arg().to_degrees(),
            v_kv: v[i].norm() * b.v_nom_kv,
            drop_pct: (1.0 - v[i].norm()) * 100.0,
        })
        .collect();

    let mut total_loss = 0.0;
    let branches = net
        .branches
        .iter()
        .map(|br| {
            if !br.in_service() {
                return BranchResult {
                    p_from_mw: 0.0,
                    q_from_mvar: 0.0,
                    p_to_mw: 0.0,
                    q_to_mvar: 0.0,
                    loss_mw: 0.0,
                    i_from_a: 0.0,
                    i_to_a: 0.0,
                    loading_pct: None,
                };
            }
            let pi = net.pi_pu(br);
            let ys = C64::new(1.0, 0.0) / pi.z;
            let (vf, vt) = (v[br.from], v[br.to]);
            let a = crate::tap(br);
            let i_f = ((vf / a - vt) * ys + vf / a * pi.y_half) / a;
            let i_t = (vt - vf / a) * ys + vt * pi.y_half;
            let s_f = vf * i_f.conj() * base;
            let s_t = vt * i_t.conj() * base;
            let i_from_a = i_f.norm() * net.i_base_a(br.from);
            let i_to_a = i_t.norm() * net.i_base_a(br.to);
            let loading_pct = match &br.kind {
                BranchKind::Line(p) => p.i_max_a.map(|m| i_from_a.max(i_to_a) / m * 100.0),
                BranchKind::Transformer(t) => Some(s_f.norm().max(s_t.norm()) / t.s_mva * 100.0),
                BranchKind::Reactor(p) => (p.in_a > 0.0).then(|| i_from_a.max(i_to_a) / p.in_a * 100.0),
                BranchKind::Switch(p) => (p.in_a > 0.0).then(|| i_from_a.max(i_to_a) / p.in_a * 100.0),
            };
            total_loss += s_f.re + s_t.re;
            BranchResult {
                p_from_mw: s_f.re,
                q_from_mvar: s_f.im,
                p_to_mw: s_t.re,
                q_to_mvar: s_t.im,
                loss_mw: s_f.re + s_t.re,
                i_from_a,
                i_to_a,
                loading_pct,
            }
        })
        .collect();

    let slack = net.buses.iter().position(|b| matches!(b.kind, BusKind::Slack { .. })).unwrap();
    let i_bus = ybus * v;
    let s_slack = v[slack] * i_bus[slack].conj() * base;

    LfResult {
        iterations,
        buses,
        branches,
        slack_p_mw: s_slack.re,
        slack_q_mvar: s_slack.im,
        total_loss_mw: total_loss,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ems_model::*;

    fn bus(name: &str, kv: f64, kind: BusKind) -> Bus {
        Bus { list: String::new(), name: name.into(), v_nom_kv: kv, kind, pos: [0.0, 0.0], earth_ohm: None, bond_n_pe: false, sk_mva: None, rx: None, earthing: None }
    }

    /// Vedení 400 kV, 1000 km, naprázdno. Analyticky: U2 = U1 / cosh(γl) (Ferrantiho jev).
    #[test]
    fn ferranti_long_line_matches_analytic() {
        let lp = LineParams { length_km: 1000.0, r_ohm_km: 0.03, x_ohm_km: 0.33, b_us_km: 3.5, ..Default::default() };
        let net = Network {
            name: "ferranti".into(),
            base_mva: 100.0,
            f_hz: 50.0,
            buses: vec![
                bus("A", 400.0, BusKind::Slack { v_pu: 1.0, angle_deg: 0.0 }),
                bus("B", 400.0, BusKind::Pq),
            ],
            branches: vec![Branch { from_port: None, to_port: None, znacka: None, protection: None, name: "V1".into(), from: 0, to: 1, kind: BranchKind::Line(lp.clone()) }],
            loads: vec![],
            gens: vec![],
            motory: vec![],
            podklad: None,
        };
        let r = solve_load_flow(&net, LfOptions::default()).unwrap();
        let z = C64::new(lp.r_ohm_km, lp.x_ohm_km);
        let y = C64::new(0.0, lp.b_us_km * 1e-6);
        let expected = 1.0 / ((z * y).sqrt() * lp.length_km).cosh().norm();
        assert!((r.buses[1].v_pu - expected).abs() < 1e-6, "{} vs {}", r.buses[1].v_pu, expected);
        assert!(r.buses[1].v_pu > 1.5, "Ferranti: konec vedení musí mít přepětí");
    }

    /// NN síť: výkon ze sítě = zátěž + ztráty.
    #[test]
    fn lv_network_power_balance() {
        let net = Network {
            name: "nn".into(),
            base_mva: 1.0,
            f_hz: 50.0,
            buses: vec![
                bus("VN", 22.0, BusKind::Slack { v_pu: 1.0, angle_deg: 0.0 }),
                bus("RH", 0.4, BusKind::Pq),
                bus("RD", 0.4, BusKind::Pq),
            ],
            branches: vec![
                Branch { from_port: None, to_port: None, znacka: None, protection: None,
                    name: "T1".into(),
                    from: 0,
                    to: 1,
                    kind: BranchKind::Transformer(TrafoParams { s_mva: 0.63, u_hv_kv: 22.0, u_lv_kv: 0.4, uk_pct: 6.0, pk_kw: 6.5, ..Default::default() }),
                },
                Branch { from_port: None, to_port: None, znacka: None, protection: None,
                    name: "K1".into(),
                    from: 1,
                    to: 2,
                    kind: BranchKind::Line(LineParams { length_km: 0.15, r_ohm_km: 0.387, x_ohm_km: 0.08, b_us_km: 0.0, i_max_a: Some(167.0), ..Default::default() }),
                },
            ],
            loads: vec![Load { name: "Z1".into(), bus: 2, p_mw: 0.08, q_mvar: 0.03, ..Default::default() }],
            gens: vec![],
            motory: vec![],
            podklad: None,
        };
        let r = solve_load_flow(&net, LfOptions::default()).unwrap();
        assert!((r.slack_p_mw - (0.08 + r.total_loss_mw)).abs() < 1e-9);
        assert!(r.buses[2].drop_pct > 0.0 && r.buses[2].drop_pct < 10.0);
    }
}
