//! Kontrola rozběhu asynchronních motorů: pokles napětí v místě motoru.

use ems_model::{Motor, Network, Rozbeh};
#[cfg(test)]
use ems_model::{BranchKind, LineParams};

use crate::shortcircuit::{c_factors, solve_short_circuit, ScOptions};

/// Nejvyšší přípustný pokles napětí při rozběhu [%].
pub const MEZ_POKLES_ROZBEH_PCT: f64 = 10.0;

/// Záběrný proud motoru podle způsobu rozběhu [A].
pub fn zaberny_proud_a(motor: &Motor) -> f64 {
    let in_a = motor.in_a();
    match motor.rozbeh {
        Rozbeh::Primy => motor.ia_in * in_a,
        Rozbeh::HvezdaTrojuhelnik => motor.ia_in * in_a / 3.0,
        // omezení nemůže být větší než přímý záběr
        Rozbeh::SoftStart(k) => k.min(motor.ia_in) * in_a,
        Rozbeh::Menic => in_a,
    }
}

/// Pokles napětí na přípojnici motoru při jeho rozběhu [%]:
/// ΔU ≈ |Zk·Ia| / Uf, Zk = c·Un / (√3·Ik3min) (Theveninova impedance sítě, nejslabší stav).
/// Při neúspěšném výpočtu zkratů (nebo bez napájení) vrací nekonečno.
pub fn pokles_pri_rozbehu(net: &Network, motor: &Motor) -> f64 {
    let Some(bus) = net.buses.get(motor.bus) else {
        return f64::INFINITY;
    };
    let Ok(sc) = solve_short_circuit(net, ScOptions::default()) else {
        return f64::INFINITY;
    };
    let ik_a = sc.buses[motor.bus].ik3_min_ka * 1e3;
    if !ik_a.is_finite() || ik_a <= 0.0 {
        return f64::INFINITY;
    }
    let un_v = bus.v_nom_kv * 1e3;
    let (_, c_min) = c_factors(bus.v_nom_kv);
    let zk = c_min * un_v / (3f64.sqrt() * ik_a);
    let uf = un_v / 3f64.sqrt();
    100.0 * zk * zaberny_proud_a(motor) / uf
}

/// Vyhovuje pokles napětí při rozběhu mezi?
pub fn rozbeh_ok(pokles_pct: f64) -> bool {
    pokles_pct <= MEZ_POKLES_ROZBEH_PCT
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sit(sk_mva: f64, p_kw: f64, rozbeh: Rozbeh) -> (Network, Motor) {
        let mut net = Network::new_empty("t", 0.4);
        net.buses[0].sk_mva = Some(sk_mva);
        // krátké vedení k přípojnici motoru (jinak je uzel izolovaný)
        let b = net.add_bus("M".into(), 0.4, [0.0, 0.0]);
        let line = LineParams { length_km: 0.001, r_ohm_km: 0.1, x_ohm_km: 0.08, ..Default::default() };
        net.add_branch("V".into(), 0, b, BranchKind::Line(line)).unwrap();
        let m = Motor {
            name: "M1".into(),
            bus: b,
            p_kw,
            un_kv: 0.4,
            cos_phi: 0.85,
            ucinnost: 0.93,
            ia_in: 7.5,
            cos_rozbeh: 0.3,
            rozbeh,
            znacka: None,
        };
        net.motory.push(m.clone());
        (net, m)
    }

    #[test]
    fn tvrda_sit_maly_pokles() {
        let (n, m) = sit(10.0, 22.0, Rozbeh::Primy);
        let d = pokles_pri_rozbehu(&n, &m);
        assert!(d > 0.5 && d < 4.0, "{d}");
        assert!(rozbeh_ok(d));
    }

    #[test]
    fn slaba_sit_prekroci_mez_a_ostatni_rozbehy_snizi() {
        let (n, m) = sit(1.0, 110.0, Rozbeh::Primy);
        let d = pokles_pri_rozbehu(&n, &m);
        assert!(!rozbeh_ok(d), "{d}");
        let (n, m) = sit(1.0, 110.0, Rozbeh::HvezdaTrojuhelnik);
        let dyd = pokles_pri_rozbehu(&n, &m);
        assert!((dyd - d / 3.0).abs() < 1e-9);
        let (n, m) = sit(1.0, 110.0, Rozbeh::Menic);
        assert!(pokles_pri_rozbehu(&n, &m) < dyd);
        let (n, m) = sit(1.0, 110.0, Rozbeh::SoftStart(3.0));
        assert!((pokles_pri_rozbehu(&n, &m) - d * 3.0 / 7.5).abs() < 1e-9);
    }

    #[test]
    fn motor_zatezuje_load_flow() {
        let (n, _) = sit(10.0, 22.0, Rozbeh::Primy);
        assert_eq!(n.all_loads().len(), 1);
        assert!(n.all_loads()[0].p_mw > 0.0236);
    }
}
