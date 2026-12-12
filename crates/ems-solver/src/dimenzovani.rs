//! Dimenzování a kontroly pro elektrikáře: jistič–kabel (ČSN 33 2000-4-43),
//! úbytek napětí a návrh kabelu z knihovny.

use ems_model::library::{cables, CableType};
use ems_model::{BranchKind, BusKind, Network};

use crate::phase::PhaseLfResult;

/// Mez úbytku napětí pro světelné obvody [%].
pub const MEZ_UBYTEK_SVETLO_PCT: f64 = 3.0;
/// Mez úbytku napětí pro ostatní obvody [%].
pub const MEZ_UBYTEK_OSTATNI_PCT: f64 = 5.0;
/// Účiník pro návrh kabelu.
pub const COS_PHI: f64 = 0.95;

/// Výsledek kontroly jedné větve.
#[derive(Debug, Clone)]
pub struct Nalez {
    pub vetev: usize,
    pub ok: bool,
    pub text: String,
}

/// Největší fázový proud větve z load flow [A].
pub fn ib_vetve(lf: &PhaseLfResult, k: usize) -> Option<f64> {
    let r = lf.branches.get(k)?;
    let m = |v: &[f64]| v.iter().take(3).copied().fold(0.0, f64::max);
    Some(m(&r.i_from_a).max(m(&r.i_to_a)))
}

/// Kontrola Ib ≤ In ≤ Iz a I2 = k·In ≤ 1,45·Iz.
pub fn kontrola_jistice_kabelu(net: &Network, lf: &PhaseLfResult) -> Vec<Nalez> {
    let mut out = Vec::new();
    for (k, br) in net.branches.iter().enumerate() {
        let (Some(pr), BranchKind::Line(p)) = (&br.protection, &br.kind) else { continue };
        let Some(iz) = p.i_max_a else { continue };
        let Some(ib) = ib_vetve(lf, k) else { continue };
        let in_a = pr.in_a;
        let i2 = pr.i2_factor() * in_a;
        let mut chyby = Vec::new();
        if ib > in_a {
            chyby.push(format!("Ib {ib:.1} A > In {in_a:.0} A"));
        }
        if in_a > iz {
            chyby.push(format!("In {in_a:.0} A > Iz {iz:.0} A"));
        }
        if i2 > 1.45 * iz {
            chyby.push(format!("I2 {i2:.0} A > 1,45·Iz {:.0} A", 1.45 * iz));
        }
        let ok = chyby.is_empty();
        let text = if ok {
            format!("{}: Ib {ib:.1} ≤ In {in_a:.0} ≤ Iz {iz:.0} A, I2 {i2:.0} ≤ {:.0} A – vyhovuje", br.name, 1.45 * iz)
        } else {
            format!("{}: {}", br.name, chyby.join("; "))
        };
        out.push(Nalez { vetev: k, ok, text });
    }
    out
}

/// Mez úbytku pro přípojnici: 3 % u světelných obvodů (zátěž s „svět“ v názvu), jinak 5 %.
pub fn mez_ubytku_pct(net: &Network, bus: usize) -> f64 {
    let svetlo = net.loads.iter().any(|l| l.bus == bus && l.name.to_lowercase().contains("svět"));
    if svetlo { MEZ_UBYTEK_SVETLO_PCT } else { MEZ_UBYTEK_OSTATNI_PCT }
}

/// Úbytek napětí [%] na každé přípojnici vůči napájení (přípojnice Slack).
pub fn ubytek_pct(net: &Network, lf: &PhaseLfResult) -> Vec<(usize, f64)> {
    let zdroj = net
        .buses
        .iter()
        .position(|b| matches!(b.kind, BusKind::Slack { .. }))
        .and_then(|s| lf.buses.get(s))
        .map(|b| b.worst_drop_pct())
        .unwrap_or(0.0);
    lf.buses.iter().enumerate().map(|(i, b)| (i, b.worst_drop_pct() - zdroj)).collect()
}

/// Nejmenší kabel s Iz ≥ Ib a úbytkem ≤ limit (ΔU% = √3·Ib·(R cosφ + X sinφ)·l / U · 100).
pub fn navrhni_kabel(
    ib_a: f64,
    delka_km: f64,
    un_kv: f64,
    max_ubytek_pct: f64,
    skupina: Option<&str>,
    has_pe: bool,
) -> Option<&'static CableType> {
    let sin = (1.0 - COS_PHI * COS_PHI).sqrt();
    cables()
        .iter()
        .filter(|c| skupina.is_none_or(|g| c.group == g))
        .filter(|c| (c.u_nom_kv - un_kv).abs() <= 0.1 * un_kv)
        .filter(|c| !has_pe || c.has_pe)
        .filter(|c| c.iz_a >= ib_a)
        .filter(|c| {
            let du = 3f64.sqrt() * ib_a * (c.r_ohm_km * COS_PHI + c.x_ohm_km * sin) * delka_km;
            du / (un_kv * 1e3) * 100.0 <= max_ubytek_pct
        })
        .min_by(|a, b| a.iz_a.total_cmp(&b.iz_a).then(a.r_ohm_km.total_cmp(&b.r_ohm_km)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::phase::{PhaseBranchResult, PhaseBusResult};
    use ems_model::Protection;

    fn bus_res(drop: f64) -> PhaseBusResult {
        PhaseBusResult {
            has_neutral: false,
            u_ln_v: [230.0; 3],
            angle_deg: [0.0; 3],
            u_ll_v: [400.0; 3],
            u_n_v: 0.0,
            drop_pct: [drop; 3],
            vuf_pct: 0.0,
        }
    }

    fn br_res(i: f64) -> PhaseBranchResult {
        PhaseBranchResult {
            i_from_a: vec![i, i * 0.9, i * 0.8],
            i_to_a: vec![i; 3],
            i_n_a: None,
            i_pe_a: None,
            p_from_mw: 0.0,
            q_from_mvar: 0.0,
            loss_mw: 0.0,
            loading_pct: None,
        }
    }

    fn lf(ibs: &[f64], drops: &[f64]) -> PhaseLfResult {
        PhaseLfResult {
            iterations: 1,
            buses: drops.iter().map(|&d| bus_res(d)).collect(),
            branches: ibs.iter().map(|&i| br_res(i)).collect(),
            slack_p_mw: 0.0,
            slack_q_mvar: 0.0,
            total_loss_mw: 0.0,
        }
    }

    fn sit(in_a: f64, iz: f64) -> Network {
        let mut n = Network::new_empty("t", 0.4);
        let cab = cables().iter().find(|c| c.u_nom_kv < 1.0).unwrap();
        let a = 0;
        let b = n.add_bus("B".into(), 0.4, [0.0, 0.0]);
        let mut line = cab.to_line(0.05);
        line.i_max_a = Some(iz);
        n.add_branch("K".into(), a, b, BranchKind::Line(line)).unwrap();
        n.branches[0].protection = Some(Protection::fuse_gg(in_a));
        n
    }

    #[test]
    fn jistic_kabel() {
        let n = sit(25.0, 32.0);
        assert!(kontrola_jistice_kabelu(&n, &lf(&[20.0], &[0.0, 1.0]))[0].ok);
        assert!(!kontrola_jistice_kabelu(&n, &lf(&[30.0], &[0.0, 1.0]))[0].ok); // Ib > In
        let n2 = sit(40.0, 32.0);
        assert!(!kontrola_jistice_kabelu(&n2, &lf(&[20.0], &[0.0, 1.0]))[0].ok); // In > Iz
        let n3 = sit(32.0, 24.0); // gG 32 A: I2 = 1,6·32 = 51,2 > 1,45·24 = 34,8
        assert!(!kontrola_jistice_kabelu(&n3, &lf(&[20.0], &[0.0, 1.0]))[0].ok);
    }

    #[test]
    fn ubytek() {
        let n = sit(25.0, 32.0);
        let u = ubytek_pct(&n, &lf(&[1.0], &[-1.0, -3.5]));
        assert_eq!(u[0].1, 0.0);
        assert!((u[1].1 - (-2.5)).abs() < 1e-9);
        assert!(MEZ_UBYTEK_SVETLO_PCT < MEZ_UBYTEK_OSTATNI_PCT);
        assert_eq!(mez_ubytku_pct(&n, 1), MEZ_UBYTEK_OSTATNI_PCT);
    }

    #[test]
    fn navrh() {
        let c = navrhni_kabel(20.0, 0.05, 0.4, 5.0, None, false).expect("kabel");
        assert!(c.iz_a >= 20.0);
        // delší trasa a větší proud → větší (nebo stejný) kabel
        let d = navrhni_kabel(20.0, 0.3, 0.4, 3.0, None, false).expect("kabel");
        assert!(d.iz_a >= c.iz_a);
        assert!(navrhni_kabel(1e6, 0.05, 0.4, 5.0, None, false).is_none());
        let g = navrhni_kabel(20.0, 0.05, 0.4, 5.0, Some("NN Al kabel"), false);
        assert!(g.is_none_or(|k| k.group == "NN Al kabel"));
        assert!(navrhni_kabel(20.0, 0.05, 0.4, 5.0, Some("neexistuje"), false).is_none());
    }
}
