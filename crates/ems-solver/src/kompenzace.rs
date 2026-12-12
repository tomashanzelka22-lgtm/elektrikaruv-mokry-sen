//! Návrh kompenzace účiníku: potřebný jalový výkon, bilance uzlu, výběr baterie.

use ems_model::zdroje_lib::{self, KompenzaceType};
use ems_model::Network;

/// Potřebný kompenzační výkon Qc [kvar] = P·(tanφ1 − tanφ2); 0, když už je cos φ ≥ cíl.
pub fn potreba_kvar(p_kw: f64, q_kvar: f64, cos_cil: f64) -> f64 {
    if p_kw <= 0.0 || !(cos_cil > 0.0 && cos_cil <= 1.0) {
        return 0.0;
    }
    let cos_ted = p_kw / p_kw.hypot(q_kvar);
    if cos_ted >= cos_cil {
        return 0.0;
    }
    let tan_cil = (1.0 - cos_cil * cos_cil).sqrt() / cos_cil;
    (p_kw * (q_kvar / p_kw - tan_cil)).max(0.0)
}

/// Součet zátěží (P [kW], Q [kvar]) na přípojnici `bus`; `None` = celá síť.
pub fn bilance_uzlu(net: &Network, bus: Option<usize>) -> (f64, f64) {
    net.all_loads()
        .iter()
        .filter(|l| bus.is_none_or(|b| l.bus == b))
        .fold((0.0, 0.0), |(p, q), l| (p + l.p_mw * 1e3, q + l.q_mvar * 1e3))
}

/// Nejmenší kondenzátorová baterie s |Q| ≥ Qc a Un v toleranci ±10 %.
/// Když žádná není dostatečně velká, vrátí největší vyhovující; v tom případě je
/// jich potřeba víc (počet = ceil(Qc / |q|)). `None`, když není žádná pro dané Un.
pub fn navrhni_baterii(qc_kvar: f64, un_kv: f64) -> Option<&'static KompenzaceType> {
    let mut vhodne: Vec<&KompenzaceType> = zdroje_lib::kompenzace()
        .iter()
        .filter(|k| k.druh == "Kondenzátorová baterie" && k.q_mvar < 0.0)
        .filter(|k| (k.un_kv - un_kv).abs() <= 0.1 * un_kv)
        .collect();
    vhodne.sort_by(|a, b| b.q_mvar.partial_cmp(&a.q_mvar).unwrap()); // vzestupně podle |q|
    vhodne
        .iter()
        .find(|k| k.q_mvar.abs() * 1e3 >= qc_kvar)
        .or(vhodne.last())
        .copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qc_zakladni() {
        // P 100 kW, cos 0,8 (Q 75 kvar) -> 0,95: 100·(0,75 − 0,3287) = 42,1 kvar
        let qc = potreba_kvar(100.0, 75.0, 0.95);
        assert!((qc - 42.13).abs() < 0.1, "{qc}");
    }

    #[test]
    fn qc_uz_staci() {
        assert_eq!(potreba_kvar(100.0, 10.0, 0.95), 0.0);
        assert_eq!(potreba_kvar(0.0, 10.0, 0.95), 0.0);
    }

    #[test]
    fn bilance_a_baterie() {
        let net = Network { name: "t".into(), base_mva: 1.0, f_hz: 50.0, buses: vec![], branches: vec![], loads: vec![], gens: vec![], motory: vec![], podklad: None };
        assert_eq!(bilance_uzlu(&net, Some(0)), (0.0, 0.0));
        if let Some(b) = navrhni_baterii(1.0, 0.4) {
            assert!(b.q_mvar < 0.0 && (b.un_kv - 0.4).abs() <= 0.04);
        }
        assert!(navrhni_baterii(10.0, 123.0).is_none());
    }
}
