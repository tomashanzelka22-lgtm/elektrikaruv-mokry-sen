//! Okno „Selektivita“: graf t–I (log-log) pásem ochran na cestě k napájení a verdikt dvojic.

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Shape, Stroke, Vec2};
use ems_model::{Branch, Network};
use ems_solver::selektivita::{cesta_k_napajeni, selektivni, vypinaci_cas, vzdalenost_od_zdroje};
use ems_solver::ScResult;

const I_MIN: f64 = 1.0;
const I_MAX: f64 = 1.0e5;
const T_MIN: f64 = 0.01;
const T_MAX: f64 = 1.0e4;
const BARVY: [Color32; 6] = [
    Color32::from_rgb(220, 70, 60),
    Color32::from_rgb(60, 130, 220),
    Color32::from_rgb(60, 170, 90),
    Color32::from_rgb(230, 160, 40),
    Color32::from_rgb(160, 90, 200),
    Color32::from_rgb(40, 170, 180),
];

fn fmt_i(i: f64) -> String {
    if i >= 1000.0 { format!("{} kA", i / 1000.0) } else { format!("{i} A") }
}

fn fmt_t(t: f64) -> String {
    if t < 1.0 { format!("{t:.2} s").replace('.', ",") } else { format!("{t} s") }
}

/// (napájecí, vzdálený) konec větve; stejné pravidlo jako ve výpočtu zkratů.
fn konce(dist: &[usize], br: &Branch) -> (usize, usize) {
    if dist[br.to] < dist[br.from] { (br.to, br.from) } else { (br.from, br.to) }
}

/// Zobrazí okno pro větev `*vetev`. Zavřením se nastaví na None.
pub fn okno(ctx: &egui::Context, vetev: &mut Option<usize>, net: &Network, sc: Option<&ScResult>) {
    let Some(k) = *vetev else { return };
    let mut otevreno = true;
    egui::Window::new("Selektivita ochran").open(&mut otevreno).default_size([640.0, 560.0]).show(ctx, |ui| {
        let Some(br) = net.branches.get(k) else {
            ui.label("Větev už neexistuje.");
            return;
        };
        let cesta = cesta_k_napajeni(net, k);
        ui.label(format!("Větev „{}“, ochrany na cestě k napájení: {}", br.name, cesta.len()));
        if cesta.is_empty() {
            ui.label("Na cestě k napájení není žádná ochrana.");
            return;
        }
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width().max(400.0), 340.0), Sense::hover());
        let pl = Rect::from_min_max(rect.min + Vec2::new(60.0, 8.0), rect.max - Vec2::new(10.0, 24.0));
        let painter = ui.painter_at(rect);
        let xp = |i: f64| pl.left() + ((i.clamp(I_MIN, I_MAX).log10() - I_MIN.log10()) / (I_MAX.log10() - I_MIN.log10())) as f32 * pl.width();
        let yp = |t: f64| pl.bottom() - ((t.clamp(T_MIN, T_MAX).log10() - T_MIN.log10()) / (T_MAX.log10() - T_MIN.log10())) as f32 * pl.height();
        painter.rect_filled(pl, 0.0, ui.visuals().extreme_bg_color);
        let mrizka = Stroke::new(1.0_f32, Color32::from_gray(90));
        let txt = ui.visuals().text_color();
        for d in 0..=5 {
            let i = 10f64.powi(d);
            let x = xp(i);
            painter.line_segment([Pos2::new(x, pl.top()), Pos2::new(x, pl.bottom())], mrizka);
            painter.text(Pos2::new(x, pl.bottom() + 2.0), Align2::CENTER_TOP, fmt_i(i), FontId::proportional(10.0), txt);
        }
        for d in -2..=4 {
            let t = 10f64.powi(d);
            let y = yp(t);
            painter.line_segment([Pos2::new(pl.left(), y), Pos2::new(pl.right(), y)], mrizka);
            painter.text(Pos2::new(pl.left() - 3.0, y), Align2::RIGHT_CENTER, fmt_t(t), FontId::proportional(10.0), txt);
        }
        let p = painter.with_clip_rect(pl);
        const N: usize = 240;
        let vzorky: Vec<f64> = (0..=N).map(|j| I_MIN * (I_MAX / I_MIN).powf(j as f64 / N as f64)).collect();
        for (n, &b) in cesta.iter().enumerate() {
            let Some(prot) = net.branches[b].protection else { continue };
            let barva = BARVY[n % BARVY.len()];
            let mut mesh = egui::Mesh::default();
            let (mut horni, mut dolni) = (Vec::new(), Vec::new());
            for &i in &vzorky {
                if let Some((tmin, tmax)) = vypinaci_cas(&prot, i) {
                    let (a, b2) = (Pos2::new(xp(i), yp(tmax)), Pos2::new(xp(i), yp(tmin)));
                    let v = mesh.vertices.len() as u32;
                    let fill = barva.gamma_multiply(0.35);
                    mesh.colored_vertex(a, fill);
                    mesh.colored_vertex(b2, fill);
                    if !horni.is_empty() {
                        mesh.add_triangle(v - 2, v - 1, v);
                        mesh.add_triangle(v - 1, v, v + 1);
                    }
                    horni.push(a);
                    dolni.push(b2);
                }
            }
            p.add(Shape::mesh(mesh));
            p.add(Shape::line(horni, Stroke::new(1.5_f32, barva)));
            p.add(Shape::line(dolni, Stroke::new(1.5_f32, barva)));
        }
        let (dist, _) = vzdalenost_od_zdroje(net);
        if let Some(sc) = sc {
            let svisla = |i_a: f64, popis: String, barva: Color32| {
                if i_a.is_finite() && i_a >= I_MIN {
                    let x = xp(i_a);
                    p.line_segment([Pos2::new(x, pl.top()), Pos2::new(x, pl.bottom())], Stroke::new(1.5_f32, barva));
                    p.text(Pos2::new(x + 3.0, pl.top() + 2.0), Align2::LEFT_TOP, popis, FontId::proportional(11.0), barva);
                }
            };
            if let Some(r) = sc.buses.get(konce(&dist, br).0) {
                svisla(r.ik3_max_ka * 1e3, format!("Ik3max {:.2} kA", r.ik3_max_ka), Color32::from_rgb(255, 90, 90));
            }
            if let Some(r) = sc.buses.get(konce(&dist, br).1) {
                svisla(r.ik1_min_ka * 1e3, format!("Ik1min {:.3} kA", r.ik1_min_ka), Color32::from_rgb(90, 200, 255));
            }
        }
        painter.rect_stroke(pl, 0.0, Stroke::new(1.0_f32, txt), egui::StrokeKind::Inside);
        ui.horizontal_wrapped(|ui| {
            for (n, &b) in cesta.iter().enumerate() {
                if let Some(prot) = net.branches[b].protection {
                    ui.colored_label(BARVY[n % BARVY.len()], format!("■ {} ({})", prot.label(), net.branches[b].name));
                }
            }
        });
        ui.label("Přibližné křivky (ČSN EN 60898 / orientační gG), bez přepočtu přes transformátory. Pro návrh použij katalog výrobce.");
        ui.separator();
        ui.strong("Verdikt");
        if cesta.len() < 2 {
            ui.label("Jedna ochrana na cestě, není co porovnávat.");
        }
        for w in cesta.windows(2) {
            let (pod_b, nad_b) = (&net.branches[w[0]], &net.branches[w[1]]);
            let (Some(pod), Some(nad)) = (pod_b.protection, nad_b.protection) else { continue };
            let (ik, zdroj) = match sc.and_then(|s| s.buses.get(konce(&dist, pod_b).0)) {
                Some(r) if r.ik3_max_ka > 0.0 => (r.ik3_max_ka * 1e3, "Ik3max"),
                _ => (1.0e4, "10 kA (zkraty nespočítány)"),
            };
            let (ok, mez) = selektivni(&nad, &pod, ik);
            let hlava = format!("{} ({}) pod {} ({})", pod.label(), pod_b.name, nad.label(), nad_b.name);
            if ok {
                ui.colored_label(Color32::from_rgb(80, 190, 90), format!("{hlava}: selektivní do {:.2} kA ({zdroj})", ik / 1e3));
            } else {
                ui.colored_label(
                    Color32::from_rgb(230, 90, 70),
                    format!("{hlava}: NEselektivní od {:.0} A (do {:.2} kA {zdroj})", mez.unwrap_or(0.0), ik / 1e3),
                );
            }
        }
    });
    if !otevreno {
        *vetev = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn napajeci_konec_podle_topologie() {
        let br = Branch {
            name: "K".into(),
            from: 1,
            to: 0,
            kind: ems_model::BranchKind::Line(Default::default()),
            protection: None,
            from_port: None,
            to_port: None,
            znacka: None,
        };
        assert_eq!(konce(&[0, 1], &br), (0, 1));
        assert_eq!(konce(&[1, 0], &br), (1, 0));
    }
}
