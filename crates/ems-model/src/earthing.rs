//! Typy sítí podle uzemnění (ČSN 33 2000-1, -4-41): TN-C, TN-S, TN-C-S, TT, IT.

use crate::{BranchKind, BusId, EditError, LoadConn, Network, NeutralParams};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EarthingSystem {
    TnC,
    TnS,
    TnCS,
    TT,
    IT,
}

impl EarthingSystem {
    pub const ALL: [EarthingSystem; 5] = [
        EarthingSystem::TnC,
        EarthingSystem::TnS,
        EarthingSystem::TnCS,
        EarthingSystem::TT,
        EarthingSystem::IT,
    ];

    pub fn label(self) -> &'static str {
        match self {
            EarthingSystem::TnC => "TN-C",
            EarthingSystem::TnS => "TN-S",
            EarthingSystem::TnCS => "TN-C-S",
            EarthingSystem::TT => "TT",
            EarthingSystem::IT => "IT",
        }
    }

    /// Jedna věta česky: jak je soustava zapojená a čím se chrání.
    pub fn describe(self) -> &'static str {
        match self {
            EarthingSystem::TnC => "TN-C: střední a ochranný vodič jsou společný PEN po celé síti, ochrana odpojením nadproudovým jističem nebo pojistkou.",
            EarthingSystem::TnS => "TN-S: střední vodič N a ochranný vodič PE jsou odděleny od zdroje, ochrana odpojením nadproudovým jističem nebo pojistkou (případně RCD).",
            EarthingSystem::TnCS => "TN-C-S: PEN vede od zdroje po rozdělení, za ním jsou N a PE odděleny; ochrana odpojením nadproudovým jističem nebo pojistkou.",
            EarthingSystem::TT => "TT: zdroj je uzemněn zvlášť (RB) a neživé části spotřebitele vlastním uzemněním (RA); ochrana proudovým chráničem (RA·IΔn ≤ 50 V).",
            EarthingSystem::IT => "IT: zdroj je izolovaný od země, neživé části jsou uzemněny (RA); první porucha nevypíná, hlídá ji kontrola izolace (IMD).",
        }
    }
}

/// Parametry pro automatické nastavení soustavy.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EarthingParams {
    /// Uzemnění zdroje (provozní uzemnění) RB [Ω]. U IT ignorováno (izolovaný uzel).
    pub rb_ohm: f64,
    /// Uzemnění neživých částí u spotřebitele RA [Ω] (TT, IT).
    pub ra_ohm: f64,
    /// Místo rozdělení PEN pro TN-C-S (uzel). None = první uzel za zdrojem.
    pub split_bus: Option<BusId>,
}

impl Default for EarthingParams {
    fn default() -> Self {
        Self {
            rb_ohm: 2.0,
            ra_ohm: 30.0,
            split_bus: None,
        }
    }
}

/// Větev galvanicky propojuje uzly: vedení, tlumivka a zapnutý spínač (trafo ne).
fn conducts(b: &crate::Branch) -> bool {
    match &b.kind {
        BranchKind::Line(_) | BranchKind::Reactor(_) => true,
        BranchKind::Switch(_) => b.in_service(),
        BranchKind::Transformer(_) => false,
    }
}

impl Network {
    /// Uzly galvanicky spojené s `bus` (přes vedení, tlumivku a zapnutý spínač; trafo odděluje), včetně `bus`.
    /// Pořadí = BFS od `bus` (nejbližší první).
    pub fn galvanic_island(&self, bus: BusId) -> Vec<BusId> {
        let n = self.buses.len();
        if bus >= n {
            return Vec::new();
        }
        let mut seen = vec![false; n];
        seen[bus] = true;
        let mut out = vec![bus];
        let mut q = VecDeque::from([bus]);
        while let Some(u) = q.pop_front() {
            for br in self
                .branches
                .iter()
                .filter(|b| conducts(b))
            {
                let v = if br.from == u {
                    br.to
                } else if br.to == u {
                    br.from
                } else {
                    continue;
                };
                if v < n && !seen[v] {
                    seen[v] = true;
                    out.push(v);
                    q.push_back(v);
                }
            }
        }
        out
    }

    /// Nastaví celý galvanický ostrov napájený z `source_bus` (NN strana trafa) na danou soustavu:
    /// uzemnění, spojky N–PE, vodiče N/PE kabelů a `Bus::earthing` na zdroji.
    /// Vrací česky popsané změny pro stavový řádek.
    pub fn apply_earthing(
        &mut self,
        source_bus: BusId,
        sys: EarthingSystem,
        params: EarthingParams,
    ) -> Result<Vec<String>, EditError> {
        if source_bus >= self.buses.len() {
            return Err(EditError::NoBus(source_bus));
        }
        if self.buses[source_bus].v_nom_kv > 1.0 {
            return Err(EditError::VoltageMismatch(
                "typ sítě lze nastavit jen pro NN (do 1 kV)".into(),
            ));
        }
        let island = self.galvanic_island(source_bus);
        let in_island = |b: BusId| island.contains(&b);
        let line_ids: Vec<usize> = (0..self.branches.len())
            .filter(|&k| {
                conducts(&self.branches[k])
                    && in_island(self.branches[k].from)
            })
            .collect();

        // BFS strom od zdroje: parent[bus] = index vedení, kterým se do uzlu došlo.
        let mut parent: Vec<Option<usize>> = vec![None; self.buses.len()];
        let mut seen = vec![false; self.buses.len()];
        seen[source_bus] = true;
        let mut order = vec![source_bus];
        let mut q = VecDeque::from([source_bus]);
        while let Some(u) = q.pop_front() {
            for &k in &line_ids {
                let br = &self.branches[k];
                let v = if br.from == u {
                    br.to
                } else if br.to == u {
                    br.from
                } else {
                    continue;
                };
                if !seen[v] {
                    seen[v] = true;
                    parent[v] = Some(k);
                    order.push(v);
                    q.push_back(v);
                }
            }
        }
        let split = params
            .split_bus
            .filter(|&b| in_island(b))
            .unwrap_or_else(|| order.get(1).copied().unwrap_or(source_bus));
        // Vedení na cestě zdroj → split = "před" rozdělením (upstream).
        let mut upstream: Vec<usize> = Vec::new();
        let mut cur = split;
        while let Some(k) = parent[cur] {
            upstream.push(k);
            let br = &self.branches[k];
            cur = if br.to == cur { br.from } else { br.to };
        }

        let mut log = Vec::new();
        let sname = self.buses[source_bus].name.clone();
        let split_name = self.buses[split].name.clone();
        let (rb, ra) = (params.rb_ohm, params.ra_ohm);

        // Vodiče kabelů.
        for &k in &line_ids {
            let up = upstream.contains(&k);
            let (want_n, want_pe) = match sys {
                EarthingSystem::TnC => (true, false),
                EarthingSystem::TnS => (true, true),
                EarthingSystem::TnCS | EarthingSystem::TT => (true, !up),
                EarthingSystem::IT => (false, true),
            };
            if let BranchKind::Line(p) = &mut self.branches[k].kind {
                let ph = NeutralParams {
                    r_ohm_km: p.r_ohm_km,
                    x_ohm_km: p.x_ohm_km,
                };
                let mut parts = Vec::new();
                if want_n && p.neutral.is_none() {
                    p.neutral = Some(ph);
                    parts.push(if want_pe {
                        "doplněn N"
                    } else {
                        "doplněn PEN"
                    });
                }
                if !want_n && p.neutral.is_some() {
                    p.neutral = None;
                    parts.push("odebrán N");
                }
                if want_pe && p.pe.is_none() {
                    p.pe = Some(ph);
                    parts.push("doplněn PE");
                }
                if !want_pe && p.pe.is_some() {
                    p.pe = None;
                    parts.push("odebrán PE");
                }
                if !parts.is_empty() {
                    log.push(format!(
                        "Vedení '{}': {}.",
                        self.branches[k].name,
                        parts.join(", ")
                    ));
                }
            }
        }

        // Uzemnění a spojky.
        for &b in &island {
            let is_src = b == source_bus;
            let is_split = b == split;
            let (earth, bond): (Option<f64>, bool) = match sys {
                EarthingSystem::TnC => (
                    if is_src {
                        Some(rb)
                    } else {
                        self.buses[b].earth_ohm
                    },
                    false,
                ),
                EarthingSystem::TnS => (
                    if is_src {
                        Some(rb)
                    } else {
                        self.buses[b].earth_ohm
                    },
                    is_src,
                ),
                EarthingSystem::TnCS => (
                    if is_src {
                        Some(rb)
                    } else {
                        self.buses[b].earth_ohm
                    },
                    is_split,
                ),
                EarthingSystem::TT => (
                    if is_src {
                        Some(rb)
                    } else if is_split {
                        Some(ra)
                    } else {
                        None
                    },
                    false,
                ),
                EarthingSystem::IT => (if is_split { Some(ra) } else { None }, false),
            };
            let bus = &mut self.buses[b];
            if bus.earth_ohm != earth {
                match earth {
                    Some(r) => log.push(format!("Uzel '{}': uzemnění {r:.1} Ω.", bus.name)),
                    None => log.push(format!("Uzel '{}': uzemnění zrušeno.", bus.name)),
                }
                bus.earth_ohm = earth;
            }
            if bus.bond_n_pe != bond {
                log.push(format!(
                    "Uzel '{}': spojka N–PE {}.",
                    bus.name,
                    if bond { "zapnuta" } else { "vypnuta" }
                ));
                bus.bond_n_pe = bond;
            }
            bus.earthing = if is_src { Some(sys) } else { None };
        }
        log.insert(0, format!("Zdroj '{sname}': soustava {}.", sys.label()));
        if matches!(
            sys,
            EarthingSystem::TnCS | EarthingSystem::TT | EarthingSystem::IT
        ) {
            log.push(format!(
                "Místo rozdělení / uzemnění spotřebitele: '{split_name}'."
            ));
        }
        if sys == EarthingSystem::IT {
            let n_loads = self
                .loads
                .iter()
                .filter(|l| {
                    in_island(l.bus) && matches!(l.conn, LoadConn::Wye | LoadConn::Phase(_))
                })
                .count();
            if n_loads > 0 {
                log.push(format!(
                    "Pozor: IT nemá vodič N – {n_loads} zátěží (Wye/fáze–N) se počítá jinak: Wye automaticky jako trojúhelník, 1f zátěže jako fáze–zem."
                ));
            }
        }
        Ok(log)
    }

    /// Soustava ostrova, do kterého patří `bus`: z `Bus::earthing` zdroje ostrova,
    /// jinak odhad z konfigurace (PEN/PE, spojky, uzemnění). None = VN/VVN nebo nelze určit.
    pub fn detect_earthing(&self, bus: BusId) -> Option<EarthingSystem> {
        if bus >= self.buses.len() || self.buses[bus].v_nom_kv > 1.0 {
            return None;
        }
        let island = self.galvanic_island(bus);
        if let Some(s) = island.iter().find_map(|&b| self.buses[b].earthing) {
            return Some(s);
        }
        let lines: Vec<&crate::LineParams> = self
            .branches
            .iter()
            .filter(|br| island.contains(&br.from) && island.contains(&br.to))
            .filter_map(|br| {
                if let BranchKind::Line(p) = &br.kind {
                    Some(p)
                } else {
                    None
                }
            })
            .collect();
        let pe_used = |b: BusId| {
            self.branches.iter().any(|br| {
                (br.from == b || br.to == b)
                    && matches!(&br.kind, BranchKind::Line(p) if p.pe.is_some())
            })
        };
        let any_earth = island.iter().any(|&b| self.buses[b].earth_ohm.is_some());
        if !lines.iter().any(|p| p.pe.is_some()) {
            return Some(if any_earth {
                EarthingSystem::TnC
            } else {
                EarthingSystem::IT
            });
        }
        // Zdroj = uzel ostrova s trafem (NN strana), jinak první.
        let source = island
            .iter()
            .copied()
            .find(|&b| {
                self.branches
                    .iter()
                    .any(|br| br.to == b && matches!(br.kind, BranchKind::Transformer(_)))
            })
            .unwrap_or(island[0]);
        if self.buses[source].bond_n_pe {
            return Some(EarthingSystem::TnS);
        }
        if island.iter().any(|&b| self.buses[b].bond_n_pe) {
            return Some(EarthingSystem::TnCS);
        }
        let earth_n = island
            .iter()
            .any(|&b| self.buses[b].earth_ohm.is_some() && !pe_used(b));
        let earth_pe = island
            .iter()
            .any(|&b| self.buses[b].earth_ohm.is_some() && pe_used(b));
        if earth_n && earth_pe {
            Some(EarthingSystem::TT)
        } else if !earth_n {
            Some(EarthingSystem::IT)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::*;

    fn bus(name: &str, kv: f64, kind: BusKind) -> Bus {
        Bus {
            list: String::new(),
            name: name.into(),
            v_nom_kv: kv,
            kind,
            pos: [0.0, 0.0],
            earth_ohm: None,
            bond_n_pe: false,
            sk_mva: None,
            rx: None,
            earthing: None,
        }
    }

    fn line(name: &str, from: usize, to: usize) -> Branch {
        Branch { from_port: None, to_port: None, znacka: None,
            name: name.into(),
            from,
            to,
            kind: BranchKind::Line(LineParams {
                length_km: 0.1,
                r_ohm_km: 0.3,
                x_ohm_km: 0.08,
                i_max_a: Some(100.0),
                ..Default::default()
            }),
            protection: None,
        }
    }

    /// VN(0) -T- TS(1) - B1(2) - B2(3)
    fn small() -> Network {
        let mut n = Network::new_empty("t", 22.0);
        n.buses = vec![
            bus(
                "VN",
                22.0,
                BusKind::Slack {
                    v_pu: 1.0,
                    angle_deg: 0.0,
                },
            ),
            bus("TS", 0.4, BusKind::Pq),
            bus("B1", 0.4, BusKind::Pq),
            bus("B2", 0.4, BusKind::Pq),
        ];
        n.buses[0].sk_mva = Some(500.0);
        n.branches = vec![
            Branch { from_port: None, to_port: None, znacka: None,
                name: "T".into(),
                from: 0,
                to: 1,
                kind: BranchKind::Transformer(TrafoParams {
                    s_mva: 0.63,
                    u_hv_kv: 22.0,
                    u_lv_kv: 0.4,
                    uk_pct: 6.0,
                    pk_kw: 6.5,
                    vector_group: VectorGroup::Dyn11,
                    ..Default::default()
                }),
                protection: None,
            },
            line("K1", 1, 2),
            line("K2", 2, 3),
        ];
        n
    }

    fn pe_n(n: &Network, k: usize) -> (bool, bool) {
        match &n.branches[k].kind {
            BranchKind::Line(p) => (p.neutral.is_some(), p.pe.is_some()),
            _ => unreachable!(),
        }
    }

    #[test]
    fn island_stops_at_trafo() {
        let n = small();
        assert_eq!(n.galvanic_island(1), vec![1, 2, 3]);
        assert_eq!(n.galvanic_island(0), vec![0]);
    }

    #[test]
    fn rejects_hv() {
        let mut n = small();
        assert!(matches!(
            n.apply_earthing(0, EarthingSystem::TT, EarthingParams::default()),
            Err(EditError::VoltageMismatch(_))
        ));
        assert!(n
            .apply_earthing(99, EarthingSystem::TT, EarthingParams::default())
            .is_err());
        assert_eq!(n.detect_earthing(0), None);
    }

    #[test]
    fn apply_all_systems() {
        let p = EarthingParams::default();
        for sys in EarthingSystem::ALL {
            let mut n = small();
            let log = n.apply_earthing(1, sys, p).unwrap();
            assert!(!log.is_empty());
            assert_eq!(n.buses[1].earthing, Some(sys));
            assert!(n.buses[2].earthing.is_none());
            match sys {
                EarthingSystem::TnC => {
                    assert_eq!((pe_n(&n, 1), pe_n(&n, 2)), ((true, false), (true, false)));
                    assert_eq!(n.buses[1].earth_ohm, Some(2.0));
                    assert!(n.buses.iter().all(|b| !b.bond_n_pe));
                }
                EarthingSystem::TnS => {
                    assert_eq!((pe_n(&n, 1), pe_n(&n, 2)), ((true, true), (true, true)));
                    assert!(n.buses[1].bond_n_pe && !n.buses[2].bond_n_pe && !n.buses[3].bond_n_pe);
                    assert_eq!(n.buses[1].earth_ohm, Some(2.0));
                }
                EarthingSystem::TnCS => {
                    assert_eq!((pe_n(&n, 1), pe_n(&n, 2)), ((true, false), (true, true)));
                    assert!(n.buses[2].bond_n_pe && !n.buses[1].bond_n_pe);
                    assert_eq!(n.buses[1].earth_ohm, Some(2.0));
                }
                EarthingSystem::TT => {
                    assert_eq!((pe_n(&n, 1), pe_n(&n, 2)), ((true, false), (true, true)));
                    assert_eq!(n.buses[1].earth_ohm, Some(2.0));
                    assert_eq!(n.buses[2].earth_ohm, Some(30.0));
                    assert!(n.buses.iter().all(|b| !b.bond_n_pe));
                }
                EarthingSystem::IT => {
                    assert_eq!((pe_n(&n, 1), pe_n(&n, 2)), ((false, true), (false, true)));
                    assert_eq!(n.buses[1].earth_ohm, None);
                    assert_eq!(n.buses[2].earth_ohm, Some(30.0));
                    assert!(n.buses.iter().all(|b| !b.bond_n_pe));
                }
            }
            // Odhad bez štítku zdroje musí vyjít stejně.
            assert_eq!(n.detect_earthing(3), Some(sys));
            n.buses[1].earthing = None;
            assert_eq!(
                n.detect_earthing(3),
                Some(sys),
                "heuristika {}",
                sys.label()
            );
        }
    }

    #[test]
    fn it_warns_about_loads_and_split_bus_param() {
        let mut n = small();
        n.loads.push(Load {
            name: "L".into(),
            bus: 3,
            p_mw: 0.01,
            q_mvar: 0.0,
            conn: LoadConn::Wye, znacka: None, profil: Default::default(),
        });
        let log = n
            .apply_earthing(1, EarthingSystem::IT, EarthingParams::default())
            .unwrap();
        assert!(log.iter().any(|l| l.contains("Pozor")));
        let mut n = small();
        n.apply_earthing(
            1,
            EarthingSystem::TnCS,
            EarthingParams {
                split_bus: Some(3),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(n.buses[3].bond_n_pe);
        assert_eq!((pe_n(&n, 1), pe_n(&n, 2)), ((true, false), (true, false)));
    }

    #[test]
    fn describe_nonempty() {
        for s in EarthingSystem::ALL {
            assert!(s.describe().starts_with(s.label()));
        }
    }

    fn sw(name: &str, from: usize, to: usize, closed: bool) -> Branch {
        Branch { from_port: None, to_port: None, znacka: None,
            name: name.into(), from, to,
            kind: BranchKind::Switch(SwitchParams { closed, ..Default::default() }),
            protection: None,
        }
    }

    fn chain(closed: bool) -> Network {
        let mut n = small();
        n.buses.push(bus("B3", 0.4, BusKind::Pq));
        n.buses.push(bus("B4", 0.4, BusKind::Pq));
        n.branches.truncate(2); // T, K1 (TS-B1)
        n.branches.push(sw("Q", 2, 3, closed));
        n.branches.push(Branch { from_port: None, to_port: None, znacka: None,
            name: "L".into(), from: 3, to: 4,
            kind: BranchKind::Reactor(ReactorParams::default()),
            protection: None,
        });
        n.branches.push(line("K3", 4, 5));
        n
    }

    #[test]
    fn island_through_switch_and_reactor() {
        let mut n = chain(true);
        assert_eq!(n.galvanic_island(1).len(), 5);
        n.apply_earthing(1, EarthingSystem::TnS, EarthingParams::default()).unwrap();
        assert_eq!(n.detect_earthing(5), Some(EarthingSystem::TnS));
        assert_eq!(n.detect_earthing(3), Some(EarthingSystem::TnS));
        assert_eq!(n.buses[1].earthing, Some(EarthingSystem::TnS));
        assert!(matches!(&n.branches[4].kind, BranchKind::Line(p) if p.pe.is_some()));
    }

    #[test]
    fn open_switch_splits_island() {
        let n = chain(false);
        assert_eq!(n.galvanic_island(1).len(), 2);
        assert_eq!(n.galvanic_island(4).len(), 3);
    }
}
