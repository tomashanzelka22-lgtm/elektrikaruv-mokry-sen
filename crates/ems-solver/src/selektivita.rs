//! Selektivita ochran: pásma vypínacích charakteristik a kontrola dvojic ochran.
//!
//! POZOR: všechny křivky jsou jen PŘIBLIŽNÉ (tvar pásma odvozený z konvenčních
//! hodnot ČSN EN 60898 a orientační tabulky gG v `ems-model`). Pro reálný návrh
//! je nutné použít charakteristiky konkrétního výrobce. Proudy se porovnávají
//! bez přepočtu přes transformátory (stejný proud ve všech ochranách).

use ems_model::{BusKind, McbCurve, Network, ProtKind, Protection};

/// Log-log interpolace / extrapolace přímkou přes body (x1,y1), (x2,y2).
fn loglog(x: f64, (x1, y1): (f64, f64), (x2, y2): (f64, f64)) -> f64 {
    let k = (y2 / y1).ln() / (x2 / x1).ln();
    (y1.ln() + k * (x / x1).ln()).exp()
}

/// Log-log interpolace v tabulce bodů (x rostoucí), mimo rozsah extrapolace z krajních bodů.
fn tabulka(x: f64, p: &[(f64, f64)]) -> f64 {
    let n = p.len();
    let k = p.windows(2).position(|w| x <= w[1].0).unwrap_or(n - 2);
    loglog(x, p[k], p[k + 1])
}

/// Horní mez doby (t_max) gG pojistky při proudu I [A]; konvenční doba podle In.
fn gg_tmax(in_a: f64, i_a: f64, i2: f64) -> f64 {
    let (i5, i04) = Protection::fuse_gg(in_a).ia_pair();
    let t_konv = if in_a <= 63.0 {
        3600.0
    } else if in_a <= 160.0 {
        7200.0
    } else if in_a <= 250.0 {
        10800.0
    } else {
        14400.0
    };
    let body = [(i2 * in_a, t_konv), (i5, 5.0), (i04, 0.4)];
    tabulka(i_a, &body).max(0.002)
}

trait IaPair {
    fn ia_pair(&self) -> (f64, f64);
}
impl IaPair for Protection {
    /// (Ia pro 5 s, Ia pro 0,4 s) interpolací v `GG_TABLE`.
    fn ia_pair(&self) -> (f64, f64) {
        (self.ia_a(5.0), self.ia_a(0.4))
    }
}

/// Pásmo vypínacího času (t_min, t_max) [s] pro proud I [A]. None = ochrana určitě nevypne
/// (pod konvenčním neodpínacím proudem).
pub fn vypinaci_cas(p: &Protection, i_a: f64) -> Option<(f64, f64)> {
    if i_a <= 0.0 || p.in_a <= 0.0 {
        return None;
    }
    let m = i_a / p.in_a;
    match p.kind {
        ProtKind::Mcb(c) => {
            if m < 1.13 {
                return None;
            }
            let (lo, hi) = match c {
                McbCurve::B => (3.0, 5.0),
                McbCurve::C => (5.0, 10.0),
                McbCurve::D => (10.0, 20.0),
            };
            let t60 = if p.in_a <= 32.0 { 60.0 } else { 120.0 };
            // Horní mez: 1,45 In -> 1 h, 2,55 In -> t60, pak klesá k 0,01 s v horní mezi magnetiky.
            let tmax = if m >= hi {
                0.01
            } else if m <= 2.55 {
                if m <= 1.45 { 3600.0 } else { loglog(m, (1.45, 3600.0), (2.55, t60)) }
            } else {
                loglog(m, (2.55, t60), (hi, 0.01))
            };
            // Dolní mez: 1,13 In -> 1 h (nevypne), 2,55 In -> 1 s, pak klesá k 0,01 s v dolní mezi magnetiky.
            let tmin = if m >= lo {
                0.01
            } else if m <= 2.55 {
                if m <= 1.13 { 3600.0 } else { loglog(m, (1.13, 3600.0), (2.55, 1.0)) }
            } else {
                loglog(m, (2.55, 1.0), (lo, 0.01))
            };
            Some((tmin.min(tmax), tmax))
        }
        ProtKind::FuseGg => {
            let i2 = p.i2_factor();
            // Pod ~1,3 In (neodpínací proud) pojistka nevypne.
            if m < 1.3 {
                return None;
            }
            let tmax = gg_tmax(p.in_a, i_a, i2);
            // Rozptyl charakteristiky: nejrychlejší křivka odpovídá proudu o 25 % vyššímu.
            let tmin = gg_tmax(p.in_a, i_a * 1.25, i2);
            Some((tmin.min(tmax), tmax))
        }
    }
}

/// BFS od bilančních uzlů po zapnutých větvích: (vzdálenost uzlu, rodičovská větev).
/// Nedosažitelný uzel má vzdálenost `usize::MAX`.
pub fn vzdalenost_od_zdroje(net: &Network) -> (Vec<usize>, Vec<Option<usize>>) {
    let n = net.buses.len();
    let mut dist = vec![usize::MAX; n];
    let mut rodic: Vec<Option<usize>> = vec![None; n];
    let mut fronta = std::collections::VecDeque::new();
    for (i, b) in net.buses.iter().enumerate() {
        if matches!(b.kind, BusKind::Slack { .. }) {
            dist[i] = 0;
            fronta.push_back(i);
        }
    }
    while let Some(u) = fronta.pop_front() {
        for (k, br) in net.branches.iter().enumerate().filter(|(_, b)| b.in_service()) {
            let v = if br.from == u {
                br.to
            } else if br.to == u {
                br.from
            } else {
                continue;
            };
            if dist[v] == usize::MAX {
                dist[v] = dist[u] + 1;
                rodic[v] = Some(k);
                fronta.push_back(v);
            }
        }
    }
    (dist, rodic)
}

/// Větve s ochranou od dané větve (včetně) směrem k bilančnímu uzlu, od nejbližší k zdroji.
/// Vypnuté spínače se ignorují.
pub fn cesta_k_napajeni(net: &Network, vetev: usize) -> Vec<usize> {
    let n = net.buses.len();
    let (dist, rodic) = vzdalenost_od_zdroje(net);
    let Some(br) = net.branches.get(vetev) else { return vec![] };
    let mut vysl = Vec::new();
    if br.protection.is_some() {
        vysl.push(vetev);
    }
    // Napájecí konec větve = ten blíž ke zdroji.
    let mut uzel = if dist[br.to] < dist[br.from] { br.to } else { br.from };
    let mut hlidac = 0;
    while let Some(pb) = rodic[uzel] {
        if pb != vetev && net.branches[pb].protection.is_some() {
            vysl.push(pb);
        }
        let b = &net.branches[pb];
        uzel = if b.from == uzel { b.to } else { b.from };
        hlidac += 1;
        if hlidac > n {
            break;
        }
    }
    vysl
}

/// Selektivita nadřazené a podřazené ochrany do `ik_max_a`. Vrací (selektivní, mezní proud
/// prvního porušení). Selektivní, když pro každý proud od In podřazené do ik_max je
/// t_min nadřazené > t_max podřazené.
pub fn selektivni(nadrazena: &Protection, podrazena: &Protection, ik_max_a: f64) -> (bool, Option<f64>) {
    let od = podrazena.in_a;
    if ik_max_a <= od {
        return (true, None);
    }
    const N: usize = 600;
    for k in 0..=N {
        let i = od * (ik_max_a / od).powf(k as f64 / N as f64);
        let Some((_, tmax_p)) = vypinaci_cas(podrazena, i) else { continue };
        let Some((tmin_n, _)) = vypinaci_cas(nadrazena, i) else { continue };
        if tmin_n <= tmax_p {
            return (false, Some(i));
        }
    }
    (true, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ems_model::Protection;

    fn mcb(c: McbCurve, in_a: f64) -> Protection {
        Protection { kind: ProtKind::Mcb(c), in_a, icn_ka: 10.0, rcd_ma: None }
    }

    #[test]
    fn jistic_pasmo() {
        let c16 = mcb(McbCurve::C, 16.0);
        assert!(vypinaci_cas(&c16, 16.0).is_none());
        let (_, tmax) = vypinaci_cas(&c16, 1.45 * 16.0).unwrap();
        assert!((tmax - 3600.0).abs() < 1.0);
        let (tmin, tmax) = vypinaci_cas(&c16, 2.55 * 16.0).unwrap();
        assert!((tmin - 1.0).abs() < 0.01 && (tmax - 60.0).abs() < 0.1);
        assert_eq!(vypinaci_cas(&c16, 1000.0), Some((0.01, 0.01)));
    }

    #[test]
    fn c16_pod_gg63() {
        let (ok, lim) = selektivni(&Protection::fuse_gg(63.0), &mcb(McbCurve::C, 16.0), 500.0);
        assert!(ok && lim.is_none());
        let (ok, lim) = selektivni(&Protection::fuse_gg(63.0), &mcb(McbCurve::C, 16.0), 20000.0);
        assert!(!ok);
        let l = lim.unwrap();
        assert!(l > 200.0 && l < 5000.0, "mez {l}");
    }

    #[test]
    fn b16_pod_c16_neni() {
        let (ok, lim) = selektivni(&mcb(McbCurve::C, 16.0), &mcb(McbCurve::B, 16.0), 3000.0);
        assert!(!ok && lim.is_some());
    }

    #[test]
    fn cesta_ukazka() {
        let net = Network::from_ron(include_str!("../../../examples/ukazka.ron")).unwrap();
        let idx = |n: &str| net.branches.iter().position(|b| b.name.starts_with(n)).unwrap();
        let cyky = idx("CYKY 5x16");
        let nayy = idx("NAYY");
        assert_eq!(cesta_k_napajeni(&net, cyky), vec![cyky, nayy]);
        assert_eq!(cesta_k_napajeni(&net, nayy), vec![nayy]);
    }
}
