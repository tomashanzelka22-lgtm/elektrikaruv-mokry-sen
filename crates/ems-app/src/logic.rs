//! Čistá logika editoru bez závislosti na egui (testovatelná).

use ems_model::library::TrafoType;
use ems_model::{BranchKind, LoadConn, Network, Ph, Port};
use crate::view::GRID;

/// Hodnoty IΔn proudových chráničů [mA].
pub const RCD_MA: [f64; 5] = [10.0, 30.0, 100.0, 300.0, 500.0];

/// Další fáze u jednofázové zátěže: L1 → L2 → L3 → L1. Ostatní zapojení se nemění (None).
pub fn next_phase(c: LoadConn) -> Option<LoadConn> {
    match c {
        LoadConn::Phase(Ph::A) => Some(LoadConn::Phase(Ph::B)),
        LoadConn::Phase(Ph::B) => Some(LoadConn::Phase(Ph::C)),
        LoadConn::Phase(Ph::C) => Some(LoadConn::Phase(Ph::A)),
        _ => None,
    }
}

/// Vedení je PEN: má N, nemá PE a oba konce jsou na NN (≤ 1 kV).
pub fn is_pen(has_n: bool, has_pe: bool, kv_from: f64, kv_to: f64) -> bool {
    has_n && !has_pe && kv_from <= 1.0 && kv_to <= 1.0
}

/// Uzel používá PE: vede k němu vedení s PE, nebo je v něm spojka N–PE.
pub fn bus_uses_pe(net: &Network, bus: usize) -> bool {
    net.buses.get(bus).is_some_and(|b| b.bond_n_pe)
        || net.branches.iter().any(|br| {
            (br.from == bus || br.to == bus)
                && matches!(&br.kind, BranchKind::Line(p) if p.pe.is_some())
        })
}

/// Vodorovné posuny `n` značek rovnoměrně rozložených na šířce `width` (vůči středu).
pub fn spread(n: usize, width: f32) -> Vec<f32> {
    (0..n)
        .map(|k| width * ((k as f32 + 0.5) / n as f32 - 0.5))
        .collect()
}

/// Druh spojení dvou přípojnic podle jmenovitých napětí.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ConnKind {
    Line,
    Trafo,
}

/// Napětí se shodují do 10 % (vůči většímu).
fn un_close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 0.1 * a.max(b)
}

/// Stejná napěťová hladina (do 10 %) → vedení, jinak transformátor.
pub fn connect_kind(un_a: f64, un_b: f64) -> ConnKind {
    if un_close(un_a, un_b) {
        ConnKind::Line
    } else {
        ConnKind::Trafo
    }
}

fn trafo_fits(t: &TrafoType, un_a: f64, un_b: f64) -> bool {
    let (hv, lv) = (t.params.u_hv_kv, t.params.u_lv_kv);
    (un_close(hv, un_a) && un_close(lv, un_b)) || (un_close(hv, un_b) && un_close(lv, un_a))
}

/// Trafo pro dvojici napětí: vybrané, pokud sedí (v libovolném pořadí), jinak první sedící z knihovny.
pub fn auto_trafo<'a>(un_a: f64, un_b: f64, picked: Option<&'a TrafoType>) -> Option<&'a TrafoType> {
    if let Some(t) = picked.filter(|t| trafo_fits(t, un_a, un_b)) {
        return Some(t);
    }
    ems_model::library::trafos().iter().find(|t| trafo_fits(t, un_a, un_b))
}

/// Trafo pro připojení k přípojnici o napětí `un`: vybrané, pokud jednou stranou sedí, jinak z knihovny
/// (přednost má trafo, jehož VN strana sedí = transformace dolů). Vrací (trafo, přípojnice je VN strana).
pub fn trafo_for_bus<'a>(un: f64, picked: Option<&'a TrafoType>) -> Option<(&'a TrafoType, bool)> {
    let side = |t: &TrafoType| {
        if un_close(t.params.u_hv_kv, un) {
            Some(true)
        } else if un_close(t.params.u_lv_kv, un) {
            Some(false)
        } else {
            None
        }
    };
    if let Some(t) = picked {
        if let Some(hv) = side(t) {
            return Some((t, hv));
        }
    }
    let lib = ems_model::library::trafos();
    lib.iter()
        .find(|t| un_close(t.params.u_hv_kv, un))
        .map(|t| (t, true))
        .or_else(|| lib.iter().find(|t| un_close(t.params.u_lv_kv, un)).map(|t| (t, false)))
}

/// Výchozí trafo pro vložení do prázdna: vybrané, jinak 22/0,4 kV 630 kVA.
pub fn default_trafo(picked: Option<&TrafoType>) -> &TrafoType {
    picked.unwrap_or_else(|| {
        let lib = ems_model::library::trafos();
        lib.iter().find(|t| t.name.contains("630 kVA uk4")).unwrap_or(&lib[0])
    })
}

/// Výchozí výkon nového zdroje [MW]: NN 10 kW (FVE), jinak 1 MW.
pub fn default_gen_mw(un_kv: f64) -> f64 {
    if un_kv <= 1.0 { 0.01 } else { 1.0 }
}

/// Vodorovný odstup středu portu od okraje přípojnice [px].
pub const PORT_GAP: f32 = 6.0;

/// Poloha portu přípojnice: `side` = -1 (vlevo) / +1 (vpravo), `half_w` = půl šířky přípojnice.
pub fn port_pos(center: [f32; 2], side: f32, half_w: f32) -> [f32; 2] {
    [center[0] + side * (half_w + PORT_GAP), center[1]]
}

/// Port → strana (-1 vlevo, +1 vpravo).
pub fn port_side(p: Port) -> f32 {
    match p {
        Port::Left => -1.0,
        Port::Right => 1.0,
    }
}

/// Strana → port.
pub fn side_port(side: f32) -> Port {
    if side < 0.0 { Port::Left } else { Port::Right }
}

/// Port přípojnice se středem v `x`, který je blíž bodu `other_x`.
pub fn nearest_port(x: f32, other_x: f32) -> Port {
    if other_x < x { Port::Left } else { Port::Right }
}

/// Bod připojení větve na přípojnici: port, nebo střed (None).
pub fn attach_point(center: [f32; 2], port: Option<Port>, half_w: f32) -> [f32; 2] {
    match port {
        Some(p) => port_pos(center, port_side(p), half_w),
        None => center,
    }
}

/// Nejbližší volné místo pro novou přípojnici vpravo od `p` (`half_w` = půl šířky přípojnice).
// shortcut: šířka přípojnice je v px obrazovky, při zoomu < 1 se mohou sousední vizuálně dotýkat.
pub fn free_spot(net: &Network, mut p: [f32; 2], half_w: f32, list: &str) -> [f32; 2] {
    let dx = 2.0 * (half_w + GRID); // vejdou se i porty
    for _ in 0..=net.buses.len() {
        if !net.buses.iter().any(|b| b.list == list && (b.pos[0] - p[0]).abs() < dx && (b.pos[1] - p[1]).abs() < 2.0 * GRID) {
            break;
        }
        p[0] += dx;
    }
    p
}

/// Názvy podlistů (bez hlavního): z přípojnic a z dosud prázdných, seřazené.
pub fn listy(net: &Network, prazdne: &[String]) -> Vec<String> {
    let v: std::collections::BTreeSet<&String> = net.buses.iter().map(|b| &b.list).chain(prazdne).filter(|l| !l.is_empty()).collect();
    v.into_iter().cloned().collect()
}

pub fn nazev_listu(l: &str) -> &str {
    if l.is_empty() {
        "Hlavní"
    } else {
        l
    }
}

/// Boční posun větve `k` mezi ostatními větvemi stejné dvojice přípojnic, v násobcích rozestupu
/// (0 = jediná). Znaménko platí pro normálu ve směru nižší → vyšší index přípojnice.
pub fn parallel_offset(net: &Network, k: usize) -> f32 {
    let pair = |i: usize| {
        let b = &net.branches[i];
        (b.from.min(b.to), b.from.max(b.to))
    };
    let same: Vec<usize> = (0..net.branches.len()).filter(|&i| pair(i) == pair(k)).collect();
    let idx = same.iter().position(|&i| i == k).unwrap_or(0);
    idx as f32 - (same.len() - 1) as f32 / 2.0
}

/// Jmenovité napětí přípojnice podle jmenovitého napětí prvku (kabel 0,6/1 kV → 0,4 kV, 24 kV → 22 kV).
pub fn bus_un(rated_kv: f64) -> f64 {
    match rated_kv {
        x if x <= 1.0 && (x - 0.69).abs() > 0.01 => 0.4,
        x if x == 12.0 => 10.0,
        x if x == 24.0 => 22.0,
        x if x == 36.0 => 35.0,
        x if x == 123.0 => 110.0,
        x if x == 420.0 => 400.0,
        x => x,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_spot_and_parallel() {
        let mut net = Network::new_empty("t", 0.4);
        let a = net.add_bus("A".into(), 0.4, [400.0, 0.0]);
        let p = free_spot(&net, [400.0, 0.0], 50.0, "");
        assert_eq!(free_spot(&net, [400.0, 0.0], 50.0, "RS1"), [400.0, 0.0]);
        assert_eq!(p, [540.0, 0.0]);
        let b = net.add_bus("B".into(), 0.4, p);
        assert_eq!(free_spot(&net, [400.0, 0.0], 50.0, ""), [680.0, 0.0]);
        assert_eq!(free_spot(&net, [400.0, 120.0], 50.0, ""), [400.0, 120.0]);
        let line = || BranchKind::Line(Default::default());
        let k1 = net.add_branch("K1".into(), a, b, line()).unwrap();
        assert_eq!(parallel_offset(&net, k1), 0.0);
        let k2 = net.add_branch("K2".into(), b, a, line()).unwrap();
        assert_eq!((parallel_offset(&net, k1), parallel_offset(&net, k2)), (-0.5, 0.5));
    }

    #[test]
    fn sheet_names() {
        let mut net = Network::new_empty("t", 0.4);
        let a = net.add_bus("A".into(), 0.4, [0.0, 0.0]);
        net.buses[a].list = "RS2".into();
        assert_eq!(listy(&net, &["RS1".into(), "RS2".into()]), ["RS1", "RS2"]);
        net.remove_bus(a).unwrap();
        assert!(listy(&net, &[]).is_empty());
    }

    #[test]
    fn rated_to_bus_voltage() {
        for (r, u) in [(1.0, 0.4), (0.6, 0.4), (0.23, 0.4), (0.4, 0.4), (0.69, 0.69), (24.0, 22.0), (22.0, 22.0), (6.3, 6.3), (110.0, 110.0)] {
            assert_eq!(bus_un(r), u);
        }
    }

    #[test]
    fn phase_cycles() {
        let a = LoadConn::Phase(Ph::A);
        let b = next_phase(a).unwrap();
        let c = next_phase(b).unwrap();
        assert_eq!(b, LoadConn::Phase(Ph::B));
        assert_eq!(c, LoadConn::Phase(Ph::C));
        assert_eq!(next_phase(c), Some(a));
        assert_eq!(next_phase(LoadConn::Wye), None);
        assert_eq!(next_phase(LoadConn::LineLine(Ph::A, Ph::B)), None);
    }

    #[test]
    fn pen_detection() {
        assert!(is_pen(true, false, 0.4, 0.4));
        assert!(!is_pen(true, true, 0.4, 0.4));
        assert!(!is_pen(false, false, 0.4, 0.4));
        assert!(!is_pen(true, false, 22.0, 0.4));
    }

    #[test]
    fn spread_is_centered() {
        assert!(spread(0, 100.0).is_empty());
        assert_eq!(spread(1, 100.0), vec![0.0]);
        let s = spread(2, 100.0);
        assert_eq!(s, vec![-25.0, 25.0]);
    }

    #[test]
    fn pe_usage() {
        let mut net = Network::new_empty("t", 0.4);
        let a = net.add_bus("A".into(), 0.4, [0.0, 0.0]);
        let b = net.add_bus("B".into(), 0.4, [0.0, 50.0]);
        assert!(!bus_uses_pe(&net, a));
        net.buses[b].bond_n_pe = true;
        assert!(bus_uses_pe(&net, b));
        assert!(!bus_uses_pe(&net, 99));
    }

    #[test]
    fn connect_kinds() {
        assert_eq!(connect_kind(0.4, 0.4), ConnKind::Line);
        assert_eq!(connect_kind(22.0, 22.0), ConnKind::Line);
        assert_eq!(connect_kind(0.4, 22.0), ConnKind::Trafo);
    }

    #[test]
    fn auto_trafo_pick() {
        for (a, b) in [(22.0, 0.4), (0.4, 22.0)] {
            let t = auto_trafo(a, b, None).unwrap();
            assert_eq!((t.params.u_hv_kv, t.params.u_lv_kv), (22.0, 0.4));
        }
        let t = auto_trafo(22.0, 110.0, None).unwrap();
        assert_eq!((t.params.u_hv_kv, t.params.u_lv_kv), (110.0, 22.0));
        assert!(auto_trafo(0.4, 400.0, None).is_none());
        // vybrané trafo má přednost, jen když sedí
        let p = ems_model::library::find_trafo("22/0,4 kV 630 kVA uk6").unwrap();
        assert_eq!(auto_trafo(0.4, 22.0, Some(p)).unwrap().name, p.name);
        assert_ne!(auto_trafo(22.0, 110.0, Some(p)).unwrap().name, p.name);
    }

    #[test]
    fn trafo_for_bus_sides() {
        let (t, hv) = trafo_for_bus(22.0, None).unwrap();
        assert!(hv && (t.params.u_hv_kv - 22.0).abs() < 1e-9);
        let (t, hv) = trafo_for_bus(0.4, None).unwrap();
        assert!(!hv && (t.params.u_lv_kv - 0.4).abs() < 1e-9);
        let (t, hv) = trafo_for_bus(110.0, None).unwrap();
        assert!(hv && (t.params.u_hv_kv - 110.0).abs() < 1e-9);
        assert!(trafo_for_bus(3.0, None).is_none());
        // vybrané trafo má přednost, když sedí
        let lib = ems_model::library::trafos();
        let p = lib.iter().find(|t| t.params.u_hv_kv == 110.0).unwrap();
        assert_eq!(trafo_for_bus(22.0, Some(p)).unwrap().0.name, p.name);
        assert!(!trafo_for_bus(22.0, Some(p)).unwrap().1);
        assert!(default_trafo(None).name.contains("630"));
        assert_eq!(default_gen_mw(0.4), 0.01);
    }

    #[test]
    fn attach_and_nearest() {
        assert_eq!(attach_point([10.0, 5.0], None, 50.0), [10.0, 5.0]);
        assert_eq!(attach_point([10.0, 5.0], Some(Port::Left), 50.0), [-46.0, 5.0]);
        assert_eq!(attach_point([10.0, 5.0], Some(Port::Right), 50.0), [66.0, 5.0]);
        assert_eq!(nearest_port(100.0, 20.0), Port::Left);
        assert_eq!(nearest_port(100.0, 300.0), Port::Right);
        assert_eq!(side_port(port_side(Port::Left)), Port::Left);
        assert_eq!(side_port(port_side(Port::Right)), Port::Right);
    }

    #[test]
    fn port_positions() {
        assert_eq!(port_pos([10.0, 5.0], -1.0, 50.0), [-46.0, 5.0]);
        assert_eq!(port_pos([10.0, 5.0], 1.0, 50.0), [66.0, 5.0]);
    }
}
