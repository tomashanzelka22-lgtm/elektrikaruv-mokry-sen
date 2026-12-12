//! Vícepólové (třífázové) schéma: každý vodič L1, L2, L3, N, PE zvlášť, barvy podle ČSN EN 60445.

use crate::symbols;
use crate::view::world_to_screen;
use eframe::egui::{
    self, Align2, Color32, FontId, Painter, Pos2, Rect, Sense, Shape, Stroke, Vec2,
};
use ems_model::{BranchKind, LineParams, LoadConn, Network, TrafoParams};
use ems_solver::PhaseLfResult;

/// Barvy vodičů: L1 hnědá, L2 černá, L3 šedá, N modrá, PE zelenožlutá.
/// L2 se v tmavém režimu kreslí světlejší (viz `conductor_color`).
pub const L1: Color32 = Color32::from_rgb(139, 69, 19);
pub const L2: Color32 = Color32::from_rgb(20, 20, 20);
pub const L3: Color32 = Color32::from_rgb(128, 128, 128);
pub const N: Color32 = Color32::from_rgb(30, 100, 220);
pub const PE_GREEN: Color32 = Color32::from_rgb(40, 160, 60);
pub const PE_YELLOW: Color32 = Color32::from_rgb(230, 200, 30);

/// Barva vodiče 0..5 (L1, L2, L3, N, PE); `dark` = tmavý motiv.
pub fn conductor_color(k: usize, dark: bool) -> Color32 {
    if dark && k == 1 {
        return Color32::from_rgb(210, 210, 210);
    }
    [L1, L2, L3, N, PE_GREEN][k.min(4)]
}

/// Co bylo kliknuto ve vícepólovém schématu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    Bus(usize),
    Branch(usize),
    Load(usize),
}

/// Kontext kreslení. Převod svět→obrazovka: origin + svět * zoom (jako `view::world_to_screen`).
pub struct MlCtx<'a> {
    pub net: &'a Network,
    pub lf: Option<&'a PhaseLfResult>,
    pub origin: Vec2,
    pub zoom: f32,
    pub dark: bool,
    pub selected: Option<Hit>,
}

/// Polovina šířky přípojnice [svět].
const RAIL_HALF: f32 = 70.0;
/// Rozteč kolejnic [svět].
const RAIL_DY: f32 = 7.0;
const HILITE: Color32 = Color32::from_rgb(255, 170, 0);

// ---------------------------------------------------------------- čisté pomocné funkce

/// Vodiče vedení: 0,1,2 fáze, 3 = N (má-li neutral), 4 = PE (má-li pe).
pub fn line_conductors(p: &LineParams) -> Vec<usize> {
    let mut v = vec![0, 1, 2];
    if p.neutral.is_some() {
        v.push(3);
    }
    if p.pe.is_some() {
        v.push(4);
    }
    v
}

/// Svorky zátěže (indexy vodičů). Wye: L1–L3 (+N je-li); Delta: L1–L3;
/// Phase(p): Lp + N; LineLine(a,b): La, Lb (seřazeně).
pub fn load_terminals(conn: LoadConn, bus_has_n: bool) -> Vec<usize> {
    match conn {
        LoadConn::Wye => {
            let mut v = vec![0, 1, 2];
            if bus_has_n {
                v.push(3);
            }
            v
        }
        LoadConn::Delta => vec![0, 1, 2],
        LoadConn::Phase(p) => vec![p.idx(), 3],
        LoadConn::LineLine(a, b) => {
            let (x, y) = (a.idx().min(b.idx()), a.idx().max(b.idx()));
            if x == y {
                vec![x]
            } else {
                vec![x, y]
            }
        }
    }
}

/// Trafo vyvádí N na NN straně: NN ≤ 1 kV a strana NN není trojúhelník.
fn trafo_has_n(t: &TrafoParams) -> bool {
    t.u_lv_kv <= 1.0 && !t.vector_group.lv_delta()
}

/// Vodiče přípojnice (seřazené shora dolů): L1, L2, L3, [N], [PE].
/// N: vedení s neutral, NN strana trafa, zátěž Phase, zátěž Wye na uzlu ≤ 1 kV, bond N–PE.
/// PE: vedení s pe, bond N–PE.
pub fn bus_conductors(net: &Network, bus: usize) -> Vec<usize> {
    let mut n = false;
    let mut pe = false;
    if let Some(b) = net.buses.get(bus) {
        if b.bond_n_pe {
            n = true;
            pe = true;
        }
    }
    for br in &net.branches {
        match &br.kind {
            BranchKind::Line(p) if br.from == bus || br.to == bus => {
                n |= p.neutral.is_some();
                pe |= p.pe.is_some();
            }
            BranchKind::Transformer(t) if br.to == bus => n |= trafo_has_n(t),
            _ => {}
        }
    }
    let v_nom = net.buses.get(bus).map_or(0.4, |b| b.v_nom_kv);
    for l in net.loads.iter().filter(|l| l.bus == bus) {
        match l.conn {
            LoadConn::Wye => n |= v_nom <= 1.0,
            LoadConn::Phase(_) => n = true,
            _ => {}
        }
    }
    let mut v = vec![0, 1, 2];
    if n {
        v.push(3);
    }
    if pe {
        v.push(4);
    }
    v
}

/// Svislý posun kolejnice `slot` z `n` kolejnic vůči středu přípojnice [svět].
pub fn rail_offset(slot: usize, n: usize) -> f32 {
    (slot as f32 - (n as f32 - 1.0) / 2.0) * RAIL_DY
}

// ---------------------------------------------------------------- rozložení

#[derive(Clone, Copy, PartialEq)]
enum Att {
    Br(usize),
    Ld(usize),
    Gn(usize),
}

struct Lay {
    conds: Vec<Vec<usize>>,
    atts: Vec<Vec<Att>>,
}

impl Lay {
    fn new(net: &Network) -> Self {
        let nb = net.buses.len();
        let conds = (0..nb).map(|b| bus_conductors(net, b)).collect();
        let mut atts = vec![Vec::new(); nb];
        for (k, br) in net.branches.iter().enumerate() {
            if br.from < nb && br.to < nb {
                atts[br.from].push(Att::Br(k));
                atts[br.to].push(Att::Br(k));
            }
        }
        for (i, l) in net.loads.iter().enumerate() {
            if l.bus < nb {
                atts[l.bus].push(Att::Ld(i));
            }
        }
        for (i, g) in net.gens.iter().enumerate() {
            if g.bus < nb {
                atts[g.bus].push(Att::Gn(i));
            }
        }
        Lay { conds, atts }
    }

    /// Vodiče, kterými prvek `att` vstupuje na přípojnici `bus`.
    fn att_conds(&self, net: &Network, att: Att, bus: usize) -> Vec<usize> {
        match att {
            Att::Gn(_) => vec![0, 1, 2],
            Att::Ld(i) => load_terminals(net.loads[i].conn, self.conds[bus].contains(&3)),
            Att::Br(k) => match &net.branches[k].kind {
                BranchKind::Line(p) => line_conductors(p),
                BranchKind::Reactor(_) | BranchKind::Switch(_) => vec![0, 1, 2],
                BranchKind::Transformer(t) => {
                    let mut v = vec![0, 1, 2];
                    if net.branches[k].to == bus && trafo_has_n(t) {
                        v.push(3);
                    }
                    v
                }
            },
        }
    }

    fn half_h(&self, bus: usize) -> f32 {
        (self.conds[bus].len() as f32 - 1.0) / 2.0 * RAIL_DY
    }

    /// y kolejnice vodiče `c` [svět].
    fn rail_y(&self, net: &Network, bus: usize, c: usize) -> f32 {
        let slot = self.conds[bus].iter().position(|&x| x == c).unwrap_or(0);
        net.buses[bus].pos[1] + rail_offset(slot, self.conds[bus].len())
    }

    /// (střed skupiny x, rozteč v skupině) prvku na přípojnici [svět].
    fn group(&self, net: &Network, bus: usize, att: Att) -> (f32, f32) {
        let list = &self.atts[bus];
        let ng = list.len().max(1);
        let g = list.iter().position(|&a| a == att).unwrap_or(0);
        let sp = (102.0 / ng as f32).min(34.0);
        let centre = net.buses[bus].pos[0] - 9.0 + (g as f32 - (ng as f32 - 1.0) / 2.0) * sp;
        let len = self.att_conds(net, att, bus).len().max(1);
        let dx = ((sp - 6.0) / len as f32).clamp(1.5, 5.0);
        (centre, dx)
    }

    /// Bod [x, y] odbočky vodiče `c` prvku `att` na kolejnici [svět].
    fn tap(&self, net: &Network, bus: usize, att: Att, c: usize) -> [f32; 2] {
        let cs = self.att_conds(net, att, bus);
        let idx = cs.iter().position(|&x| x == c).unwrap_or(0);
        let (centre, dx) = self.group(net, bus, att);
        [
            centre + (idx as f32 - (cs.len() as f32 - 1.0) / 2.0) * dx,
            self.rail_y(net, bus, c),
        ]
    }
}

// ---------------------------------------------------------------- kreslení

struct R<'a> {
    p: &'a Painter,
    ctx: &'a MlCtx<'a>,
    lay: &'a Lay,
    tc: Color32,
    bg: Color32,
}

impl R<'_> {
    fn s(&self, x: f32, y: f32) -> Pos2 {
        world_to_screen([x, y], self.ctx.origin, self.ctx.zoom)
    }
    fn wire_w(&self) -> f32 {
        (1.4 * self.ctx.zoom).clamp(0.8, 2.5)
    }
    fn dot_r(&self) -> f32 {
        (2.2 * self.ctx.zoom).clamp(1.5, 3.5)
    }
    fn font(&self) -> FontId {
        FontId::proportional((8.5 * self.ctx.zoom).clamp(6.0, 14.0))
    }
    fn detail(&self) -> bool {
        self.ctx.zoom >= 0.55
    }
    fn col(&self, c: usize) -> Color32 {
        conductor_color(c, self.ctx.dark)
    }
    fn sty(&self) -> symbols::Sty {
        symbols::Sty {
            stroke: Stroke::new(self.wire_w(), self.tc),
            bg: self.bg,
            scale: self.ctx.zoom,
        }
    }

    /// Čára vodiče `c` z bodů ve světových souřadnicích; PE = zelená + žluté čárky.
    fn wire(&self, pts: &[[f32; 2]], c: usize, hl: bool) {
        let v: Vec<Pos2> = pts.iter().map(|q| self.s(q[0], q[1])).collect();
        let w = self.wire_w();
        if hl {
            self.p.add(Shape::line(
                v.clone(),
                Stroke::new(w + 3.0, HILITE.gamma_multiply(0.6)),
            ));
        }
        self.p
            .add(Shape::line(v.clone(), Stroke::new(w, self.col(c))));
        if c == 4 {
            self.p.extend(Shape::dashed_line(
                &v,
                Stroke::new(w, PE_YELLOW),
                4.0 * self.ctx.zoom.max(0.5),
                4.0 * self.ctx.zoom.max(0.5),
            ));
        }
    }

    fn dot(&self, q: [f32; 2], c: usize) {
        self.p
            .circle_filled(self.s(q[0], q[1]), self.dot_r(), self.col(c));
    }

    fn text(&self, q: [f32; 2], a: Align2, t: &str, col: Color32) {
        self.p.text(self.s(q[0], q[1]), a, t, self.font(), col);
    }

    /// Sloupec popisků proudů vedle bodu (obrazovkové px), barva podle vodiče.
    fn labels_col(&self, at: Pos2, rows: &[(usize, String)], a: Align2) {
        let f = self.font();
        let step = f.size + 1.0;
        for (i, (c, t)) in rows.iter().enumerate() {
            let col = if *c == 1 && !self.ctx.dark {
                self.tc
            } else {
                self.col(*c)
            };
            self.p
                .text(at + Vec2::new(0.0, i as f32 * step), a, t, f.clone(), col);
        }
    }
}

fn cur_rows(v: &[f64], pe: Option<f64>, conds: &[usize]) -> Vec<(usize, String)> {
    conds
        .iter()
        .filter_map(|&c| {
            let i = if c == 4 { pe } else { v.get(c).copied() }?;
            let nm = ["L1", "L2", "L3", "N", "PE"][c.min(4)];
            Some((c, format!("{nm} {i:.1} A")))
        })
        .collect()
}

/// Nakreslí vedení `k`, vrátí střed „držadla“ [svět].
fn draw_line(r: &R, k: usize, p: &LineParams) -> [f32; 2] {
    draw_conductors(r, k, &line_conductors(p))
}

/// Větev bez N/PE (tlumivka, spínač): jen fáze L1–L3.
fn draw_line3(r: &R, k: usize) -> [f32; 2] {
    draw_conductors(r, k, &[0, 1, 2])
}

fn draw_conductors(r: &R, k: usize, conds: &[usize]) -> [f32; 2] {
    let net = r.ctx.net;
    let br = &net.branches[k];
    let (a, b) = (br.from, br.to);
    let (pa, pb) = (net.buses[a].pos, net.buses[b].pos);
    let (ha, hb) = (r.lay.half_h(a), r.lay.half_h(b));
    let dy = pb[1] - pa[1];
    let base = if dy > 40.0 {
        (pa[1] + ha + pb[1] - hb) / 2.0
    } else if dy < -40.0 {
        (pa[1] - ha + pb[1] + hb) / 2.0
    } else {
        (pa[1] + ha).max(pb[1] + hb) + 30.0
    } + ((k % 3) as f32 - 1.0) * 10.0;
    let hl = r.ctx.selected == Some(Hit::Branch(k));
    let n = conds.len() as f32;
    let (mut sx, mut cnt) = (0.0, 0.0);
    for (i, &c) in conds.iter().enumerate() {
        let ta = r.lay.tap(net, a, Att::Br(k), c);
        let tb = r.lay.tap(net, b, Att::Br(k), c);
        let ly = base + (i as f32 - (n - 1.0) / 2.0) * 4.5;
        r.wire(&[ta, [ta[0], ly], [tb[0], ly], tb], c, hl);
        r.dot(ta, c);
        r.dot(tb, c);
        sx += ta[0] + tb[0];
        cnt += 2.0;
    }
    let h = [sx / cnt, base];
    if let Some(lf) = r.ctx.lf {
        if r.detail() {
            if let Some(res) = lf.branches.get(k) {
                let rows = cur_rows(&res.i_from_a, res.i_pe_a, conds);
                r.labels_col(
                    r.s(h[0] + 14.0, h[1] - n * 2.2 - 2.0),
                    &rows,
                    Align2::LEFT_TOP,
                );
            }
        }
    }
    h
}

/// Nakreslí trafo `k`, vrátí obdélník boxu [svět].
fn draw_trafo(r: &R, k: usize, t: &TrafoParams) -> Rect {
    let net = r.ctx.net;
    let br = &net.branches[k];
    let (a, b) = (br.from, br.to);
    let (pa, pb) = (net.buses[a].pos, net.buses[b].pos);
    let (ha, hb) = (r.lay.half_h(a), r.lay.half_h(b));
    let (bw, bh) = (110.0_f32, 44.0_f32);
    let dy = pb[1] - pa[1];
    let s = if dy >= 0.0 { 1.0_f32 } else { -1.0 };
    let cx = (pa[0] + pb[0]) / 2.0;
    let cy = if dy.abs() >= 90.0 {
        (pa[1] + pb[1]) / 2.0
    } else {
        (pa[1] + ha).max(pb[1] + hb) + 60.0
    };
    let hl = r.ctx.selected == Some(Hit::Branch(k));
    let top = cy - s * bh / 2.0;
    let bot = cy + s * bh / 2.0;
    let rect = Rect::from_center_size(Pos2::new(cx, cy), Vec2::new(bw, bh));
    let sr = Rect::from_two_pos(r.s(rect.min.x, rect.min.y), r.s(rect.max.x, rect.max.y));
    r.p.rect_filled(sr, 3.0, r.bg);
    r.p.rect_stroke(
        sr,
        3.0,
        Stroke::new(
            if hl { r.wire_w() + 1.5 } else { r.wire_w() },
            if hl { HILITE } else { r.tc },
        ),
        egui::StrokeKind::Middle,
    );
    let rad = 7.0;
    for i in 0..3 {
        let colx = cx + (i as f32 - 1.0) * 24.0;
        // HV vstup
        let ta = r.lay.tap(net, a, Att::Br(k), i);
        let ly = top - s * (8.0 + i as f32 * 4.0);
        r.wire(&[ta, [ta[0], ly], [colx, ly], [colx, top]], i, hl);
        r.dot(ta, i);
        // NN výstup
        let tb = r.lay.tap(net, b, Att::Br(k), i);
        let ly = bot + s * (8.0 + i as f32 * 4.0);
        r.wire(&[[colx, bot], [colx, ly], [tb[0], ly], tb], i, hl);
        r.dot(tb, i);
        // dvě cívky
        let st = Stroke::new(r.wire_w(), r.tc);
        let rs = rad * r.ctx.zoom;
        r.p.circle_stroke(r.s(colx, cy - s * rad), rs, st);
        r.p.circle_stroke(r.s(colx, cy + s * rad), rs, st);
        r.p.line_segment([r.s(colx, top), r.s(colx, cy - s * 2.0 * rad)], st);
        r.p.line_segment([r.s(colx, cy + s * 2.0 * rad), r.s(colx, bot)], st);
    }
    if trafo_has_n(t) && r.lay.conds[b].contains(&3) {
        let nx = cx + 42.0;
        let tb = r.lay.tap(net, b, Att::Br(k), 3);
        let ly = bot + s * (8.0 + 3.0 * 4.0);
        // uzel hvězdy NN uvnitř boxu
        let sy = bot - s * 3.0;
        r.wire(&[[cx - 24.0, sy], [nx, sy]], 3, hl);
        r.wire(&[[nx, sy], [nx, bot], [nx, ly], [tb[0], ly], tb], 3, hl);
        r.dot(tb, 3);
        r.dot([nx, sy], 3);
    }
    let right = r.s(rect.max.x + 4.0, cy);
    r.p.text(
        right,
        Align2::LEFT_BOTTOM,
        format!("{:?}", t.vector_group),
        r.font(),
        r.tc,
    );
    r.p.text(right, Align2::LEFT_TOP, &br.name, r.font(), r.tc);
    if let Some(lf) = r.ctx.lf {
        if r.detail() {
            if let Some(res) = lf.branches.get(k) {
                let left = r.s(rect.min.x - 4.0, cy - bh / 2.0);
                let hv = cur_rows(&res.i_from_a, None, &[0, 1, 2]);
                r.labels_col(left, &hv, Align2::RIGHT_TOP);
                let conds = r.lay.att_conds(net, Att::Br(k), b);
                let lv = cur_rows(&res.i_to_a, None, &conds);
                r.labels_col(r.s(rect.min.x - 4.0, cy + 2.0), &lv, Align2::RIGHT_TOP);
            }
        }
    }
    rect
}

/// Nakreslí zátěž `i`, vrátí obdélník [svět].
fn draw_load(r: &R, i: usize) -> Rect {
    let net = r.ctx.net;
    let l = &net.loads[i];
    let bus = l.bus;
    let att = Att::Ld(i);
    let terms = r.lay.att_conds(net, att, bus);
    let (centre, dx) = r.lay.group(net, bus, att);
    let w = (terms.len() as f32 * dx + 10.0).max(26.0);
    let top = net.buses[bus].pos[1] + r.lay.half_h(bus) + 36.0;
    let rect = Rect::from_min_size(Pos2::new(centre - w / 2.0, top), Vec2::new(w, 14.0));
    let hl = r.ctx.selected == Some(Hit::Load(i));
    for &c in &terms {
        let t = r.lay.tap(net, bus, att, c);
        r.wire(&[t, [t[0], top]], c, false);
        r.dot(t, c);
    }
    let sr = Rect::from_two_pos(r.s(rect.min.x, rect.min.y), r.s(rect.max.x, rect.max.y));
    if let Some(z) = &l.znacka {
        let col = if hl { HILITE } else { r.tc };
        let sty = symbols::Sty { stroke: Stroke::new(if hl { r.wire_w() + 1.5 } else { r.wire_w() }, col), bg: r.bg, scale: r.ctx.zoom.clamp(0.6, 1.5) };
        symbols::znacka(r.p, sr.center(), Vec2::new(sr.width().max(26.0) / 2.0, sr.height().max(14.0) / 2.0) / sty.scale, z, &sty);
    } else {
        r.p.rect_filled(sr, 1.0, r.bg);
        r.p.rect_stroke(
            sr,
            1.0,
            Stroke::new(
                if hl { r.wire_w() + 1.5 } else { r.wire_w() },
                if hl { HILITE } else { r.tc },
            ),
            egui::StrokeKind::Middle,
        );
    }
    r.p.text(
        sr.center_bottom() + Vec2::new(0.0, 1.0),
        Align2::CENTER_TOP,
        &l.name,
        r.font(),
        r.tc,
    );
    rect
}

/// Nakreslí zdroj `i` připojený na fáze přípojnice (značka jako v jednopólovém schématu).
fn draw_gen(r: &R, i: usize) {
    let net = r.ctx.net;
    let g = &net.gens[i];
    let bus = g.bus;
    let att = Att::Gn(i);
    let terms = r.lay.att_conds(net, att, bus);
    let (centre, _) = r.lay.group(net, bus, att);
    let top = net.buses[bus].pos[1] + r.lay.half_h(bus) + 24.0;
    let mut xs = Vec::new();
    for &c in &terms {
        let t = r.lay.tap(net, bus, att, c);
        r.wire(&[t, [t[0], top]], c, false);
        r.dot(t, c);
        xs.push(t[0]);
    }
    let st = Stroke::new(r.wire_w(), r.tc);
    if let (Some(&a), Some(&b)) = (xs.first(), xs.last()) {
        r.p.line_segment([r.s(a, top), r.s(b, top)], st);
    }
    let sty = symbols::Sty { stroke: st, bg: r.bg, scale: r.ctx.zoom.clamp(0.6, 1.5) };
    let at = r.s(centre, top);
    let bottom = match &g.znacka {
        Some(z) => {
            symbols::znacka_below(r.p, at, z, &sty);
            at.y + (8.0 + 20.0) * sty.scale
        }
        None => {
            symbols::generator(r.p, at, &sty);
            at.y + (6.0 + 20.0) * sty.scale
        }
    };
    r.p.text(Pos2::new(at.x, bottom + 1.0), Align2::CENTER_TOP, &g.name, r.font(), r.tc);
}

/// Nakreslí přípojnici `i` s popisky, uzemněním a vazbou N–PE.
fn draw_bus(r: &R, i: usize) -> Rect {
    let net = r.ctx.net;
    let b = &net.buses[i];
    let [px, py] = b.pos;
    let conds = &r.lay.conds[i];
    let h = r.lay.half_h(i);
    let rail_w = (2.5 * r.ctx.zoom).clamp(1.5, 5.0);
    for (slot, &c) in conds.iter().enumerate() {
        let y = py + rail_offset(slot, conds.len());
        let (p0, p1) = (r.s(px - RAIL_HALF, y), r.s(px + RAIL_HALF, y));
        r.p.line_segment([p0, p1], Stroke::new(rail_w, r.col(c)));
        if c == 4 {
            let d = 4.0 * r.ctx.zoom.max(0.5);
            r.p.extend(Shape::dashed_line(
                &[p0, p1],
                Stroke::new(rail_w, PE_YELLOW),
                d,
                d,
            ));
        }
    }
    r.text([px, py - h - 6.0], Align2::CENTER_BOTTOM, &b.name, r.tc);
    let sel = r.ctx.selected == Some(Hit::Bus(i));
    let rect = Rect::from_min_max(
        Pos2::new(px - RAIL_HALF - 3.0, py - h - 3.0),
        Pos2::new(px + RAIL_HALF + 3.0, py + h + 3.0),
    );
    if sel {
        let sr = Rect::from_two_pos(r.s(rect.min.x, rect.min.y), r.s(rect.max.x, rect.max.y));
        r.p.rect_stroke(
            sr,
            3.0,
            Stroke::new(2.5_f32, HILITE),
            egui::StrokeKind::Outside,
        );
    }
    // napětí L–N
    if let Some(lf) = r.ctx.lf {
        if r.detail() {
            if let Some(res) = lf.buses.get(i) {
                for ph in 0..3 {
                    let slot = conds.iter().position(|&c| c == ph).unwrap_or(ph);
                    let y = py + rail_offset(slot, conds.len());
                    r.text(
                        [px - RAIL_HALF - 4.0, y],
                        Align2::RIGHT_CENTER,
                        &format!("{:.0} V", res.u_ln_v[ph]),
                        r.col(ph).gamma_multiply(1.0),
                    );
                }
            }
        }
    }
    let st = r.sty();
    // vazba N–PE
    if b.bond_n_pe {
        let x = px + 50.0;
        let (yn, yp) = (r.lay.rail_y(net, i, 3), r.lay.rail_y(net, i, 4));
        r.p.line_segment([r.s(x, yn), r.s(x, yp)], st.stroke);
        r.dot([x, yn], 3);
        r.dot([x, yp], 4);
        r.text([x + 3.0, (yn + yp) / 2.0], Align2::LEFT_CENTER, "PEN", r.tc);
    }
    // uzemnění
    if b.earth_ohm.is_some() {
        let x = px + 62.0;
        let (c, pe) = if conds.contains(&4) {
            (4, true)
        } else if conds.contains(&3) {
            (3, false)
        } else {
            (*conds.last().unwrap_or(&0), false)
        };
        let y0 = r.lay.rail_y(net, i, c);
        let y1 = py + h + 22.0;
        r.p.line_segment([r.s(x, y0), r.s(x, y1)], Stroke::new(r.wire_w(), r.col(c)));
        r.dot([x, y0], c);
        if pe {
            symbols::protective_earth(r.p, r.s(x, y1), &st);
        } else {
            symbols::earth(r.p, r.s(x, y1), &st);
        }
    }
    rect
}

fn sr(r: &R, w: Rect) -> Rect {
    Rect::from_two_pos(r.s(w.min.x, w.min.y), r.s(w.max.x, w.max.y))
}

/// Nakreslí vícepólové schéma a vrátí, na co uživatel klikl.
pub fn draw(ui: &mut egui::Ui, painter: &Painter, ctx: &MlCtx) -> Option<Hit> {
    let net = ctx.net;
    let lay = Lay::new(net);
    let vis = ui.visuals();
    let r = R {
        p: painter,
        ctx,
        lay: &lay,
        tc: if ctx.dark {
            Color32::from_gray(225)
        } else {
            Color32::from_gray(30)
        },
        bg: vis.extreme_bg_color,
    };
    let mut zones: Vec<(Hit, Rect)> = Vec::new();

    for (k, br) in net.branches.iter().enumerate() {
        if br.from >= net.buses.len() || br.to >= net.buses.len() {
            continue;
        }
        match &br.kind {
            BranchKind::Line(p) => {
                let h = draw_line(&r, k, p);
                let c = r.s(h[0], h[1]);
                let hr = Rect::from_center_size(c, Vec2::splat(12.0));
                r.p.circle_stroke(
                    c,
                    4.0,
                    Stroke::new(
                        1.2_f32,
                        if ctx.selected == Some(Hit::Branch(k)) {
                            HILITE
                        } else {
                            r.tc
                        },
                    ),
                );
                if r.detail() {
                    r.p.text(
                        c + Vec2::new(-8.0, 0.0),
                        Align2::RIGHT_CENTER,
                        &br.name,
                        r.font(),
                        r.tc,
                    );
                }
                zones.push((Hit::Branch(k), hr));
            }
            BranchKind::Transformer(t) => {
                let rect = draw_trafo(&r, k, t);
                zones.push((Hit::Branch(k), sr(&r, rect)));
            }
            BranchKind::Reactor(_) | BranchKind::Switch(_) => {
                let h = draw_line3(&r, k);
                let c = r.s(h[0], h[1]);
                let sel = ctx.selected == Some(Hit::Branch(k));
                match &br.znacka {
                    Some(z) => {
                        let sty = symbols::Sty { stroke: Stroke::new(1.2_f32, if sel { HILITE } else { r.tc }), bg: r.bg, scale: ctx.zoom.clamp(0.6, 1.5) };
                        symbols::znacka(r.p, c, Vec2::new(14.0, 8.0), z, &sty);
                    }
                    None => {
                        r.p.circle_stroke(c, 4.0, Stroke::new(1.2_f32, if sel { HILITE } else { r.tc }));
                    }
                }
                if r.detail() {
                    let label = match &br.kind {
                        BranchKind::Switch(p) if !p.closed => format!("{} (vypnuto)", br.name),
                        _ => br.name.clone(),
                    };
                    r.p.text(c + Vec2::new(-8.0, 0.0), Align2::RIGHT_CENTER, label, r.font(), r.tc);
                }
                zones.push((Hit::Branch(k), Rect::from_center_size(c, Vec2::splat(12.0))));
            }
        }
    }
    for i in 0..net.loads.len() {
        if net.loads[i].bus < net.buses.len() {
            let rect = draw_load(&r, i);
            zones.push((Hit::Load(i), sr(&r, rect)));
        }
    }
    for i in 0..net.gens.len() {
        if net.gens[i].bus < net.buses.len() {
            draw_gen(&r, i);
        }
    }
    for i in 0..net.buses.len() {
        let rect = draw_bus(&r, i);
        let mut z = sr(&r, rect);
        if z.height() < 10.0 {
            z = Rect::from_center_size(z.center(), Vec2::new(z.width(), 10.0));
        }
        zones.push((Hit::Bus(i), z));
    }

    let mut clicked = None;
    for (hit, rect) in zones {
        let id = match hit {
            Hit::Bus(i) => ui.id().with(("ml_bus", i)),
            Hit::Branch(i) => ui.id().with(("ml_br", i)),
            Hit::Load(i) => ui.id().with(("ml_ld", i)),
        };
        let resp = ui.interact(rect, id, Sense::click());
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if resp.clicked() {
            clicked = Some(hit);
        }
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;
    use ems_model::{Load, NeutralParams, Ph};

    fn lp(n: bool, pe: bool) -> LineParams {
        LineParams {
            neutral: n.then(NeutralParams::default),
            pe: pe.then(NeutralParams::default),
            ..Default::default()
        }
    }

    #[test]
    fn line_conductors_variants() {
        assert_eq!(line_conductors(&lp(false, false)), vec![0, 1, 2]);
        assert_eq!(line_conductors(&lp(true, false)), vec![0, 1, 2, 3]);
        assert_eq!(line_conductors(&lp(false, true)), vec![0, 1, 2, 4]);
        assert_eq!(line_conductors(&lp(true, true)), vec![0, 1, 2, 3, 4]);
    }

    #[test]
    fn load_terminals_variants() {
        assert_eq!(load_terminals(LoadConn::Wye, true), vec![0, 1, 2, 3]);
        assert_eq!(load_terminals(LoadConn::Wye, false), vec![0, 1, 2]);
        assert_eq!(load_terminals(LoadConn::Delta, true), vec![0, 1, 2]);
        assert_eq!(load_terminals(LoadConn::Phase(Ph::B), false), vec![1, 3]);
        assert_eq!(
            load_terminals(LoadConn::LineLine(Ph::C, Ph::A), true),
            vec![0, 2]
        );
    }

    #[test]
    fn rail_offset_centred() {
        assert_eq!(rail_offset(1, 3), 0.0);
        assert_eq!(rail_offset(0, 3), -RAIL_DY);
        assert_eq!(rail_offset(2, 3), RAIL_DY);
        assert!((rail_offset(0, 5) + 2.0 * RAIL_DY).abs() < 1e-6);
        assert!((rail_offset(0, 4) + 1.5 * RAIL_DY).abs() < 1e-6);
    }

    fn small_net() -> Network {
        let mut net = Network::new_empty("t", 22.0);
        let lv = net.add_bus("NN".into(), 0.4, [100.0, 300.0]);
        let lv2 = net.add_bus("NN2".into(), 0.4, [300.0, 300.0]);
        let t = TrafoParams {
            s_mva: 0.63,
            u_hv_kv: 22.0,
            u_lv_kv: 0.4,
            uk_pct: 4.0,
            pk_kw: 6.0,
            ..Default::default()
        };
        net.add_branch("T1".into(), 0, lv, BranchKind::Transformer(t))
            .unwrap();
        net.add_branch("L1".into(), lv, lv2, BranchKind::Line(lp(false, true)))
            .unwrap();
        net.add_load(Load {
            name: "z".into(),
            bus: lv2,
            conn: LoadConn::Delta,
            ..Default::default()
        })
        .unwrap();
        net
    }

    #[test]
    fn bus_conductors_rules() {
        let mut net = small_net();
        assert_eq!(bus_conductors(&net, 0), vec![0, 1, 2]); // VN
        assert_eq!(bus_conductors(&net, 1), vec![0, 1, 2, 3, 4]); // NN strana trafa + PE vedení
        assert_eq!(bus_conductors(&net, 2), vec![0, 1, 2, 4]);
        net.loads[0].conn = LoadConn::Phase(Ph::A);
        assert_eq!(bus_conductors(&net, 2), vec![0, 1, 2, 3, 4]);
        net.buses[0].bond_n_pe = true;
        assert_eq!(bus_conductors(&net, 0), vec![0, 1, 2, 3, 4]);
    }

    #[test]
    fn colors_and_layout() {
        assert_eq!(conductor_color(1, true), Color32::from_rgb(210, 210, 210));
        assert_eq!(conductor_color(1, false), L2);
        let net = small_net();
        let lay = Lay::new(&net);
        let t0 = lay.tap(&net, 1, Att::Br(0), 0);
        let t1 = lay.tap(&net, 1, Att::Br(0), 1);
        assert!(t1[0] > t0[0] && t1[1] > t0[1]);
    }

    #[test]
    fn example_parses_and_layouts() {
        if let Ok(net) = Network::from_ron(include_str!("../../../examples/ukazka.ron")) {
            let lay = Lay::new(&net);
            for b in 0..net.buses.len() {
                assert!(lay.conds[b].len() >= 3);
            }
        }
    }
}
