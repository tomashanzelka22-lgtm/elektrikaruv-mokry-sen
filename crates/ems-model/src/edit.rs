//! Editační operace nad sítí (přidání/odebrání prvků s přečíslováním, kontroly).

use crate::{Branch, BranchKind, Bus, BusId, BusKind, Gen, Load, Network, Port, TrafoParams};

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum EditError {
    #[error("uzel {0} neexistuje")]
    NoBus(BusId),
    #[error("větev {0} neexistuje")]
    NoBranch(usize),
    #[error("větev nemůže začínat i končit ve stejném uzlu")]
    SameBus,
    #[error("bilanční uzel (napájecí síť) nelze smazat")]
    SlackDelete,
    #[error("napětí nesedí: {0}")]
    VoltageMismatch(String),
}

/// Zkopírovaná podsíť (schránka): přípojnice, větve mezi nimi, jejich zátěže a zdroje.
/// Indexy uzlů ve větvích, zátěžích a zdrojích jsou lokální (do `buses`).
#[derive(Debug, Clone, Default)]
pub struct Podsit {
    pub buses: Vec<Bus>,
    pub branches: Vec<Branch>,
    pub loads: Vec<Load>,
    pub gens: Vec<Gen>,
    pub motory: Vec<crate::Motor>,
}

/// Volné jméno odvozené z `base` (bez koncových číslic) a čísla, které `taken` nezná.
fn volne_jmeno(base: &str, fallback: &str, taken: impl Fn(&str) -> bool) -> String {
    let p = base.trim_end_matches(|c: char| c.is_ascii_digit());
    let p = if p.is_empty() { fallback } else { p };
    (1..).map(|n| format!("{p}{n}")).find(|c| !taken(c)).unwrap()
}

/// Napětí `a` a `b` [kV] se shodují v toleranci 10 %.
fn v_match(a: f64, b: f64) -> bool {
    (a - b).abs() <= 0.1 * a.abs().max(b.abs())
}

impl Network {
    /// Prázdná síť s jedním bilančním uzlem (napájecí síť) o napětí `v_nom_kv`.
    pub fn new_empty(name: &str, v_nom_kv: f64) -> Network {
        Network {
            name: name.to_string(),
            base_mva: 100.0,
            f_hz: 50.0,
            buses: vec![Bus {
                list: String::new(),
                name: "Síť".to_string(),
                v_nom_kv,
                kind: BusKind::Slack {
                    v_pu: 1.0,
                    angle_deg: 0.0,
                },
                pos: [100.0, 100.0],
                earth_ohm: None,
                bond_n_pe: false,
                sk_mva: if v_nom_kv > 1.0 { Some(1000.0) } else { None },
                rx: None,
                earthing: None,
            }],
            branches: vec![],
            loads: vec![],
            gens: vec![],
            motory: vec![],
            podklad: None,
        }
    }

    /// Přidá PQ uzel, vrátí jeho index.
    pub fn add_bus(&mut self, name: String, v_nom_kv: f64, pos: [f32; 2]) -> BusId {
        self.buses.push(Bus {
            list: String::new(),
            name,
            v_nom_kv,
            kind: BusKind::Pq,
            pos,
            earth_ohm: None,
            bond_n_pe: false,
            sk_mva: None,
            rx: None,
            earthing: None,
        });
        self.buses.len() - 1
    }

    /// Smaže uzel včetně připojených větví, zátěží a zdrojů; přečísluje indexy.
    pub fn remove_bus(&mut self, id: BusId) -> Result<(), EditError> {
        let bus = self.buses.get(id).ok_or(EditError::NoBus(id))?;
        if matches!(bus.kind, BusKind::Slack { .. }) {
            return Err(EditError::SlackDelete);
        }
        self.buses.remove(id);
        self.branches.retain(|b| b.from != id && b.to != id);
        self.loads.retain(|l| l.bus != id);
        self.gens.retain(|g| g.bus != id);
        self.motory.retain(|m| m.bus != id);
        let shift = |i: &mut BusId| {
            if *i > id {
                *i -= 1;
            }
        };
        for b in &mut self.branches {
            shift(&mut b.from);
            shift(&mut b.to);
        }
        for l in &mut self.loads {
            shift(&mut l.bus);
        }
        for g in &mut self.gens {
            shift(&mut g.bus);
        }
        for m in &mut self.motory {
            shift(&mut m.bus);
        }
        Ok(())
    }

    /// Přidá větev. Kontroluje indexy, from ≠ to a napětí
    /// (vedení: stejné Un obou uzlů; trafo: u_hv ≈ Un(from), u_lv ≈ Un(to), tolerance 10 %).
    pub fn add_branch(
        &mut self,
        name: String,
        from: BusId,
        to: BusId,
        kind: BranchKind,
    ) -> Result<usize, EditError> {
        let n = self.buses.len();
        if from >= n {
            return Err(EditError::NoBus(from));
        }
        if to >= n {
            return Err(EditError::NoBus(to));
        }
        if from == to {
            return Err(EditError::SameBus);
        }
        let (mut from, mut to) = (from, to);
        let (uf, ut) = (self.buses[from].v_nom_kv, self.buses[to].v_nom_kv);
        match &kind {
            BranchKind::Line(_) | BranchKind::Reactor(_) | BranchKind::Switch(_) => {
                if !v_match(uf, ut) {
                    return Err(EditError::VoltageMismatch(format!(
                        "vedení, tlumivka a spínač spojují uzly {uf} kV a {ut} kV (musí mít stejné napětí)"
                    )));
                }
            }
            BranchKind::Transformer(t) => {
                if v_match(t.u_hv_kv, uf) && v_match(t.u_lv_kv, ut) {
                    // sedí
                } else if v_match(t.u_hv_kv, ut) && v_match(t.u_lv_kv, uf) {
                    std::mem::swap(&mut from, &mut to);
                } else {
                    return Err(EditError::VoltageMismatch(format!(
                        "trafo {}/{} kV nesedí na uzly {uf} kV a {ut} kV",
                        t.u_hv_kv, t.u_lv_kv
                    )));
                }
            }
        }
        self.branches.push(Branch { from_port: None, to_port: None, znacka: None,
            name,
            from,
            to,
            kind,
            protection: None,
        });
        Ok(self.branches.len() - 1)
    }

    /// Nastaví porty (konce přípojnic), ke kterým je větev připojena. Čistě rozvržení.
    pub fn set_branch_ports(
        &mut self,
        k: usize,
        from: Option<Port>,
        to: Option<Port>,
    ) -> Result<(), EditError> {
        let b = self.branches.get_mut(k).ok_or(EditError::NoBranch(k))?;
        b.from_port = from;
        b.to_port = to;
        Ok(())
    }

    pub fn remove_branch(&mut self, k: usize) -> Result<(), EditError> {
        if k >= self.branches.len() {
            return Err(EditError::NoBranch(k));
        }
        self.branches.remove(k);
        Ok(())
    }

    pub fn add_load(&mut self, load: Load) -> Result<usize, EditError> {
        if load.bus >= self.buses.len() {
            return Err(EditError::NoBus(load.bus));
        }
        self.loads.push(load);
        Ok(self.loads.len() - 1)
    }

    /// Smaže více uzlů najednou (bilanční uzel přeskočí). Vrací (počet smazaných, jména přeskočených).
    pub fn remove_buses(&mut self, ids: &[BusId]) -> (usize, Vec<String>) {
        let mut v: Vec<BusId> = ids.iter().copied().filter(|&i| i < self.buses.len()).collect();
        v.sort_unstable();
        v.dedup();
        let (mut done, mut skipped) = (0, Vec::new());
        for &i in v.iter().rev() {
            match self.remove_bus(i) {
                Ok(()) => done += 1,
                Err(_) => skipped.push(self.buses[i].name.clone()),
            }
        }
        (done, skipped)
    }

    /// Zkopíruje uzly `ids` + větve mezi nimi + jejich zátěže a zdroje.
    pub fn copy_podsit(&self, ids: &[BusId]) -> Podsit {
        let mut v: Vec<BusId> = ids.iter().copied().filter(|&i| i < self.buses.len()).collect();
        v.sort_unstable();
        v.dedup();
        let local = |old: BusId| v.iter().position(|&x| x == old);
        let mut s = Podsit { buses: v.iter().map(|&i| self.buses[i].clone()).collect(), ..Default::default() };
        for b in &self.branches {
            if let (Some(a), Some(c)) = (local(b.from), local(b.to)) {
                let mut b = b.clone();
                b.from = a;
                b.to = c;
                s.branches.push(b);
            }
        }
        for l in &self.loads {
            if let Some(a) = local(l.bus) {
                s.loads.push(Load { bus: a, ..l.clone() });
            }
        }
        for g in &self.gens {
            if let Some(a) = local(g.bus) {
                s.gens.push(Gen { bus: a, ..g.clone() });
            }
        }
        for m in &self.motory {
            if let Some(a) = local(m.bus) {
                s.motory.push(crate::Motor { bus: a, ..m.clone() });
            }
        }
        s
    }

    /// Vloží podsíť posunutou o `offset` s unikátními jmény. Bilanční uzel se vloží jako PQ.
    /// Vrací indexy nových uzlů.
    pub fn paste_podsit(&mut self, s: &Podsit, offset: [f32; 2]) -> Vec<BusId> {
        let base = self.buses.len();
        for b in &s.buses {
            let mut b = b.clone();
            b.name = volne_jmeno(&b.name, "U", |c| self.buses.iter().any(|x| x.name == c));
            b.pos = [b.pos[0] + offset[0], b.pos[1] + offset[1]];
            if matches!(b.kind, BusKind::Slack { .. }) {
                b.kind = BusKind::Pq;
                b.sk_mva = None;
                b.rx = None;
            }
            self.buses.push(b);
        }
        for br in &s.branches {
            let mut b = br.clone();
            b.name = volne_jmeno(&b.name, "K", |c| self.branches.iter().any(|x| x.name == c));
            b.from += base;
            b.to += base;
            self.branches.push(b);
        }
        for l in &s.loads {
            let mut l = l.clone();
            l.name = volne_jmeno(&l.name, "Z", |c| self.loads.iter().any(|x| x.name == c));
            l.bus += base;
            self.loads.push(l);
        }
        for g in &s.gens {
            let mut g = g.clone();
            g.name = volne_jmeno(&g.name, "G", |c| self.gens.iter().any(|x| x.name == c));
            g.bus += base;
            self.gens.push(g);
        }
        for m in &s.motory {
            let mut m = m.clone();
            m.name = volne_jmeno(&m.name, "M", |c| self.motory.iter().any(|x| x.name == c));
            m.bus += base;
            self.motory.push(m);
        }
        (base..self.buses.len()).collect()
    }

    /// Volné jméno s prefixem: "U1", "U2", … (porovnává jména uzlů).
    pub fn unique_bus_name(&self, prefix: &str) -> String {
        (1..)
            .map(|n| format!("{prefix}{n}"))
            .find(|c| !self.buses.iter().any(|b| &b.name == c))
            .unwrap()
    }

    /// Volné jméno větve s prefixem: "K1", "T1", …
    pub fn unique_branch_name(&self, prefix: &str) -> String {
        (1..)
            .map(|n| format!("{prefix}{n}"))
            .find(|c| !self.branches.iter().any(|b| &b.name == c))
            .unwrap()
    }

    /// Uzly bez cesty k bilančnímu uzlu přes větve v provozu (vypnuté spínače se nepočítají).
    pub fn unenergized_buses(&self) -> Vec<BusId> {
        let n = self.buses.len();
        let Some(slack) = self.buses.iter().position(|b| matches!(b.kind, crate::BusKind::Slack { .. })) else {
            return Vec::new();
        };
        let mut seen = vec![false; n];
        seen[slack] = true;
        let mut stack = vec![slack];
        while let Some(u) = stack.pop() {
            for b in self.branches.iter().filter(|b| b.in_service() && b.from < n && b.to < n) {
                let v = if b.from == u {
                    b.to
                } else if b.to == u {
                    b.from
                } else {
                    continue;
                };
                if !seen[v] {
                    seen[v] = true;
                    stack.push(v);
                }
            }
        }
        (0..n).filter(|&i| !seen[i]).collect()
    }

    /// Varování k síti v češtině (nic nemění): ostrovy bez napájení, osamocené uzly,
    /// nesedící napětí vedení/trafa, zátěž na uzlu bez cesty ke zdroji apod.
    pub fn lint(&self) -> Vec<String> {
        let n = self.buses.len();
        let mut out = Vec::new();
        let valid = |b: &Branch| b.from < n && b.to < n;

        // Komponenty podle všech větví (comp_all) a jen podle vedení (comp_gal = galvanicky spojené).
        let comp_of = |only_lines: bool| -> Vec<usize> {
            let mut adj = vec![Vec::new(); n];
            for b in self.branches.iter().filter(|b| valid(b) && b.in_service()) {
                if only_lines && matches!(b.kind, BranchKind::Transformer(_)) {
                    continue;
                }
                adj[b.from].push(b.to);
                adj[b.to].push(b.from);
            }
            let mut comp = vec![usize::MAX; n];
            let mut next = 0;
            for s in 0..n {
                if comp[s] != usize::MAX {
                    continue;
                }
                comp[s] = next;
                let mut stack = vec![s];
                while let Some(u) = stack.pop() {
                    for &v in &adj[u] {
                        if comp[v] == usize::MAX {
                            comp[v] = next;
                            stack.push(v);
                        }
                    }
                }
                next += 1;
            }
            comp
        };
        let comp_all = comp_of(false);
        let comp_gal = comp_of(true);

        // Osamocené uzly.
        if n > 1 {
            for (i, b) in self.buses.iter().enumerate() {
                let used = self
                    .branches
                    .iter()
                    .any(|br| valid(br) && (br.from == i || br.to == i));
                if !used {
                    out.push(format!("Uzel '{}' není připojen k žádné větvi.", b.name));
                }
            }
        }

        // Ostrovy bez bilančního uzlu.
        let slack_comp: Vec<usize> = self
            .buses
            .iter()
            .enumerate()
            .filter(|(_, b)| matches!(b.kind, BusKind::Slack { .. }))
            .map(|(i, _)| comp_all[i])
            .collect();
        let mut seen = Vec::new();
        for i in 0..n {
            let c = comp_all[i];
            if slack_comp.contains(&c) || seen.contains(&c) {
                continue;
            }
            seen.push(c);
            let members: Vec<&str> = (0..n)
                .filter(|&j| comp_all[j] == c)
                .map(|j| self.buses[j].name.as_str())
                .collect();
            if members.len() > 1 {
                out.push(format!(
                    "Ostrov bez napájení (nespojený s bilančním uzlem): {}.",
                    members.join(", ")
                ));
            }
        }

        // Napětí větví.
        for br in self.branches.iter().filter(|b| valid(b)) {
            let (uf, ut) = (self.buses[br.from].v_nom_kv, self.buses[br.to].v_nom_kv);
            match &br.kind {
                BranchKind::Line(_) | BranchKind::Reactor(_) | BranchKind::Switch(_) => {
                    if !v_match(uf, ut) {
                        let druh = match &br.kind {
                            BranchKind::Reactor(_) => "Tlumivka",
                            BranchKind::Switch(_) => "Spínač",
                            _ => "Vedení",
                        };
                        out.push(format!(
                            "{druh} '{}' spojuje uzly o různém napětí ({uf} kV a {ut} kV).",
                            br.name
                        ));
                    }
                }
                BranchKind::Transformer(t) => {
                    if !(v_match(t.u_hv_kv, uf) && v_match(t.u_lv_kv, ut)) {
                        out.push(format!(
                            "Trafo '{}' {}/{} kV nesedí na uzly {uf} kV a {ut} kV.",
                            br.name, t.u_hv_kv, t.u_lv_kv
                        ));
                    }
                }
            }
        }

        // Trafa paralelně: obě strany spojují stejné dva galvanické ostrovy (smyčka přes dvě trafa).
        let trafa: Vec<(&Branch, &TrafoParams)> = self
            .branches
            .iter()
            .filter(|b| valid(b) && b.in_service())
            .filter_map(|b| match &b.kind {
                BranchKind::Transformer(t) => Some((b, t)),
                _ => None,
            })
            .collect();
        let strany = |b: &Branch| (comp_gal[b.from], comp_gal[b.to]);
        for (i, (a, ta)) in trafa.iter().enumerate() {
            for (b, tb) in &trafa[i + 1..] {
                if strany(a) != strany(b) {
                    continue;
                }
                // podmínky paralelního chodu: hodinový úhel, převod, uk ±10 %, výkony max. 1:3
                let mut vady = Vec::new();
                if ta.vector_group != tb.vector_group {
                    vady.push("různé skupiny spojení");
                }
                if !v_match(ta.u_hv_kv * ta.tap_ratio() / ta.u_lv_kv * 100.0, tb.u_hv_kv * tb.tap_ratio() / tb.u_lv_kv * 100.0) {
                    vady.push("různé převody");
                }
                if (ta.uk_pct - tb.uk_pct).abs() > 0.1 * ta.uk_pct.min(tb.uk_pct) {
                    vady.push("uk se liší o víc než 10 %");
                }
                if ta.s_mva.max(tb.s_mva) > 3.0 * ta.s_mva.min(tb.s_mva) {
                    vady.push("poměr výkonů je větší než 1:3");
                }
                let verdikt = if vady.is_empty() {
                    "ověř, že je to záměr (roste zkratový proud)".to_string()
                } else {
                    format!("nesmí: {}", vady.join(", "))
                };
                out.push(format!("Trafa '{}' a '{}' jsou paralelně (smyčka přes dvě trafa) – {verdikt}.", a.name, b.name));
            }
        }

        // Zátěže na ostrově.
        for l in &self.loads {
            if l.bus < n && !slack_comp.contains(&comp_all[l.bus]) {
                out.push(format!(
                    "Zátěž '{}' je na uzlu '{}' bez cesty ke zdroji.",
                    l.name, self.buses[l.bus].name
                ));
            }
        }

        // NN soustava s odběrem bez uzemnění (galvanický ostrov = spojený vedeními).
        let mut seen = Vec::new();
        for i in 0..n {
            let c = comp_gal[i];
            if seen.contains(&c) {
                continue;
            }
            seen.push(c);
            let members: Vec<usize> = (0..n).filter(|&j| comp_gal[j] == c).collect();
            let loaded_nn = members
                .iter()
                .copied()
                .find(|&j| self.buses[j].v_nom_kv <= 1.0 && self.loads.iter().any(|l| l.bus == j));
            if let Some(j) = loaded_nn {
                if !members.iter().any(|&m| self.buses[m].earth_ohm.is_some()) {
                    out.push(format!(
                        "NN soustava bez uzemnění (uzel '{}' a jeho okolí).",
                        self.buses[j].name
                    ));
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LineParams;

    fn line() -> BranchKind {
        BranchKind::Line(LineParams {
            length_km: 1.0,
            r_ohm_km: 0.1,
            x_ohm_km: 0.1,
            ..Default::default()
        })
    }

    fn trafo(hv: f64, lv: f64) -> BranchKind {
        BranchKind::Transformer(TrafoParams {
            s_mva: 0.63,
            u_hv_kv: hv,
            u_lv_kv: lv,
            uk_pct: 6.0,
            pk_kw: 6.0,
            ..Default::default()
        })
    }

    fn load(name: &str, bus: BusId) -> Load {
        Load {
            name: name.into(),
            bus,
            p_mw: 0.1,
            q_mvar: 0.0,
            ..Default::default()
        }
    }

    #[test]
    fn remove_bus_reindexes() {
        let mut n = Network::new_empty("t", 22.0);
        let a = n.add_bus("A".into(), 22.0, [0.0, 0.0]);
        let b = n.add_bus("B".into(), 22.0, [0.0, 0.0]);
        let c = n.add_bus("C".into(), 22.0, [0.0, 0.0]);
        n.add_branch("k0".into(), 0, a, line()).unwrap();
        n.add_branch("k1".into(), a, b, line()).unwrap();
        n.add_branch("k2".into(), b, c, line()).unwrap();
        n.add_load(load("za", a)).unwrap();
        n.add_load(load("zc", c)).unwrap();
        n.gens.push(crate::Gen {
            name: "g".into(),
            bus: c,
            p_mw: 1.0,
            znacka: None, profil: Default::default(),
        });
        n.remove_bus(a).unwrap();
        assert_eq!(n.buses.len(), 3);
        assert_eq!(n.branches.len(), 1);
        assert_eq!((n.branches[0].from, n.branches[0].to), (1, 2));
        assert_eq!(n.branches[0].name, "k2");
        assert_eq!(n.loads.len(), 1);
        assert_eq!(n.loads[0].bus, 2);
        assert_eq!(n.gens[0].bus, 2);
        assert!(n.validate().is_ok());
        assert_eq!(n.remove_bus(9), Err(EditError::NoBus(9)));
    }

    #[test]
    fn motory_copy_a_smazani() {
        let mut n = Network::new_empty("t", 22.0);
        let a = n.add_bus("A".into(), 22.0, [0.0, 0.0]);
        let b = n.add_bus("B".into(), 22.0, [0.0, 0.0]);
        n.add_branch("k1".into(), 0, a, line()).unwrap();
        n.add_branch("k2".into(), a, b, line()).unwrap();
        let mk = |name: &str, bus| crate::Motor { name: name.into(), bus, ..n_motor() };
        n.motory.push(mk("M1", a));
        n.motory.push(mk("M2", b));
        let s = n.copy_podsit(&[b]);
        assert_eq!(s.motory.len(), 1);
        n.paste_podsit(&s, [10.0, 0.0]);
        assert_eq!(n.motory.len(), 3);
        assert_eq!(n.motory[2].bus, 3);
        assert_eq!(n.motory[2].name, "M3");
        n.remove_bus(a).unwrap();
        assert_eq!(n.motory.len(), 2);
        assert_eq!(n.motory[0].name, "M2");
        assert_eq!(n.motory[0].bus, 1);
        assert_eq!(n.motory[1].bus, 2);
        let (done, _) = n.remove_buses(&[1]);
        assert_eq!(done, 1);
        assert_eq!(n.motory.len(), 1);
        assert_eq!(n.motory[0].bus, 1);
    }

    fn n_motor() -> crate::Motor {
        crate::Motor {
            name: String::new(),
            bus: 0,
            p_kw: 30.0,
            un_kv: 0.4,
            cos_phi: 0.85,
            ucinnost: 0.9,
            ia_in: 6.0,
            cos_rozbeh: 0.3,
            rozbeh: Default::default(),
            znacka: None,
        }
    }

    #[test]
    fn slack_delete_refused() {
        let mut n = Network::new_empty("t", 22.0);
        assert_eq!(n.remove_bus(0), Err(EditError::SlackDelete));
        assert_eq!(n.buses.len(), 1);
    }

    #[test]
    fn new_empty_defaults() {
        assert_eq!(Network::new_empty("x", 22.0).buses[0].sk_mva, Some(1000.0));
        assert_eq!(Network::new_empty("x", 0.4).buses[0].sk_mva, None);
    }

    #[test]
    fn add_branch_errors() {
        let mut n = Network::new_empty("t", 22.0);
        let a = n.add_bus("A".into(), 22.0, [0.0, 0.0]);
        let lv = n.add_bus("L".into(), 0.4, [0.0, 0.0]);
        assert_eq!(
            n.add_branch("x".into(), 0, 7, line()),
            Err(EditError::NoBus(7))
        );
        assert_eq!(
            n.add_branch("x".into(), a, a, line()),
            Err(EditError::SameBus)
        );
        assert!(matches!(
            n.add_branch("x".into(), a, lv, line()),
            Err(EditError::VoltageMismatch(_))
        ));
        assert!(matches!(
            n.add_branch("x".into(), 0, lv, trafo(10.0, 0.4)),
            Err(EditError::VoltageMismatch(_))
        ));
        assert!(n.branches.is_empty());
        assert_eq!(n.add_branch("ok".into(), 0, a, line()), Ok(0));
        assert!(n.branches[0].protection.is_none());
        assert_eq!(n.remove_branch(5), Err(EditError::NoBranch(5)));
        assert!(n.remove_branch(0).is_ok());
        assert_eq!(n.add_load(load("z", 99)), Err(EditError::NoBus(99)));
    }

    #[test]
    fn trafo_auto_swap() {
        let mut n = Network::new_empty("t", 22.0);
        let lv = n.add_bus("L".into(), 0.4, [0.0, 0.0]);
        let k = n.add_branch("T1".into(), lv, 0, trafo(22.0, 0.4)).unwrap();
        assert_eq!((n.branches[k].from, n.branches[k].to), (0, lv));
        let k = n.add_branch("T2".into(), 0, lv, trafo(22.0, 0.4)).unwrap();
        assert_eq!((n.branches[k].from, n.branches[k].to), (0, lv));
    }

    #[test]
    fn branch_ports_set_and_errors() {
        let mut n = Network::new_empty("t", 22.0);
        let a = n.add_bus("A".into(), 22.0, [0.0, 0.0]);
        let k = n.add_branch("K".into(), 0, a, line()).unwrap();
        assert_eq!(n.branches[k].from_port, None);
        assert_eq!(n.set_branch_ports(k, Some(Port::Left), Some(Port::Right)), Ok(()));
        assert_eq!(n.branches[k].from_port, Some(Port::Left));
        assert_eq!(n.branches[k].to_port, Some(Port::Right));
        assert_eq!(n.set_branch_ports(9, None, None), Err(EditError::NoBranch(9)));
    }

    #[test]
    fn trafo_swap_ports_follow_buses() {
        let mut n = Network::new_empty("t", 22.0);
        let lv = n.add_bus("L".into(), 0.4, [0.0, 0.0]);
        // tažení z NN (lv) na VN (0): uloženo from=0,to=lv; porty se přiřadí podle skutečných uzlů
        let k = n.add_branch("T".into(), lv, 0, trafo(22.0, 0.4)).unwrap();
        let (src_bus, src_port, dst_port) = (lv, Port::Left, Port::Right);
        let (fp, tp) = if n.branches[k].from == src_bus { (src_port, dst_port) } else { (dst_port, src_port) };
        n.set_branch_ports(k, Some(fp), Some(tp)).unwrap();
        assert_eq!(n.branches[k].from, 0);
        assert_eq!(n.branches[k].from_port, Some(Port::Right));
        assert_eq!(n.branches[k].to_port, Some(Port::Left));
    }

    #[test]
    fn unique_names() {
        let mut n = Network::new_empty("t", 22.0);
        assert_eq!(n.unique_bus_name("U"), "U1");
        n.add_bus("U1".into(), 22.0, [0.0, 0.0]);
        n.add_bus("U3".into(), 22.0, [0.0, 0.0]);
        assert_eq!(n.unique_bus_name("U"), "U2");
        assert_eq!(n.unique_branch_name("K"), "K1");
        n.add_branch("K1".into(), 0, 1, line()).unwrap();
        assert_eq!(n.unique_branch_name("K"), "K2");
    }

    #[test]
    fn lint_island_and_unearthed_lv() {
        let mut n = Network::new_empty("t", 22.0);
        assert!(n.lint().is_empty());
        let lv = n.add_bus("L".into(), 0.4, [0.0, 0.0]);
        n.add_branch("T1".into(), 0, lv, trafo(22.0, 0.4)).unwrap();
        n.add_load(load("z", lv)).unwrap();
        let w = n.lint();
        assert!(
            w.iter().any(|s| s.contains("NN soustava bez uzemnění")),
            "{w:?}"
        );
        n.buses[lv].earth_ohm = Some(2.0);
        assert!(n.lint().is_empty(), "{:?}", n.lint());

        // ostrov bez napájení + osamocený uzel
        let a = n.add_bus("A".into(), 22.0, [0.0, 0.0]);
        let b = n.add_bus("B".into(), 22.0, [0.0, 0.0]);
        let c = n.add_bus("C".into(), 22.0, [0.0, 0.0]);
        n.add_branch("K1".into(), a, b, line()).unwrap();
        n.add_load(load("zb", b)).unwrap();
        let w = n.lint();
        assert!(w.iter().any(|s| s.contains("Ostrov")), "{w:?}");
        assert!(w.iter().any(|s| s.contains("Zátěž 'zb'")), "{w:?}");
        assert!(
            w.iter()
                .any(|s| s.contains(&format!("'{}' není připojen", n.buses[c].name))),
            "{w:?}"
        );
    }

    #[test]
    fn lint_paralelni_trafa() {
        let mut n = Network::new_empty("t", 22.0);
        let lv = n.add_bus("L".into(), 0.4, [0.0, 0.0]);
        let lv2 = n.add_bus("L2".into(), 0.4, [0.0, 0.0]);
        n.add_branch("T1".into(), 0, lv, trafo(22.0, 0.4)).unwrap();
        let k = n.add_branch("T2".into(), 0, lv2, trafo(22.0, 0.4)).unwrap();
        assert!(!n.lint().iter().any(|s| s.contains("paralelně")));
        // kabel mezi NN stranami uzavře smyčku
        n.add_branch("K1".into(), lv, lv2, line()).unwrap();
        assert!(n.lint().iter().any(|s| s.contains("paralelně") && s.contains("záměr")), "{:?}", n.lint());
        if let BranchKind::Transformer(t) = &mut n.branches[k].kind {
            t.s_mva = 0.1;
        }
        assert!(n.lint().iter().any(|s| s.contains("nesmí") && s.contains("1:3")), "{:?}", n.lint());
    }

    #[test]
    fn lint_voltage_mismatch() {
        let mut n = Network::new_empty("t", 22.0);
        let a = n.add_bus("A".into(), 22.0, [0.0, 0.0]);
        n.add_branch("K1".into(), 0, a, line()).unwrap();
        n.buses[a].v_nom_kv = 10.0;
        assert!(n.lint().iter().any(|s| s.contains("Vedení 'K1'")));
    }

    #[test]
    fn ukazka_lint_empty() {
        let n = Network::from_ron(include_str!("../../../examples/ukazka.ron")).unwrap();
        assert_eq!(n.lint(), Vec::<String>::new());
    }

    #[test]
    fn kopie_a_vlozeni_podsite() {
        let mut n = Network::new_empty("t", 22.0);
        let a = n.add_bus("U1".into(), 22.0, [100.0, 0.0]);
        let b = n.add_bus("U2".into(), 22.0, [200.0, 0.0]);
        n.add_branch("K1".into(), 0, a, line()).unwrap();
        n.add_branch("K2".into(), a, b, line()).unwrap();
        n.add_load(Load { name: "Z1".into(), bus: b, p_mw: 1.0, ..Default::default() }).unwrap();
        let s = n.copy_podsit(&[0, a, b]);
        assert_eq!((s.buses.len(), s.branches.len(), s.loads.len()), (3, 2, 1));
        let nove = n.paste_podsit(&s, [40.0, 40.0]);
        assert_eq!(nove, vec![3, 4, 5]);
        assert_eq!((n.buses.len(), n.branches.len(), n.loads.len()), (6, 4, 2));
        assert!(matches!(n.buses[3].kind, BusKind::Pq));
        assert_eq!(n.buses[4].name, "U3");
        assert_eq!(n.buses[5].name, "U4");
        assert_eq!(n.branches[2].name, "K3");
        assert_eq!(n.loads[1].name, "Z2");
        assert_eq!(n.loads[1].bus, 5);
        assert_eq!(n.buses[4].pos, [140.0, 40.0]);
        let jm: std::collections::HashSet<_> = n.buses.iter().map(|b| b.name.clone()).collect();
        assert_eq!(jm.len(), 6);
    }

    #[test]
    fn hromadne_mazani_preskoci_slack() {
        let mut n = Network::new_empty("t", 22.0);
        let a = n.add_bus("U1".into(), 22.0, [0.0, 0.0]);
        let b = n.add_bus("U2".into(), 22.0, [0.0, 0.0]);
        n.add_branch("K1".into(), a, b, line()).unwrap();
        let (hotovo, pres) = n.remove_buses(&[0, a, b]);
        assert_eq!(hotovo, 2);
        assert_eq!(pres, vec!["Síť".to_string()]);
        assert_eq!((n.buses.len(), n.branches.len()), (1, 0));
    }
}
