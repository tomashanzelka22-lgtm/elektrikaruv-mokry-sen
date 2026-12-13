//! Export jednopólového schématu do DXF (AutoCAD R12, ASCII).
//!
//! Zjednodušené značky: geometrie je zde vlastní (symbols.rs kreslí jen do egui Painteru
//! a je svázaný s obrazovkovými souřadnicemi). Svět editoru = mm, osa Y se obrací.

use crate::logic;
use ems_model::{BranchKind, Network, ProtKind, SwitchKind, TvarZnacky, Znacka};
use std::fmt::Write;

const BUS_HALF_W: f32 = 50.0;
const L_BUS: &str = "PRIPOJNICE";
const L_LINE: &str = "VEDENI";
const L_SYM: &str = "PRVKY";
const L_TXT: &str = "TEXT";
const TEXT_H: f32 = 4.0;

type P = [f32; 2];

/// Cíl kreslení schématu; souřadnice jsou editorové (Y dolů).
pub trait Kreslic {
    fn line(&mut self, layer: &str, a: P, b: P);
    fn circle(&mut self, layer: &str, c: P, r: f32);
    /// Oblouk od `a0` do `a1` stupňů v editorových souřadnicích (bod = c + r·(cos, sin)).
    fn arc(&mut self, layer: &str, c: P, r: f32, a0: f32, a1: f32);
    fn text(&mut self, layer: &str, at: P, h: f32, s: &str);
    /// Silná čára šířky `w`.
    fn thick(&mut self, layer: &str, a: P, b: P, w: f32);
    fn poly(&mut self, layer: &str, pts: &[P]) {
        for i in 0..pts.len() {
            self.line(layer, pts[i], pts[(i + 1) % pts.len()]);
        }
    }
}

/// Zapisovač entit; souřadnice se při zápisu převádějí na DXF (Y nahoru).
struct Dxf {
    out: String,
}

impl Dxf {
    fn new() -> Self {
        let mut out = String::new();
        out.push_str("0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1009\n0\nENDSEC\n");
        out.push_str("0\nSECTION\n2\nTABLES\n0\nTABLE\n2\nLAYER\n70\n4\n");
        for (name, color) in [(L_BUS, 1), (L_LINE, 5), (L_SYM, 3), (L_TXT, 7)] {
            let _ = write!(out, "0\nLAYER\n2\n{name}\n70\n0\n62\n{color}\n6\nCONTINUOUS\n");
        }
        out.push_str("0\nENDTAB\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n");
        Dxf { out }
    }

    fn finish(mut self) -> String {
        self.out.push_str("0\nENDSEC\n0\nEOF\n");
        self.out
    }
}

impl Kreslic for Dxf {
    fn line(&mut self, layer: &str, a: P, b: P) {
        let _ = write!(
            self.out,
            "0\nLINE\n8\n{layer}\n10\n{:.3}\n20\n{:.3}\n30\n0.0\n11\n{:.3}\n21\n{:.3}\n31\n0.0\n",
            a[0], -a[1], b[0], -b[1]
        );
    }

    fn circle(&mut self, layer: &str, c: P, r: f32) {
        let _ = write!(self.out, "0\nCIRCLE\n8\n{layer}\n10\n{:.3}\n20\n{:.3}\n30\n0.0\n40\n{:.3}\n", c[0], -c[1], r);
    }

    // úhly se do DXF převedou zrcadlením osy Y
    fn arc(&mut self, layer: &str, c: P, r: f32, a0: f32, a1: f32) {
        let (s, e) = (-a1, -a0);
        let _ = write!(
            self.out,
            "0\nARC\n8\n{layer}\n10\n{:.3}\n20\n{:.3}\n30\n0.0\n40\n{:.3}\n50\n{:.3}\n51\n{:.3}\n",
            c[0],
            -c[1],
            r,
            s.rem_euclid(360.0),
            e.rem_euclid(360.0)
        );
    }

    fn text(&mut self, layer: &str, at: P, h: f32, s: &str) {
        let s = s.replace(['\n', '\r'], " ");
        let _ = write!(self.out, "0\nTEXT\n8\n{layer}\n10\n{:.3}\n20\n{:.3}\n30\n0.0\n40\n{:.3}\n1\n{s}\n", at[0], -at[1], h);
    }

    // POLYLINE se šířkou (R12)
    fn thick(&mut self, layer: &str, a: P, b: P, w: f32) {
        let _ = write!(self.out, "0\nPOLYLINE\n8\n{layer}\n66\n1\n70\n0\n40\n{w:.3}\n41\n{w:.3}\n");
        for p in [a, b] {
            let _ = write!(self.out, "0\nVERTEX\n8\n{layer}\n10\n{:.3}\n20\n{:.3}\n30\n0.0\n", p[0], -p[1]);
        }
        self.out.push_str("0\nSEQEND\n8\n");
        self.out.push_str(layer);
        self.out.push('\n');
    }
}

fn add(a: P, d: P, t: f32) -> P {
    [a[0] + d[0] * t, a[1] + d[1] * t]
}

fn rect(d: &mut dyn Kreslic, c: P, u: P, w: f32, h: f32) {
    // u = směr "podél", v = kolmice
    let v = [-u[1], u[0]];
    let p = |a: f32, b: f32| add(add(c, u, a), v, b);
    d.poly(L_SYM, &[p(-w / 2.0, -h / 2.0), p(w / 2.0, -h / 2.0), p(w / 2.0, h / 2.0), p(-w / 2.0, h / 2.0)]);
}

fn znacka(d: &mut dyn Kreslic, c: P, z: &Znacka) {
    let h = 8.0;
    match z.tvar {
        TvarZnacky::Obdelnik => rect(d, c, [1.0, 0.0], 2.0 * h, h),
        TvarZnacky::Kruh => d.circle(L_SYM, c, h / 2.0 + 1.0),
        TvarZnacky::Kosoctverec => d.poly(L_SYM, &[[c[0] - h, c[1]], [c[0], c[1] - h], [c[0] + h, c[1]], [c[0], c[1] + h]]),
        TvarZnacky::Trojuhelnik => d.poly(L_SYM, &[[c[0], c[1] - h], [c[0] + h, c[1] + h * 0.7], [c[0] - h, c[1] + h * 0.7]]),
    }
    d.text(L_TXT, [c[0] + h + 2.0, c[1] + TEXT_H / 2.0], TEXT_H, &z.text);
}

/// Symbol větve ve středu `m`, směr `u` (jednotkový).
fn branch_symbol(d: &mut dyn Kreslic, kind: &BranchKind, m: P, u: P) {
    let ang = u[1].atan2(u[0]).to_degrees();
    match kind {
        BranchKind::Line(_) => {}
        BranchKind::Transformer(_) => {
            d.circle(L_SYM, add(m, u, -6.0), 9.0);
            d.circle(L_SYM, add(m, u, 6.0), 9.0);
        }
        BranchKind::Reactor(_) => {
            for i in 0..3 {
                let c = add(m, u, -9.0 + 6.0 + 6.0 * i as f32 - 3.0);
                d.arc(L_SYM, c, 3.0, ang + 180.0, ang + 360.0);
            }
        }
        BranchKind::Switch(sp) => {
            let (a, b) = (add(m, u, -6.0), add(m, u, 6.0));
            d.circle(L_SYM, a, 1.0);
            d.circle(L_SYM, b, 1.0);
            let v = [-u[1], u[0]];
            d.line(L_SYM, a, add(add(b, v, 0.0), u, 0.0));
            if matches!(sp.kind, SwitchKind::CircuitBreaker) {
                rect(d, m, u, 12.0, 8.0);
            } else {
                d.line(L_SYM, add(m, v, -5.0), add(m, v, 5.0));
            }
        }
    }
}

/// Vyrobí DXF celého schématu.
pub fn to_dxf(net: &Network) -> String {
    let mut d = Dxf::new();
    kresli(net, &mut d);
    d.finish()
}

/// Jednopólové schéma celé sítě (sdílí DXF a PDF).
pub fn kresli(net: &Network, d: &mut dyn Kreslic) {
    let center = |i: usize| net.buses[i].pos;

    for b in &net.buses {
        let (a, e) = ([b.pos[0] - BUS_HALF_W, b.pos[1]], [b.pos[0] + BUS_HALF_W, b.pos[1]]);
        d.line(L_BUS, a, e);
        d.thick(L_BUS, a, e, 3.0);
        d.text(L_TXT, [b.pos[0] - BUS_HALF_W, b.pos[1] - 8.0], TEXT_H, &b.name);
    }

    for br in &net.branches {
        let a = logic::attach_point(center(br.from), br.from_port, BUS_HALF_W);
        let b = logic::attach_point(center(br.to), br.to_port, BUS_HALF_W);
        d.line(L_LINE, a, b);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len = (dx * dx + dy * dy).sqrt().max(1e-3);
        let u = [dx / len, dy / len];
        let m = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
        if let Some(z) = &br.znacka {
            znacka(d, m, z);
        } else {
            branch_symbol(d, &br.kind, m, u);
        }
        if let Some(p) = &br.protection {
            let c = add(a, u, 14.0f32.min(len / 3.0));
            rect(d, c, u, 10.0, 5.0);
            if !matches!(p.kind, ProtKind::FuseGg) {
                let v = [-u[1], u[0]];
                d.line(L_SYM, add(c, v, -4.0), add(c, v, 4.0));
            }
        }
        d.text(L_TXT, [m[0] + 12.0, m[1] + TEXT_H / 2.0], TEXT_H, &br.name);
    }

    // zátěže a zdroje pod přípojnicí
    for (i, bus) in net.buses.iter().enumerate() {
        let mut k = 0;
        let mut put = |d: &mut dyn Kreslic, name: &str, z: &Option<Znacka>, gen: bool| {
            let x = bus.pos[0] - BUS_HALF_W + 25.0 + 50.0 * k as f32;
            k += 1;
            let top = [x, bus.pos[1]];
            d.line(L_LINE, top, [x, bus.pos[1] + 30.0]);
            let c = [x, bus.pos[1] + 40.0];
            if let Some(z) = z {
                znacka(d, c, z);
            } else if gen {
                d.circle(L_SYM, c, 10.0);
                d.arc(L_SYM, [x - 3.0, c[1]], 3.0, 0.0, 180.0);
                d.arc(L_SYM, [x + 3.0, c[1]], 3.0, 180.0, 360.0);
            } else {
                d.line(L_SYM, [x, bus.pos[1] + 30.0], [x - 6.0, bus.pos[1] + 42.0]);
                d.line(L_SYM, [x - 6.0, bus.pos[1] + 42.0], [x + 6.0, bus.pos[1] + 42.0]);
                d.line(L_SYM, [x + 6.0, bus.pos[1] + 42.0], [x, bus.pos[1] + 30.0]);
            }
            d.text(L_TXT, [x + 12.0, c[1] + 16.0], TEXT_H, name);
        };
        for l in net.loads.iter().filter(|l| l.bus == i) {
            put(d, &l.name, &l.znacka, false);
        }
        for g in net.gens.iter().filter(|g| g.bus == i) {
            put(d, &g.name, &g.znacka, true);
        }
        for m in net.motory.iter().filter(|m| m.bus == i) {
            put(d, &m.name, &Some(Znacka { tvar: TvarZnacky::Kruh, text: "M".into() }), false);
        }
        // uzemnění uzlu
        if bus.earth_ohm.is_some() {
            let p = [bus.pos[0], bus.pos[1] + 4.0];
            d.line(L_LINE, p, [p[0], p[1] + 10.0]);
            for (j, hw) in [8.0f32, 5.0, 2.0].iter().enumerate() {
                let y = p[1] + 10.0 + 3.0 * j as f32;
                d.line(L_SYM, [p[0] - hw, y], [p[0] + hw, y]);
            }
        }
    }
}

pub fn uloz_dxf(net: &Network, path: &str) -> Result<(), String> {
    std::fs::write(path, to_dxf(net)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ukazka() -> Network {
        let p = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/ukazka.ron");
        Network::from_ron(&std::fs::read_to_string(p).unwrap()).unwrap()
    }

    /// Dvojice kód/hodnota: (kód, hodnota).
    fn pary(s: &str) -> Vec<(i32, String)> {
        let l: Vec<&str> = s.lines().collect();
        assert_eq!(l.len() % 2, 0);
        l.chunks(2).map(|c| (c[0].trim().parse().expect("kód"), c[1].to_string())).collect()
    }

    fn pocet(s: &str, ent: &str, vrstva: &str) -> usize {
        let p = pary(s);
        (0..p.len())
            .filter(|&i| p[i] == (0, ent.to_string()) && p[i + 1] == (8, vrstva.to_string()))
            .count()
    }

    #[test]
    fn dxf_struktura() {
        let net = ukazka();
        let s = to_dxf(&net);
        assert!(s.starts_with("0\nSECTION"));
        assert!(s.trim_end().ends_with("EOF"));
        for v in [L_BUS, L_LINE, L_SYM, L_TXT] {
            assert!(s.contains(&format!("2\n{v}\n")));
        }
        pary(&s);
        assert_eq!(pocet(&s, "LINE", L_LINE), net.branches.len() + net.loads.len() + net.gens.len() + net.motory.len()
            + net.buses.iter().filter(|b| b.earth_ohm.is_some()).count());
        assert_eq!(pocet(&s, "LINE", L_BUS), net.buses.len());
        assert!(pocet(&s, "CIRCLE", L_SYM) > 0);
    }
}
