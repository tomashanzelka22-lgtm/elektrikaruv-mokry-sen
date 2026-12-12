//! Denní časová simulace: 96 čtvrthodin, každá fázovým load flow.
//! Zátěže a zdroje se násobí svým denním profilem (`ems_model::Profil`).

use crate::feasibility::solve_phase_checked;
use crate::phase::PhaseOptions;
use crate::SolveError;
use ems_model::Network;

pub const KROKU: usize = 96;

#[derive(Debug, Clone)]
pub struct KrokVysledek {
    pub ctvrthodina: usize,
    /// Nejnižší napětí L–N na přípojnicích [% jmenovitého].
    pub u_min_pct: f64,
    pub u_max_pct: f64,
    /// Zatížení větví [%] (None = bez jmenovité hodnoty).
    pub zatizeni_vetvi_pct: Vec<Option<f64>>,
    /// Výkon z napájení; záporné P = přetok do sítě.
    pub napajeni_p_mw: f64,
    pub napajeni_q_mvar: f64,
    /// Síť zátěž neunesla, výsledek je pro zmenšenou zátěž.
    pub omezeno: bool,
}

#[derive(Debug, Clone)]
pub struct VetevSouhrn {
    pub nazev: String,
    pub max_pct: Option<f64>,
    pub kdy: usize,
}

#[derive(Debug, Clone)]
pub struct Souhrn {
    pub nejhorsi_u_pct: f64,
    pub nejhorsi_u_kdy: usize,
    pub vetve: Vec<VetevSouhrn>,
    /// Odběr z napájení [kWh].
    pub odber_kwh: f64,
    /// Dodávka do napájení (přetok) [kWh].
    pub dodavka_kwh: f64,
}

pub fn simuluj_den(net: &Network) -> Result<Vec<KrokVysledek>, SolveError> {
    let mut out = Vec::with_capacity(KROKU);
    for k in 0..KROKU {
        let mut n = net.clone();
        for l in &mut n.loads {
            let f = l.profil.hodnota(k);
            l.p_mw *= f;
            l.q_mvar *= f;
        }
        for g in &mut n.gens {
            g.p_mw *= g.profil.hodnota(k);
        }
        let rep = solve_phase_checked(&n, PhaseOptions::default())?;
        let (mut umin, mut umax) = (f64::MAX, f64::MIN);
        for (b, r) in n.buses.iter().zip(&rep.result.buses) {
            let un = b.v_nom_kv * 1000.0 / 3f64.sqrt();
            if un <= 0.0 {
                continue;
            }
            for &u in r.u_ln_v.iter().filter(|u| **u > 1.0) {
                let p = u / un * 100.0;
                umin = umin.min(p);
                umax = umax.max(p);
            }
        }
        if umin > umax {
            umin = 100.0;
            umax = 100.0;
        }
        out.push(KrokVysledek {
            ctvrthodina: k,
            u_min_pct: umin,
            u_max_pct: umax,
            zatizeni_vetvi_pct: rep.result.branches.iter().map(|b| b.loading_pct).collect(),
            napajeni_p_mw: rep.result.slack_p_mw,
            napajeni_q_mvar: rep.result.slack_q_mvar,
            omezeno: rep.infeasible(),
        });
    }
    Ok(out)
}

pub fn souhrn(net: &Network, kroky: &[KrokVysledek]) -> Souhrn {
    let mut s = Souhrn { nejhorsi_u_pct: 100.0, nejhorsi_u_kdy: 0, vetve: vec![], odber_kwh: 0.0, dodavka_kwh: 0.0 };
    let mut nej = 0.0;
    for k in kroky {
        for u in [k.u_min_pct, k.u_max_pct] {
            if (u - 100.0).abs() > nej {
                nej = (u - 100.0).abs();
                s.nejhorsi_u_pct = u;
                s.nejhorsi_u_kdy = k.ctvrthodina;
            }
        }
        let kwh = k.napajeni_p_mw * 1000.0 * 0.25;
        if kwh >= 0.0 { s.odber_kwh += kwh } else { s.dodavka_kwh -= kwh }
    }
    for (i, br) in net.branches.iter().enumerate() {
        let mut v = VetevSouhrn { nazev: br.name.clone(), max_pct: None, kdy: 0 };
        for k in kroky {
            if let Some(Some(p)) = k.zatizeni_vetvi_pct.get(i) {
                if v.max_pct.is_none_or(|m| *p > m) {
                    v.max_pct = Some(*p);
                    v.kdy = k.ctvrthodina;
                }
            }
        }
        s.vetve.push(v);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ukazka_den() {
        let mut net = Network::from_ron(include_str!("../../../examples/ukazka.ron")).unwrap();
        for l in &mut net.loads {
            l.profil = ems_model::Profil::Domacnost;
        }
        let r = simuluj_den(&net).unwrap();
        assert_eq!(r.len(), 96);
        let s = souhrn(&net, &r);
        assert_eq!(s.vetve.len(), net.branches.len());
        assert!(s.odber_kwh > 0.0);
        // večerní špička je větší než noční odběr
        assert!(r[78].napajeni_p_mw > r[12].napajeni_p_mw);
    }
}
