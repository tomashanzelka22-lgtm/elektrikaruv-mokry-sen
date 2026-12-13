//! Load flow s kontrolou proveditelnosti: když síť zadanou zátěž neunese (napěťový kolaps,
//! výpočet nekonverguje), najde největší podíl zátěže, který ještě vychází, a vrátí výsledek
//! pro něj spolu s českými varováními.

use crate::phase::{solve_phase_load_flow, PhaseOptions};
use crate::{PhaseLfResult, SolveError};
use ems_model::Network;

/// Mez úbytku napětí pro varování [%] (ČSN EN 50160: ±10 %).
pub const DROP_LIMIT_PCT: f64 = 10.0;
/// Kolik kroků půlení intervalu při hledání meze zatížitelnosti.
const BISECT_STEPS: usize = 14;

#[derive(Debug, Clone)]
pub struct LfReport {
    pub result: PhaseLfResult,
    /// Podíl zadané zátěže, pro který výsledek platí (1.0 = celá zátěž).
    pub load_scale: f64,
    /// Celková zadaná zátěž [MW].
    pub load_mw: f64,
    /// Zátěž, kterou síť neunese (omezena byla jen ona). None = omezeny všechny zátěže.
    pub culprit: Option<usize>,
    /// Upozornění v češtině (prázdné = vše v mezích).
    pub warnings: Vec<String>,
}

impl LfReport {
    /// Síť zadanou zátěž neunese.
    pub fn infeasible(&self) -> bool {
        self.load_scale < 1.0
    }
}

/// Kopie sítě se zátěžemi vynásobenými `k` (zdroje beze změny).
/// `only` = násobí se jen tato zátěž, ostatní zůstanou.
pub fn scaled_loads(net: &Network, k: f64, only: Option<usize>) -> Network {
    let mut n = net.clone();
    for (i, l) in n.loads.iter_mut().enumerate() {
        if only.is_none_or(|j| j == i) {
            l.p_mw *= k;
            l.q_mvar *= k;
        }
    }
    n
}

/// Zátěž, po jejímž odebrání výpočet konverguje (zkouší od největší).
fn find_culprit(net: &Network, opt: PhaseOptions) -> Option<usize> {
    let mut idx: Vec<usize> = (0..net.loads.len()).collect();
    let s = |i: usize| net.loads[i].p_mw.hypot(net.loads[i].q_mvar);
    idx.sort_by(|a, b| s(*b).total_cmp(&s(*a)));
    idx.into_iter().find(|&i| solve_phase_load_flow(&scaled_loads(net, 0.0, Some(i)), opt).is_ok())
}

/// Procenta: u malých hodnot s desetinami.
fn pct(x: f64) -> String {
    let p = x * 100.0;
    if p < 1.0 {
        format!("{p:.3}")
    } else if p < 10.0 {
        format!("{p:.1}")
    } else {
        format!("{p:.0}")
    }
}

/// Load flow, který při neúspěchu nehlásí jen chybu, ale najde mez zatížitelnosti.
/// `Err` jen tehdy, když nevychází ani téměř nulová zátěž (chyba zapojení, ne přetížení).
pub fn solve_phase_checked(net: &Network, opt: PhaseOptions) -> Result<LfReport, SolveError> {
    let load_mw: f64 = net.loads.iter().map(|l| l.p_mw).sum();
    let mut culprit = None;
    let (result, scale) = match solve_phase_load_flow(net, opt) {
        Ok(r) => (r, 1.0),
        Err(SolveError::NoConvergence(..)) => {
            // Nejdřív hledej jednu zátěž, která za to může; jinak omez všechny.
            culprit = find_culprit(net, opt);
            // Půlení intervalu: lo vždy konverguje, hi ne.
            let mut lo = 0.0;
            let mut hi = 1.0;
            let mut best = solve_phase_load_flow(&scaled_loads(net, 0.0, culprit), opt)?;
            for _ in 0..BISECT_STEPS {
                let mid = 0.5 * (lo + hi);
                match solve_phase_load_flow(&scaled_loads(net, mid, culprit), opt) {
                    Ok(r) => {
                        lo = mid;
                        best = r;
                    }
                    Err(SolveError::NoConvergence(..)) => hi = mid,
                    Err(e) => return Err(e),
                }
            }
            (best, lo)
        }
        Err(e) => return Err(e),
    };

    let mut warnings = Vec::new();
    let dead = net.unenergized_buses();
    if !dead.is_empty() {
        let names: Vec<&str> = dead.iter().map(|&i| net.buses[i].name.as_str()).collect();
        let lost: Vec<&str> =
            net.loads.iter().filter(|l| dead.contains(&l.bus)).map(|l| l.name.as_str()).collect();
        let mut w = format!(
            "Bez napájení (rozpojeno vypnutým spínačem nebo bez větve ke zdroji): {}.",
            names.join(", ")
        );
        if !lost.is_empty() {
            w.push_str(&format!(" Zátěže bez napájení: {}.", lost.join(", ")));
        }
        warnings.push(w);
    }
    if scale < 1.0 {
        let worst = net
            .branches
            .iter()
            .zip(&result.branches)
            .filter_map(|(b, r)| r.loading_pct.map(|l| (b.name.as_str(), l)))
            .max_by(|a, b| a.1.total_cmp(&b.1));
        match culprit {
            Some(i) => {
                let l = &net.loads[i];
                let bus = &net.buses[l.bus].name;
                warnings.push(format!(
                    "Zátěž „{}“ ({:.3} MW na {bus}) je větší, než síť v tomto místě dokáže dodat: \
                     výpočet nekonverguje (napěťový kolaps). Unese se jen asi {:.4} MW ({} % této zátěže) – \
                     výsledky jsou zobrazeny pro tento stav (mez je odhadnutá opatrně, skutečná bývá o něco vyšší).",
                    l.name,
                    l.p_mw,
                    l.p_mw * scale,
                    pct(scale)
                ));
            }
            None => warnings.push(format!(
                "Celková zátěž {:.3} MW je větší, než síť dokáže dodat: výpočet nekonverguje (napěťový kolaps). \
                 Síť unese jen asi {} % ({:.3} MW) – výsledky jsou zobrazeny pro tento stav.",
                load_mw,
                pct(scale),
                load_mw * scale
            )),
        }
        if let Some((name, l)) = worst {
            warnings.push(format!("Nejslabší článek: {name} (zatížení {l:.0} % na mezi)."));
        }
    }

    // Přetížené větve.
    let mut over: Vec<(&str, f64)> = net
        .branches
        .iter()
        .zip(&result.branches)
        .filter_map(|(b, r)| r.loading_pct.filter(|l| *l > 100.0).map(|l| (b.name.as_str(), l)))
        .collect();
    over.sort_by(|a, b| b.1.total_cmp(&a.1));
    for (name, l) in over.iter().take(5) {
        warnings.push(format!("Přetížení: {name} {l:.0} % (Iz / Sn překročeno)."));
    }
    if over.len() > 5 {
        warnings.push(format!("… a dalších {} přetížených větví.", over.len() - 5));
    }

    // Napětí mimo ±10 %.
    let mut low: Vec<(&str, f64)> = net
        .buses
        .iter()
        .zip(&result.buses)
        .map(|(b, r)| (b.name.as_str(), r.worst_drop_pct()))
        .filter(|(_, d)| d.abs() > DROP_LIMIT_PCT)
        .collect();
    low.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));
    for (name, d) in low.iter().take(5) {
        let co = if *d > 0.0 { "klesá" } else { "stoupá" };
        warnings.push(format!("Napětí na {name} {co} o {:.1} % (mez ČSN EN 50160 ±10 %).", d.abs()));
    }
    if low.len() > 5 {
        warnings.push(format!("… a dalších {} uzlů mimo ±10 %.", low.len() - 5));
    }

    Ok(LfReport { result, load_scale: scale, load_mw, culprit, warnings })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shortcircuit::{solve_short_circuit, ScOptions};
    use ems_model::{Branch, BranchKind, Bus, BusKind, Load, ReactorParams, SwitchKind, SwitchParams};

    fn hv_bus(name: &str, kind: BusKind) -> Bus {
        Bus { list: String::new(), name: name.into(), v_nom_kv: 22.0, kind, pos: [0.0; 2], earth_ohm: None, bond_n_pe: false, sk_mva: None, rx: None, earthing: None }
    }

    fn hv_branch(name: &str, from: usize, to: usize, kind: BranchKind) -> Branch {
        Branch { name: name.into(), from, to, kind, protection: None, from_port: None, to_port: None, znacka: None }
    }

    /// Zdroj 22 kV (S''k 500 MVA) — [volitelná tlumivka] — spínač — zátěžový uzel.
    fn hv_net(reactor_x: Option<f64>, closed: bool) -> Network {
        let mut slack = hv_bus("Z", BusKind::Slack { v_pu: 1.0, angle_deg: 0.0 });
        slack.sk_mva = Some(500.0);
        let first = match reactor_x {
            Some(x) => BranchKind::Reactor(ReactorParams { r_ohm: 0.02, x_ohm: x, in_a: 630.0, un_kv: 22.0 }),
            // Bez tlumivky: krátké vedení (zanedbatelná impedance).
            None => BranchKind::Line(ems_model::LineParams { length_km: 0.001, r_ohm_km: 0.1, x_ohm_km: 0.1, ..Default::default() }),
        };
        let branches = vec![
            hv_branch("TL", 0, 1, first),
            hv_branch(
                "Q1",
                1,
                2,
                BranchKind::Switch(SwitchParams { kind: SwitchKind::CircuitBreaker, un_kv: 24.0, in_a: 630.0, icw_ka: 25.0, icn_ka: 25.0, closed }),
            ),
        ];
        let buses = vec![slack, hv_bus("M", BusKind::Pq), hv_bus("K", BusKind::Pq)];
        Network {
            name: "t".into(),
            base_mva: 10.0,
            f_hz: 50.0,
            buses,
            branches,
            loads: vec![Load { name: "L".into(), bus: 2, p_mw: 1.0, q_mvar: 0.3, conn: Default::default(), znacka: None, profil: Default::default() }],
            gens: vec![],
            motory: vec![],
            podklad: None,
        }
    }

    fn ik3_at_k(net: &Network) -> f64 {
        solve_short_circuit(net, ScOptions::default()).unwrap().buses[2].ik3_max_ka
    }

    #[test]
    fn reactor_lowers_short_circuit_current() {
        let without = ik3_at_k(&hv_net(None, true));
        let with = ik3_at_k(&hv_net(Some(2.0), true));
        assert!(with < without * 0.8, "{with} vs {without}");
        // Zdroj 500 MVA: ZQ ≈ 1,1·22²/500 = 1,06 Ω; s X = 2 Ω klesne Ik3 zhruba na třetinu.
        let zq: f64 = 1.1 * 22.0 * 22.0 / 500.0;
        let expected = 1.1 * 22.0 / 3f64.sqrt() / ((zq * 0.995 + 2.0).hypot(0.02 + 0.1 * zq));
        assert!((with - expected).abs() / expected < 0.05, "{with} vs {expected}");
    }

    #[test]
    fn closed_switch_is_a_short_and_open_one_disconnects() {
        // Zapnutý spínač nemění napětí ani proud: uzel K je na úrovni uzlu M.
        let r = solve_phase_checked(&hv_net(Some(2.0), true), PhaseOptions::default()).unwrap();
        assert!(r.warnings.iter().all(|w| !w.starts_with("Bez napájení")));
        let (um, uk) = (r.result.buses[1].u_ln_v[0], r.result.buses[2].u_ln_v[0]);
        assert!((um - uk).abs() / um < 1e-6, "{um} vs {uk}");
        assert!(r.result.branches[1].i_from_a[0] > 20.0);

        // Vypnutý: nulový proud, varování, výpočet nepadá.
        let net = hv_net(Some(2.0), false);
        let r = solve_phase_checked(&net, PhaseOptions::default()).unwrap();
        assert!(r.warnings.iter().any(|w| w.starts_with("Bez napájení") && w.contains('K') && w.contains('L')), "{:?}", r.warnings);
        assert!(r.result.branches[1].i_from_a.iter().all(|&i| i == 0.0));
        assert_eq!(net.unenergized_buses(), vec![2]);
    }

    #[test]
    fn open_switch_in_symmetric_and_sc_does_not_panic() {
        let net = hv_net(Some(2.0), false);
        // Symetrický load flow: ostrov bez zdroje dá chybu, ne pád.
        let _ = crate::solve_load_flow(&net, crate::LfOptions::default());
        // Zkrat: odpojený uzel nedostane zkratový proud, nic nepadá.
        let sc = solve_short_circuit(&net, ScOptions::default());
        if let Ok(sc) = sc {
            assert!(sc.buses[2].ik3_max_ka < 1e-3, "{}", sc.buses[2].ik3_max_ka);
        }
    }

    fn example() -> Network {
        Network::from_ron(include_str!("../../../examples/ukazka.ron")).unwrap()
    }

    #[test]
    fn normal_load_has_full_scale() {
        let r = solve_phase_checked(&example(), PhaseOptions::default()).unwrap();
        assert_eq!(r.load_scale, 1.0);
        assert!(!r.infeasible());
    }

    #[test]
    fn absurd_load_finds_limit_and_warns() {
        let mut net = example();
        let i = net.loads.len() - 1;
        net.loads[i].p_mw = 50.0; // 50 MW na NN zahradě
        assert!(solve_phase_load_flow(&net, PhaseOptions::default()).is_err());
        let r = solve_phase_checked(&net, PhaseOptions::default()).unwrap();
        assert!(r.infeasible());
        assert!(r.load_scale > 0.0 && r.load_scale < 0.1, "scale {}", r.load_scale);
        assert_eq!(r.culprit, Some(i));
        assert!(r.warnings[0].contains("nekonverguje"));
        assert!(r.warnings.iter().any(|w| w.starts_with("Nejslabší článek")));
    }

    #[test]
    fn overload_without_collapse_is_reported() {
        let mut net = example();
        // zátěž, která ještě vyjde, ale přetíží kabel / sníží napětí
        let i = net.loads.len() - 1;
        net.loads[i].p_mw *= 6.0;
        let r = solve_phase_checked(&net, PhaseOptions::default()).unwrap();
        assert_eq!(r.load_scale, 1.0);
        assert!(r.warnings.iter().any(|w| w.starts_with("Přetížení") || w.starts_with("Napětí")), "{:?}", r.warnings);
    }
}
