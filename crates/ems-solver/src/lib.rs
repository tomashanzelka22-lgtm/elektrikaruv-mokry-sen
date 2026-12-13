//! Výpočty nad sítí.
//! - `loadflow`: symetrický load flow (sousledná složka), Newton-Raphson.
//! - `phase`: fázový load flow abc + N, nesymetrie, skupiny spojení trafa.
//! - `shortcircuit`: zkraty ČSN EN 60909-0, smyčka, kontrola jističů.

use ems_model::{Branch, BranchKind, BusKind, Network};
use nalgebra::{DMatrix, DVector};
use num_complex::Complex64 as C64;

pub mod dimenzovani;
pub mod feasibility;
pub mod kompenzace;
pub mod loadflow;
pub mod rozbeh;
pub mod selektivita;
pub mod simulace;
pub mod phase;
pub mod shortcircuit;
pub use feasibility::{solve_phase_checked, LfReport};
pub use loadflow::{solve_load_flow, BranchResult, BusResult, LfOptions, LfResult};
pub use phase::{solve_phase_load_flow, PhaseBranchResult, PhaseBusResult, PhaseLfResult};
pub use shortcircuit::{solve_short_circuit, ProtectionCheck, ScBusResult, ScOptions, ScResult};

#[derive(Debug, thiserror::Error)]
pub enum SolveError {
    #[error(transparent)]
    Model(#[from] ems_model::ModelError),
    #[error("load flow nekonverguje po {0} iteracích (chyba {1:.3e} p.u.)")]
    NoConvergence(usize, f64),
    #[error("singulární matice: síť je rozpojená nebo plovoucí (chybí uzemnění?)")]
    Singular,
}

/// Převod odbočky na straně `from` (ostatní větve 1).
pub(crate) fn tap(br: &Branch) -> f64 {
    match &br.kind {
        BranchKind::Transformer(t) => t.tap_ratio(),
        _ => 1.0,
    }
}

/// Admitanční matice uzlů v per-unit.
pub fn build_ybus(net: &Network) -> DMatrix<C64> {
    let n = net.buses.len();
    let mut y = DMatrix::<C64>::zeros(n, n);
    for br in net.branches.iter().filter(|b| b.in_service()) {
        let pi = net.pi_pu(br);
        let ys = C64::new(1.0, 0.0) / pi.z;
        let (f, t) = (br.from, br.to);
        let a = tap(br);
        y[(f, f)] += (ys + pi.y_half) / (a * a);
        y[(t, t)] += ys + pi.y_half;
        y[(f, t)] -= ys / a;
        y[(t, f)] -= ys / a;
    }
    y
}

/// Počáteční odhad = napětí naprázdno: V_l = -Y_ll⁻¹ · Y_ls · V_s.
/// Flat start (1.0) u dlouhých vedení padá do triviálního řešení V = 0.
pub(crate) fn initial_voltages(net: &Network, ybus: &DMatrix<C64>) -> DVector<C64> {
    let mut v = flat_start(net);
    let slack = net.buses.iter().position(|b| matches!(b.kind, BusKind::Slack { .. }));
    let Some(s) = slack else { return v };
    let others: Vec<usize> = (0..net.buses.len()).filter(|&i| i != s).collect();
    let m = others.len();
    if m == 0 {
        return v;
    }
    let y_ll = DMatrix::from_fn(m, m, |r, c| ybus[(others[r], others[c])]);
    let rhs = DVector::from_fn(m, |r, _| -ybus[(others[r], s)] * v[s]);
    if let Some(sol) = y_ll.lu().solve(&rhs) {
        for (k, &i) in others.iter().enumerate() {
            if sol[k].norm().is_finite() && sol[k].norm() > 1e-6 {
                v[i] = match net.buses[i].kind {
                    BusKind::Pv { v_pu } => C64::from_polar(v_pu, sol[k].arg()),
                    _ => sol[k],
                };
            }
        }
    }
    v
}

fn flat_start(net: &Network) -> DVector<C64> {
    DVector::from_iterator(
        net.buses.len(),
        net.buses.iter().map(|b| match b.kind {
            BusKind::Slack { v_pu, angle_deg } => C64::from_polar(v_pu, angle_deg.to_radians()),
            BusKind::Pv { v_pu } => C64::new(v_pu, 0.0),
            BusKind::Pq => C64::new(1.0, 0.0),
        }),
    )
}
