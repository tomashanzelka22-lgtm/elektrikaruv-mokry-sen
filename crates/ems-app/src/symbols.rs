//! Schematické značky podle ČSN EN 60617 (jednopólové schéma).
//! Všechny funkce kreslí do `Painter` v obrazovkových souřadnicích; velikost = `s.scale` (1.0 = 100 %).

use eframe::egui::{
    self, pos2, vec2, Align2, Color32, FontId, Painter, Pos2, Rect, Sense, Shape, Stroke, Vec2,
};
use ems_model::{LoadConn, Ph, SwitchKind, TvarZnacky, VectorGroup, Znacka};

/// Styl kreslení.
#[derive(Debug, Clone, Copy)]
pub struct Sty {
    pub stroke: Stroke,
    /// Barva pozadí (výplň uvnitř značek, aby zakryla čáry).
    pub bg: Color32,
    /// Měřítko značky (zoom).
    pub scale: f32,
}

/// Jaké vodiče vedení má (pro značky vodičů na čáře).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Conductors {
    pub phases: u8,
    pub n: bool,
    pub pe: bool,
    /// N slouží zároveň jako PE (PEN).
    pub pen: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    Cable,
    Overhead,
}

// ───────────────────────── čistá geometrie (testovatelná) ─────────────────────────

/// Jednotkový vektor; pro nulový vstup vrací osu X.
fn unit(v: Vec2) -> Vec2 {
    let l = v.length();
    if l < 1e-6 {
        vec2(1.0, 0.0)
    } else {
        v / l
    }
}

/// Kolmice na `d` (otočení o +90°).
fn perp(d: Vec2) -> Vec2 {
    vec2(-d.y, d.x)
}

/// Kolmice mířící na obrazovce nahoru (u svislice doprava).
fn up_perp(d: Vec2) -> Vec2 {
    let q = perp(d);
    if q.y > 1e-6 || (q.y.abs() <= 1e-6 && q.x < 0.0) {
        -q
    } else {
        q
    }
}

/// Směr nezávislý na orientaci čáry (zleva doprava, svislice shora dolů).
fn canon_dir(d: Vec2) -> Vec2 {
    let d = unit(d);
    if d.x < -1e-6 || (d.x.abs() <= 1e-6 && d.y < 0.0) {
        -d
    } else {
        d
    }
}

/// Bod na úsečce a–b v poměru `t` (0..1).
fn point_along(a: Pos2, b: Pos2, t: f32) -> Pos2 {
    a + (b - a) * t
}

/// Otočení vektoru o úhel (rad).
fn rot(v: Vec2, ang: f32) -> Vec2 {
    let (s, c) = ang.sin_cos();
    vec2(v.x * c - v.y * s, v.x * s + v.y * c)
}

/// Koncové body šikmé úsečky se středem `c`, směrem `obl` a poloviční délkou `h`.
fn tick_ends(c: Pos2, obl: Vec2, h: f32) -> (Pos2, Pos2) {
    (c - obl * h, c + obl * h)
}

/// Posuny (podél čáry) `n` značek rozmístěných po `spacing` a vystředěných kolem 0.
fn centered_offsets(n: usize, spacing: f32) -> Vec<f32> {
    (0..n)
        .map(|i| (i as f32 - (n as f32 - 1.0) / 2.0) * spacing)
        .collect()
}

/// Body elipsy (osa `along` má poloosu `rx`, kolmá `ry`).
fn ellipse_pts(c: Pos2, along: Vec2, rx: f32, ry: f32, n: usize) -> Vec<Pos2> {
    let a = unit(along);
    let q = perp(a);
    (0..n)
        .map(|i| {
            let t = std::f32::consts::TAU * i as f32 / n as f32;
            c + a * (rx * t.cos()) + q * (ry * t.sin())
        })
        .collect()
}

/// Šrafy 45° v obdélníku w×h (lokální souřadnice, počátek vlevo nahoře):
/// úsečky rovnoběžné s osou „/“ s rozestupem `step` (měřeno po osách).
fn hatch_segments(w: f32, h: f32, step: f32) -> Vec<((f32, f32), (f32, f32))> {
    let mut out = Vec::new();
    // přímka u + v = k, u∈[0,w], v∈[0,h]
    let mut k = step;
    while k < w + h {
        let v0 = (k - w).max(0.0);
        let v1 = k.min(h);
        if v1 > v0 {
            out.push(((k - v0, v0), (k - v1, v1)));
        }
        k += step;
    }
    out
}

/// Body půlkruhových smyček tlumivky: `n` půlkruhů o poloměru `r` za sebou podél `d`,
/// první začíná v `start`, vyboulené na stranu `q`. Poslední bod leží na čáře.
fn reactor_arch_pts(start: Pos2, d: Vec2, q: Vec2, r: f32, n: usize, per_arch: usize) -> Vec<Pos2> {
    let mut pts = Vec::with_capacity(n * per_arch + 1);
    for i in 0..n {
        let c = start + d * (r * (2 * i + 1) as f32);
        for k in 0..=per_arch {
            if i > 0 && k == 0 {
                continue;
            }
            let t = std::f32::consts::PI * k as f32 / per_arch as f32;
            // t = 0: začátek půlkruhu (na čáře, "za" středem), t = π: konec
            pts.push(c - d * (r * t.cos()) + q * (r * t.sin()));
        }
    }
    pts
}

/// Konce lopatky spínače: (pata, špička). Zapnuto = lopatka leží na čáře a dosahuje na druhý kontakt,
/// vypnuto = lopatka je odklopená o ~30° a druhý kontakt nezasahuje.
fn blade_ends(lo: Pos2, hi: Pos2, d: Vec2, q: Vec2, closed: bool) -> (Pos2, Pos2) {
    if closed {
        (lo, hi)
    } else {
        let len = (hi - lo).length();
        (lo, lo + (d * 0.866 + q * 0.5) * (len * 1.6))
    }
}

// ───────────────────────── kreslicí pomůcky ─────────────────────────

fn st(s: &Sty) -> Stroke {
    Stroke::new(s.stroke.width * s.scale, s.stroke.color)
}

fn seg(p: &Painter, a: Pos2, b: Pos2, s: &Sty) {
    p.line_segment([a, b], st(s));
}

fn dot(p: &Painter, c: Pos2, r: f32, s: &Sty) {
    p.circle_filled(c, r * s.scale, s.stroke.color);
}

fn txt(p: &Painter, pos: Pos2, al: Align2, text: &str, size: f32, s: &Sty) {
    p.text(
        pos,
        al,
        text,
        FontId::proportional(size * s.scale),
        s.stroke.color,
    );
}

fn ring(p: &Painter, c: Pos2, along: Vec2, rx: f32, ry: f32, fill: Color32, s: &Sty) {
    p.add(Shape::convex_polygon(
        ellipse_pts(c, along, rx, ry, 32),
        fill,
        st(s),
    ));
}

/// „×“ se středem `c` (rameno `r`), osy `d` a jeho kolmice.
fn cross(p: &Painter, c: Pos2, d: Vec2, r: f32, s: &Sty) {
    let q = perp(d);
    seg(p, c - (d + q) * r, c + (d + q) * r, s);
    seg(p, c - (d - q) * r, c + (d - q) * r, s);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mark {
    Phase,
    N,
    Pe,
    Pen,
}

fn marks_for(c: Conductors) -> Vec<Mark> {
    let mut v = vec![Mark::Phase; c.phases as usize];
    if c.pen {
        v.push(Mark::Pen);
    } else {
        if c.n {
            v.push(Mark::N);
        }
        if c.pe {
            v.push(Mark::Pe);
        }
    }
    v
}

/// Značky vodičů (šikmé čárky) vystředěné v `mid` kolem čáry se směrem `dir`.
fn conductor_marks(p: &Painter, mid: Pos2, dir: Vec2, marks: &[Mark], spacing: f32, s: &Sty) {
    let d = canon_dir(dir);
    let obl = unit(d * 0.5 + up_perp(d) * 0.866);
    let h = 5.0 * s.scale;
    for (m, off) in marks
        .iter()
        .zip(centered_offsets(marks.len(), spacing * s.scale))
    {
        let c = mid + d * off;
        let (a, b) = tick_ends(c, obl, h);
        seg(p, a, b, s);
        let circle = |p: &Painter| {
            let r = 1.7 * s.scale;
            p.circle(b + obl * r, r, s.bg, st(s));
        };
        let bar = |p: &Painter| {
            let q = perp(obl) * (2.2 * s.scale);
            seg(p, b - q, b + q, s);
        };
        match m {
            Mark::Phase => {}
            Mark::N => circle(p),
            Mark::Pe => bar(p),
            Mark::Pen => {
                bar(p);
                circle(p);
            }
        }
    }
}

// ───────────────────────── značky ─────────────────────────

/// Přípojnice: tlustá úsečka a–b.
pub fn busbar(p: &Painter, a: Pos2, b: Pos2, s: &Sty) {
    let sc = s.scale;
    p.line_segment([a, b], Stroke::new(4.0 * sc, s.stroke.color));
    let d = unit(b - a);
    let q = perp(d);
    for e in [a, b] {
        let h = 3.2 * sc;
        let pts = vec![
            e - d * h - q * h,
            e + d * h - q * h,
            e + d * h + q * h,
            e - d * h + q * h,
        ];
        p.add(Shape::convex_polygon(pts, s.stroke.color, Stroke::NONE));
    }
}

/// Napájecí síť (soustava) připojená shora k bodu `at`.
pub fn grid_infeed(p: &Painter, at: Pos2, s: &Sty) {
    let sc = s.scale;
    let (w, h, stub) = (18.0 * sc, 12.0 * sc, 8.0 * sc);
    let tl = pos2(at.x - w / 2.0, at.y - stub - h);
    seg(p, at, at - vec2(0.0, stub), s);
    let rect = Rect::from_min_size(tl, vec2(w, h));
    p.rect_filled(rect, 0.0, s.bg);
    let hatch = Stroke::new(st(s).width * 0.6, s.stroke.color);
    for ((u0, v0), (u1, v1)) in hatch_segments(w, h, 4.0 * sc) {
        p.line_segment([tl + vec2(u0, v0), tl + vec2(u1, v1)], hatch);
    }
    p.add(Shape::closed_line(
        vec![
            rect.left_top(),
            rect.right_top(),
            rect.right_bottom(),
            rect.left_bottom(),
        ],
        st(s),
    ));
}

/// Dvouvinuťový transformátor mezi svorkami `hv` a `lv` (dva protínající se kruhy),
/// uvnitř značky zapojení vinutí (Y, D, uzel hvězdy vyveden).
pub fn transformer(p: &Painter, hv: Pos2, lv: Pos2, vg: VectorGroup, s: &Sty) {
    let sc = s.scale;
    let d = unit(lv - hv);
    let q = perp(d);
    let r = 11.0 * sc;
    let mid = point_along(hv, lv, 0.5);
    let off = 0.8 * r;
    let (c1, c2) = (mid - d * off, mid + d * off);
    seg(p, hv, c1 - d * r, s);
    seg(p, lv, c2 + d * r, s);
    p.circle(c1, r, s.bg, st(s));
    p.circle(c2, r, s.bg, st(s));
    p.circle_stroke(c1, r, st(s));

    let (hv_delta, lv_delta) = (vg.hv_delta(), vg.lv_delta());
    let (hv_neutral, lv_neutral) = match vg {
        VectorGroup::Dyn11 | VectorGroup::Dyn1 => (false, true),
        VectorGroup::YNyn0 => (true, true),
        VectorGroup::YNd11 => (true, false),
    };
    let k = 4.5 * sc;
    let winding = |c: Pos2, delta: bool, neutral: bool| {
        if delta {
            let a = c - d * k;
            let b = c + d * (0.6 * k) + q * (0.95 * k);
            let e = c + d * (0.6 * k) - q * (0.95 * k);
            p.add(Shape::closed_line(vec![a, b, e], st(s)));
        } else {
            for v in [d, rot(-d, 1.0472), rot(-d, -1.0472)] {
                seg(p, c, c + v * k, s);
            }
            if neutral {
                let end = c + q * (r * 0.72);
                seg(p, c, end, s);
                p.circle_filled(end, 1.4 * sc, s.stroke.color);
            }
        }
    };
    winding(c1, hv_delta, hv_neutral);
    winding(c2, lv_delta, lv_neutral);
}

/// Vedení a–b: kabel nebo venkovní vedení + značky vodičů (fáze, N, PE, PEN) uprostřed.
pub fn line(p: &Painter, a: Pos2, b: Pos2, kind: LineKind, c: Conductors, s: &Sty) {
    let sc = s.scale;
    let d = unit(b - a);
    seg(p, a, b, s);
    match kind {
        LineKind::Cable => {
            ring(
                p,
                point_along(a, b, 0.3),
                d,
                2.5 * sc,
                5.5 * sc,
                Color32::TRANSPARENT,
                s,
            );
        }
        LineKind::Overhead => {
            let q = up_perp(d);
            for t in [1.0 / 3.0, 2.0 / 3.0] {
                let c0 = point_along(a, b, t);
                seg(p, c0 - q * (4.0 * sc), c0 + q * (4.0 * sc), s);
                let cr = 1.8 * sc;
                p.circle(c0 + q * (4.0 * sc + cr), cr, s.bg, st(s));
            }
        }
    }
    conductor_marks(p, point_along(a, b, 0.5), d, &marks_for(c), 4.0, s);
}

/// Sériová tlumivka a–b (ČSN EN 60617: cívka = půlkruhové smyčky na čáře).
pub fn reactor(p: &Painter, a: Pos2, b: Pos2, s: &Sty) {
    let sc = s.scale;
    let d = unit(b - a);
    let q = up_perp(d);
    let r = 4.5 * sc;
    let n = 4;
    let len = (b - a).length();
    let span = 2.0 * r * n as f32;
    let mid = point_along(a, b, 0.5);
    if len < span + 4.0 {
        seg(p, a, b, s);
        return;
    }
    let start = mid - d * (span * 0.5);
    seg(p, a, start, s);
    seg(p, start + d * span, b, s);
    let pts = reactor_arch_pts(start, d, q, r, n, 10);
    p.add(Shape::line(pts, st(s)));
}

/// Spínací prvek a–b. `closed` = zapnuto (lopatka na čáře), jinak rozpojeno (odklopená lopatka).
/// Druh se pozná podle doplňku: vypínač = křížek na pevném kontaktu, stykač = oblouk na lopatce,
/// odpínač = příčka na lopatce, odpojovač = prostá lopatka.
pub fn switch(p: &Painter, a: Pos2, b: Pos2, kind: SwitchKind, closed: bool, s: &Sty) {
    let sc = s.scale;
    let d = unit(b - a);
    let q = up_perp(d);
    let mid = point_along(a, b, 0.5);
    let g = 9.0 * sc;
    let (lo, hi) = (mid - d * g, mid + d * g);
    seg(p, a, lo, s);
    seg(p, hi, b, s);
    let (foot, tip) = blade_ends(lo, hi, d, q, closed);
    seg(p, foot, tip, s);
    dot(p, lo, 1.4, s);
    dot(p, hi, 1.4, s);
    let along = point_along(foot, tip, 0.5);
    match kind {
        SwitchKind::Disconnector => {}
        SwitchKind::LoadBreak | SwitchKind::LvSwitch => {
            let n = perp(unit(tip - foot));
            seg(p, along - n * (3.0 * sc), along + n * (3.0 * sc), s);
        }
        SwitchKind::CircuitBreaker => cross(p, hi, d, 2.5 * sc, s),
        SwitchKind::Contactor => {
            let n = perp(unit(tip - foot));
            let pts: Vec<Pos2> = (0..=8)
                .map(|k| {
                    let t = std::f32::consts::PI * k as f32 / 8.0;
                    along + unit(tip - foot) * (3.0 * sc * t.cos()) + n * (3.0 * sc * t.sin())
                })
                .collect();
            p.add(Shape::line(pts, st(s)));
        }
    }
}

/// Mezera v čáře (vyplněná pozadím) + pomocná geometrie jističe; vrací (dolní, horní, konec lopatky).
fn switch_gap(p: &Painter, at: Pos2, d: Vec2, s: &Sty) -> (Pos2, Pos2) {
    let g = 6.0 * s.scale;
    let lo = at - d * g;
    let hi = at + d * g;
    p.line_segment([lo, hi], Stroke::new(st(s).width + 3.0 * s.scale, s.bg));
    (lo, hi)
}

/// Jistič na čáře v bodě `at`, `dir` = jednotkový směr čáry.
pub fn mcb(p: &Painter, at: Pos2, dir: Vec2, s: &Sty) {
    let sc = s.scale;
    let d = unit(dir);
    let (lo, hi) = switch_gap(p, at, d, s);
    let blade_end = at + d * (0.5 * 6.0 * sc) + up_perp(d) * (6.0 * sc);
    seg(p, lo, blade_end, s);
    dot(p, lo, 1.1, s);
    cross(p, hi, d, 2.0 * sc, s);
}

/// Pojistka na čáře v bodě `at`.
pub fn fuse(p: &Painter, at: Pos2, dir: Vec2, s: &Sty) {
    let sc = s.scale;
    let d = unit(dir);
    let q = perp(d);
    let (hl, hw) = (7.0 * sc, 3.0 * sc);
    seg(p, at - d * (hl + 3.0 * sc), at + d * (hl + 3.0 * sc), s);
    let pts = vec![
        at - d * hl - q * hw,
        at + d * hl - q * hw,
        at + d * hl + q * hw,
        at - d * hl + q * hw,
    ];
    p.add(Shape::convex_polygon(pts, s.bg, st(s)));
    seg(p, at - d * hl, at + d * hl, s);
}

/// Proudový chránič (RCD) na čáře v bodě `at`.
pub fn rcd(p: &Painter, at: Pos2, dir: Vec2, s: &Sty) {
    let sc = s.scale;
    let d = unit(dir);
    mcb(p, at, d, s);
    let c = at - d * (14.0 * sc);
    ring(p, c, d, 3.0 * sc, 6.0 * sc, Color32::TRANSPARENT, s);
    let q = up_perp(d);
    txt(
        p,
        c + q * (10.0 * sc) - d * (2.0 * sc),
        Align2::CENTER_CENTER,
        "ΔI",
        8.0,
        s,
    );
}

/// Tři vodorovné čáry klesající délky; `top` = y první, `half` = poloviční délky, `gap` = rozestup.
fn earth_bars(p: &Painter, x: f32, top: f32, half: [f32; 3], gap: f32, s: &Sty) {
    for (i, h) in half.iter().enumerate() {
        let y = top + gap * i as f32;
        seg(p, pos2(x - h, y), pos2(x + h, y), s);
    }
}

/// Uzemnění (zemnič) visící dolů z bodu `at`.
pub fn earth(p: &Painter, at: Pos2, s: &Sty) {
    let sc = s.scale;
    let top = at.y + 6.0 * sc;
    seg(p, at, pos2(at.x, top), s);
    earth_bars(p, at.x, top, [7.0 * sc, 4.5 * sc, 2.0 * sc], 3.5 * sc, s);
}

/// Ochranné uzemnění / spojení s PE (značka ochranného vodiče) v bodě `at`.
pub fn protective_earth(p: &Painter, at: Pos2, s: &Sty) {
    let sc = s.scale;
    let r = 9.0 * sc;
    let c = pos2(at.x, at.y + 4.0 * sc + r);
    seg(p, at, pos2(at.x, at.y + 4.0 * sc), s);
    p.circle(c, r, s.bg, st(s));
    let top = c.y - 3.5 * sc;
    seg(p, pos2(c.x, c.y - r), pos2(c.x, top), s);
    earth_bars(p, c.x, top, [5.0 * sc, 3.2 * sc, 1.4 * sc], 3.0 * sc, s);
}

/// Rozdělení PEN na N + PE v bodě `at`.
pub fn pen_split(p: &Painter, at: Pos2, s: &Sty) {
    let sc = s.scale;
    dot(p, at, 2.5, s);
    let l = at + vec2(-8.0 * sc, 10.0 * sc);
    let r = at + vec2(8.0 * sc, 10.0 * sc);
    seg(p, at, l, s);
    seg(p, at, r, s);
    txt(
        p,
        l + vec2(-1.5 * sc, 0.0),
        Align2::RIGHT_CENTER,
        "N",
        7.0,
        s,
    );
    txt(
        p,
        r + vec2(1.5 * sc, 0.0),
        Align2::LEFT_CENTER,
        "PE",
        7.0,
        s,
    );
}

/// Zátěž připojená k bodu `at` (visí dolů): značka spotřebiče + počet vodičů podle zapojení.
pub fn load(p: &Painter, at: Pos2, conn: LoadConn, s: &Sty) {
    let sc = s.scale;
    let tip = at + vec2(0.0, 18.0 * sc);
    let base = tip.y - 5.0 * sc;
    seg(p, at, pos2(at.x, base), s);
    p.add(Shape::convex_polygon(
        vec![
            tip,
            pos2(at.x - 3.0 * sc, base),
            pos2(at.x + 3.0 * sc, base),
        ],
        s.stroke.color,
        Stroke::NONE,
    ));
    let (marks, label): (Vec<Mark>, Option<String>) = match conn {
        LoadConn::Wye => (vec![Mark::Phase, Mark::Phase, Mark::Phase, Mark::N], None),
        LoadConn::Delta => (vec![Mark::Phase; 3], None),
        LoadConn::Phase(ph) => (vec![Mark::Phase, Mark::N], Some(ph_label(ph).to_string())),
        LoadConn::LineLine(a, b) => (
            vec![Mark::Phase; 2],
            Some(format!("{}–{}", ph_label(a), ph_label(b))),
        ),
    };
    let mid = pos2(at.x, at.y + 7.0 * sc);
    conductor_marks(p, mid, vec2(0.0, 1.0), &marks, 3.4, s);
    if let Some(t) = label {
        txt(
            p,
            mid + vec2(9.0 * sc, 0.0),
            Align2::LEFT_CENTER,
            &t,
            8.0,
            s,
        );
    }
}

/// Zdroj / generátor v bodě `at`.
pub fn generator(p: &Painter, at: Pos2, s: &Sty) {
    let sc = s.scale;
    let r = 10.0 * sc;
    let c = pos2(at.x, at.y + 6.0 * sc + r);
    seg(p, at, pos2(at.x, c.y - r), s);
    p.circle(c, r, s.bg, st(s));
    txt(
        p,
        c - vec2(0.0, 2.5 * sc),
        Align2::CENTER_CENTER,
        "G",
        10.0,
        s,
    );
    txt(
        p,
        c + vec2(0.0, 4.5 * sc),
        Align2::CENTER_CENTER,
        "~",
        9.0,
        s,
    );
}

/// Asynchronní motor pod bodem `at`: kruh s písmenem M.
pub fn motor(p: &Painter, at: Pos2, s: &Sty) {
    let sc = s.scale;
    let r = 10.0 * sc;
    let c = pos2(at.x, at.y + 6.0 * sc + r);
    seg(p, at, pos2(at.x, c.y - r), s);
    p.circle(c, r, s.bg, st(s));
    txt(p, c, Align2::CENTER_CENTER, "M", 10.0, s);
}

// ───────────────────────── vlastní značky ─────────────────────────

/// Obrys vlastní značky se středem `c` a poloviční velikostí `half` (None = kruh/elipsa, kreslí se zvlášť).
fn znacka_body(tvar: TvarZnacky, c: Pos2, half: Vec2) -> Option<Vec<Pos2>> {
    match tvar {
        TvarZnacky::Obdelnik => Some(vec![
            c + vec2(-half.x, -half.y),
            c + vec2(half.x, -half.y),
            c + vec2(half.x, half.y),
            c + vec2(-half.x, half.y),
        ]),
        TvarZnacky::Kosoctverec => Some(vec![
            c + vec2(0.0, -half.y),
            c + vec2(half.x, 0.0),
            c + vec2(0.0, half.y),
            c + vec2(-half.x, 0.0),
        ]),
        TvarZnacky::Trojuhelnik => Some(vec![
            c + vec2(0.0, -half.y),
            c + vec2(half.x, half.y),
            c + vec2(-half.x, half.y),
        ]),
        TvarZnacky::Kruh => None,
    }
}

/// Vlastní značka (tvar + text uvnitř) se středem `c`; velikost `half` je v bodech při měřítku 1.
pub fn znacka(p: &Painter, c: Pos2, half: Vec2, z: &Znacka, s: &Sty) {
    let h = half * s.scale;
    match znacka_body(z.tvar, c, h) {
        Some(pts) => {
            p.add(Shape::convex_polygon(pts, s.bg, st(s)));
        }
        None => ring(p, c, vec2(1.0, 0.0), h.x, h.y, s.bg, s),
    }
    // v trojúhelníku je text níž, kde je víc místa
    let dy = if z.tvar == TvarZnacky::Trojuhelnik { h.y * 0.3 } else { 0.0 };
    txt(p, c + vec2(0.0, dy), Align2::CENTER_CENTER, &z.text, 8.0, s);
}

/// Sériový prvek a–b s vlastní značkou uprostřed.
pub fn znacka_serial(p: &Painter, a: Pos2, b: Pos2, z: &Znacka, s: &Sty) {
    // značka je vyplněná, takže překryje čáru pod sebou
    seg(p, a, b, s);
    znacka(p, point_along(a, b, 0.5), vec2(15.0, 9.0), z, s);
}

/// Zátěž nebo zdroj pod bodem `at` (visí dolů) s vlastní značkou.
pub fn znacka_below(p: &Painter, at: Pos2, z: &Znacka, s: &Sty) {
    let sc = s.scale;
    let half = vec2(15.0, 10.0);
    let c = pos2(at.x, at.y + 8.0 * sc + half.y * sc);
    seg(p, at, pos2(at.x, c.y - half.y * sc), s);
    znacka(p, c, half, z, s);
}

/// Krátký text fáze pro popisky ("L1", "L2", "L3").
pub fn ph_label(ph: Ph) -> &'static str {
    match ph {
        Ph::A => "L1",
        Ph::B => "L2",
        Ph::C => "L3",
    }
}

/// Legenda všech značek (do bočního panelu).
pub fn legend(ui: &mut egui::Ui) {
    type Draw = fn(&Painter, Rect, &Sty);
    fn hline(p: &Painter, r: Rect, s: &Sty) {
        p.line_segment(
            [
                pos2(r.left() + 3.0, r.center().y),
                pos2(r.right() - 3.0, r.center().y),
            ],
            s.stroke,
        );
    }
    fn cable(p: &Painter, r: Rect, s: &Sty, c: Conductors) {
        line(
            p,
            pos2(r.left() + 4.0, r.center().y),
            pos2(r.right() - 4.0, r.center().y),
            LineKind::Cable,
            c,
            s,
        );
    }
    let rows: Vec<(&str, Draw)> = vec![
        ("Přípojnice", |p, r, s| {
            busbar(
                p,
                pos2(r.left() + 6.0, r.center().y),
                pos2(r.right() - 6.0, r.center().y),
                s,
            )
        }),
        ("Napájecí síť", |p, r, s| {
            grid_infeed(p, pos2(r.center().x, r.top() + 28.0), s)
        }),
        ("Transformátor Dyn11", |p, r, s| {
            transformer(
                p,
                pos2(r.center().x, r.top() + 1.0),
                pos2(r.center().x, r.bottom() - 1.0),
                VectorGroup::Dyn11,
                s,
            )
        }),
        ("Transformátor YNd11", |p, r, s| {
            transformer(
                p,
                pos2(r.center().x, r.top() + 1.0),
                pos2(r.center().x, r.bottom() - 1.0),
                VectorGroup::YNd11,
                s,
            )
        }),
        ("Kabel (3L+N+PE)", |p, r, s| {
            cable(
                p,
                r,
                s,
                Conductors {
                    phases: 3,
                    n: true,
                    pe: true,
                    pen: false,
                },
            )
        }),
        ("Kabel PEN (3L+PEN)", |p, r, s| {
            cable(
                p,
                r,
                s,
                Conductors {
                    phases: 3,
                    n: false,
                    pe: false,
                    pen: true,
                },
            )
        }),
        ("Venkovní vedení", |p, r, s| {
            line(
                p,
                pos2(r.left() + 4.0, r.center().y + 4.0),
                pos2(r.right() - 4.0, r.center().y + 4.0),
                LineKind::Overhead,
                Conductors {
                    phases: 3,
                    n: true,
                    pe: false,
                    pen: false,
                },
                s,
            )
        }),
        ("Tlumivka", |p, r, s| {
            reactor(p, pos2(r.left() + 2.0, r.center().y), pos2(r.right() - 2.0, r.center().y), s)
        }),
        ("Vypínač (zapnuto)", |p, r, s| {
            switch(p, pos2(r.left() + 2.0, r.center().y), pos2(r.right() - 2.0, r.center().y), SwitchKind::CircuitBreaker, true, s)
        }),
        ("Odpojovač (vypnuto)", |p, r, s| {
            switch(p, pos2(r.left() + 2.0, r.center().y), pos2(r.right() - 2.0, r.center().y), SwitchKind::Disconnector, false, s)
        }),
        ("Jistič", |p, r, s| {
            hline(p, r, s);
            mcb(p, r.center(), vec2(1.0, 0.0), s)
        }),
        ("Pojistka", |p, r, s| {
            hline(p, r, s);
            fuse(p, r.center(), vec2(1.0, 0.0), s)
        }),
        ("Proudový chránič", |p, r, s| {
            hline(p, r, s);
            rcd(p, r.center() + vec2(8.0, 0.0), vec2(1.0, 0.0), s)
        }),
        ("Uzemnění", |p, r, s| {
            earth(p, pos2(r.center().x, r.top() + 5.0), s)
        }),
        ("Ochranné uzemnění", |p, r, s| {
            protective_earth(p, pos2(r.center().x, r.top() + 4.0), s)
        }),
        ("Rozdělení PEN", |p, r, s| {
            pen_split(p, pos2(r.center().x - 6.0, r.top() + 8.0), s)
        }),
        ("Zátěž 3f", |p, r, s| {
            load(p, pos2(r.center().x, r.top() + 5.0), LoadConn::Wye, s)
        }),
        ("Zátěž 1f L1", |p, r, s| {
            load(
                p,
                pos2(r.center().x - 8.0, r.top() + 5.0),
                LoadConn::Phase(Ph::A),
                s,
            )
        }),
        ("Generátor", |p, r, s| {
            generator(p, pos2(r.center().x, r.top() + 2.0), s)
        }),
    ];
    let sty = Sty {
        stroke: Stroke::new(1.3_f32, ui.visuals().text_color()),
        bg: ui.visuals().panel_fill,
        scale: 0.8,
    };
    for (label, draw) in rows {
        ui.horizontal(|ui| {
            let (resp, painter) = ui.allocate_painter(vec2(60.0, 34.0), Sense::hover());
            draw(&painter, resp.rect, &sty);
            ui.label(label);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn perp_je_kolma_a_jednotkova() {
        let d = unit(vec2(3.0, 4.0));
        let q = perp(d);
        assert!(close(d.dot(q), 0.0));
        assert!(close(q.length(), 1.0));
    }

    #[test]
    fn unit_nulovy_vektor() {
        assert_eq!(unit(Vec2::ZERO), vec2(1.0, 0.0));
    }

    #[test]
    fn up_perp_mirí_nahoru() {
        assert!(up_perp(vec2(1.0, 0.0)).y < 0.0);
        assert!(up_perp(vec2(-1.0, 0.0)).y < 0.0);
        assert!(up_perp(vec2(0.0, 1.0)).x > 0.0);
        assert!(up_perp(vec2(0.0, -1.0)).x > 0.0);
    }

    #[test]
    fn canon_dir_nezavisla_na_orientaci() {
        assert_eq!(canon_dir(vec2(-1.0, 0.0)), vec2(1.0, 0.0));
        assert_eq!(canon_dir(vec2(0.0, -2.0)), vec2(0.0, 1.0));
        assert_eq!(canon_dir(vec2(0.0, 1.0)), vec2(0.0, 1.0));
    }

    #[test]
    fn point_along_pulka_a_okraje() {
        let (a, b) = (pos2(0.0, 0.0), pos2(10.0, 20.0));
        assert_eq!(point_along(a, b, 0.0), a);
        assert_eq!(point_along(a, b, 1.0), b);
        assert_eq!(point_along(a, b, 0.5), pos2(5.0, 10.0));
    }

    #[test]
    fn tick_ends_stred_a_delka() {
        let (p0, p1) = tick_ends(pos2(5.0, 5.0), vec2(0.0, 1.0), 3.0);
        assert_eq!(p0, pos2(5.0, 2.0));
        assert_eq!(p1, pos2(5.0, 8.0));
    }

    #[test]
    fn rot_o_90_stupnu() {
        let v = rot(vec2(1.0, 0.0), std::f32::consts::FRAC_PI_2);
        assert!(close(v.x, 0.0) && close(v.y, 1.0));
    }

    #[test]
    fn centered_offsets_symetricke() {
        assert!(centered_offsets(0, 4.0).is_empty());
        assert_eq!(centered_offsets(1, 4.0), vec![0.0]);
        assert_eq!(centered_offsets(4, 4.0), vec![-6.0, -2.0, 2.0, 6.0]);
    }

    #[test]
    fn marks_for_pen_nahrazuje_n_a_pe() {
        let c = Conductors {
            phases: 3,
            n: true,
            pe: true,
            pen: true,
        };
        assert_eq!(
            marks_for(c),
            vec![Mark::Phase, Mark::Phase, Mark::Phase, Mark::Pen]
        );
        let c = Conductors {
            phases: 3,
            n: true,
            pe: true,
            pen: false,
        };
        assert_eq!(marks_for(c).len(), 5);
    }

    #[test]
    fn ellipse_pts_lezi_na_elipse() {
        let pts = ellipse_pts(pos2(1.0, 1.0), vec2(1.0, 0.0), 2.0, 3.0, 16);
        assert_eq!(pts.len(), 16);
        for q in pts {
            let (x, y) = ((q.x - 1.0) / 2.0, (q.y - 1.0) / 3.0);
            assert!(close(x * x + y * y, 1.0));
        }
    }

    #[test]
    fn hatch_segments_v_obdelniku_a_45_stupnu() {
        let (w, h) = (18.0, 12.0);
        let segs = hatch_segments(w, h, 4.0);
        assert!(!segs.is_empty());
        for ((u0, v0), (u1, v1)) in segs {
            for (u, v) in [(u0, v0), (u1, v1)] {
                assert!(u >= -1e-4 && u <= w + 1e-4 && v >= -1e-4 && v <= h + 1e-4);
            }
            assert!(close((u1 - u0).abs(), (v1 - v0).abs()));
        }
    }

    #[test]
    fn reactor_smycky_na_care_a_nahoru() {
        let d = vec2(1.0, 0.0);
        let q = up_perp(d);
        let pts = reactor_arch_pts(pos2(0.0, 0.0), d, q, 4.0, 3, 8);
        assert_eq!(pts.len(), 3 * 8 + 1);
        assert!(close(pts[0].x, 0.0) && close(pts[0].y, 0.0));
        assert!(close(pts.last().unwrap().x, 24.0) && close(pts.last().unwrap().y, 0.0));
        // vybočení jen na jednu stranu (nahoru = záporné y), nejvýš poloměr
        assert!(pts.iter().all(|p| p.y <= 1e-4 && p.y >= -4.0 - 1e-4));
    }

    #[test]
    fn lopatka_zapnuta_dosahne_vypnuta_ne() {
        let (lo, hi) = (pos2(0.0, 0.0), pos2(10.0, 0.0));
        let (d, q) = (vec2(1.0, 0.0), vec2(0.0, -1.0));
        let (_, tip) = blade_ends(lo, hi, d, q, true);
        assert_eq!(tip, hi);
        let (_, tip) = blade_ends(lo, hi, d, q, false);
        assert!(tip.y < -1.0 && (tip - hi).length() > 1.0);
    }

    #[test]
    fn ph_label_texty() {
        assert_eq!(ph_label(Ph::A), "L1");
        assert_eq!(ph_label(Ph::C), "L3");
    }

    #[test]
    fn znacka_body_shapes() {
        let c = pos2(10.0, 10.0);
        let h = vec2(15.0, 9.0);
        assert_eq!(znacka_body(TvarZnacky::Obdelnik, c, h).unwrap().len(), 4);
        assert_eq!(znacka_body(TvarZnacky::Kosoctverec, c, h).unwrap().len(), 4);
        assert_eq!(znacka_body(TvarZnacky::Trojuhelnik, c, h).unwrap().len(), 3);
        assert!(znacka_body(TvarZnacky::Kruh, c, h).is_none());
    }
}
