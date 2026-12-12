//! Okno denní časové simulace: graf výkonu z napájení, graf napětí, tabulka větví.

use ems_model::Network;
use ems_solver::simulace::{simuluj_den, souhrn, KrokVysledek, Souhrn};
use eframe::egui::{self, pos2, Align2, Color32, FontId, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2};

#[derive(Default)]
pub struct Stav {
    pub otevreno: bool,
    data: Option<Result<(Vec<KrokVysledek>, Souhrn), String>>,
}

impl Stav {
    /// Otevře okno a přepočítá simulaci pro aktuální síť.
    pub fn spust(&mut self, net: &Network) {
        self.otevreno = true;
        self.data = Some(match simuluj_den(net) {
            Ok(k) => {
                let s = souhrn(net, &k);
                Ok((k, s))
            }
            Err(e) => Err(e.to_string()),
        });
    }
}

const CERVENA: Color32 = Color32::from_rgb(220, 50, 50);

fn cas(k: usize) -> String {
    format!("{:02}:{:02}", k / 4, (k % 4) * 15)
}

pub fn okno(ctx: &egui::Context, st: &mut Stav, net: &Network) {
    if !st.otevreno {
        return;
    }
    let mut otevreno = true;
    let mut znovu = false;
    egui::Window::new("Simulace dne").open(&mut otevreno).default_size([720.0, 700.0]).show(ctx, |ui| {
        if ui.button("Přepočítat").clicked() {
            znovu = true;
        }
        match &st.data {
            None => {}
            Some(Err(e)) => {
                ui.colored_label(CERVENA, format!("Simulace selhala: {e}"));
            }
            Some(Ok((kroky, s))) => {
                egui::ScrollArea::vertical().show(ui, |ui| obsah(ui, kroky, s));
            }
        }
    });
    st.otevreno = otevreno;
    if znovu {
        st.spust(net);
    }
}

fn obsah(ui: &mut Ui, kroky: &[KrokVysledek], s: &Souhrn) {
    let mimo = (s.nejhorsi_u_pct - 100.0).abs() > 10.0;
    ui.horizontal_wrapped(|ui| {
        let t = format!("Nejhorší napětí: {:.1} % v {}", s.nejhorsi_u_pct, cas(s.nejhorsi_u_kdy));
        if mimo { ui.colored_label(CERVENA, t); } else { ui.label(t); }
        ui.label(format!("| odběr {:.1} kWh, dodávka {:.1} kWh", s.odber_kwh, s.dodavka_kwh));
    });
    if kroky.iter().any(|k| k.omezeno) {
        ui.colored_label(CERVENA, "V některých čtvrthodinách síť zátěž neunese (výsledek pro zmenšenou zátěž).");
    }

    ui.strong("Výkon z napájení [kW] (záporný = přetok do sítě)");
    let p: Vec<f64> = kroky.iter().map(|k| k.napajeni_p_mw * 1000.0).collect();
    let q: Vec<f64> = kroky.iter().map(|k| k.napajeni_q_mvar * 1000.0).collect();
    graf(ui, &[(&p, Color32::from_rgb(60, 130, 220), "P"), (&q, Color32::from_rgb(220, 150, 40), "Q [kvar]")], None);

    ui.add_space(8.0);
    ui.strong("Napětí na přípojnicích [% jmenovitého] – min / max");
    let umin: Vec<f64> = kroky.iter().map(|k| k.u_min_pct).collect();
    let umax: Vec<f64> = kroky.iter().map(|k| k.u_max_pct).collect();
    graf(ui, &[(&umin, Color32::from_rgb(60, 130, 220), "min"), (&umax, Color32::from_rgb(60, 170, 90), "max")], Some((90.0, 110.0)));

    ui.add_space(8.0);
    ui.strong("Větve – maximální zatížení");
    egui::Grid::new("sim_vetve").striped(true).show(ui, |ui| {
        ui.strong("Větev");
        ui.strong("Max [%]");
        ui.strong("Kdy");
        ui.end_row();
        for v in &s.vetve {
            ui.label(&v.nazev);
            match v.max_pct {
                Some(p) => {
                    let t = format!("{p:.1}");
                    if p > 100.0 { ui.colored_label(CERVENA, t); } else { ui.label(t); }
                    ui.label(cas(v.kdy));
                }
                None => {
                    ui.label("–");
                    ui.label("–");
                }
            }
            ui.end_row();
        }
    });
}

/// Čárový graf přes 24 h. `pevne` = pevný rozsah osy y a červená pásma mimo ±10 % kolem 100.
fn graf(ui: &mut Ui, rady: &[(&[f64], Color32, &str)], pevne: Option<(f64, f64)>) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width().max(300.0), 170.0), Sense::hover());
    let p = ui.painter_at(rect);
    let plot = Rect::from_min_max(rect.min + Vec2::new(46.0, 6.0), rect.max - Vec2::new(8.0, 20.0));
    p.rect_filled(plot, 0.0, ui.visuals().extreme_bg_color);
    let (mut lo, mut hi) = pevne.unwrap_or((f64::MAX, f64::MIN));
    if pevne.is_none() {
        for (d, _, _) in rady {
            for &v in *d {
                lo = lo.min(v);
                hi = hi.max(v);
            }
        }
        lo = lo.min(0.0);
        if hi - lo < 1e-9 {
            hi = lo + 1.0;
        }
    } else {
        for (d, _, _) in rady {
            for &v in *d {
                lo = lo.min(v - 1.0);
                hi = hi.max(v + 1.0);
            }
        }
    }
    let x = |k: f64| plot.left() + (k / 24.0) as f32 * plot.width();
    let y = |v: f64| plot.bottom() - ((v - lo) / (hi - lo)) as f32 * plot.height();
    let mriz = ui.visuals().widgets.noninteractive.bg_stroke;
    let f = FontId::proportional(10.0);
    let tx = ui.visuals().text_color();
    for h in (0..=24).step_by(3) {
        let xx = x(h as f64);
        p.line_segment([pos2(xx, plot.top()), pos2(xx, plot.bottom())], mriz);
        p.text(pos2(xx, plot.bottom() + 2.0), Align2::CENTER_TOP, format!("{h}"), f.clone(), tx);
    }
    for i in 0..=4 {
        let v = lo + (hi - lo) * i as f64 / 4.0;
        p.line_segment([pos2(plot.left(), y(v)), pos2(plot.right(), y(v))], mriz);
        p.text(pos2(plot.left() - 3.0, y(v)), Align2::RIGHT_CENTER, format!("{v:.0}"), f.clone(), tx);
    }
    if pevne.is_some() {
        for lim in [90.0, 110.0] {
            if lim >= lo && lim <= hi {
                p.line_segment([pos2(plot.left(), y(lim)), pos2(plot.right(), y(lim))], Stroke::new(1.0_f32, CERVENA));
            }
        }
    }
    for (d, barva, _) in rady {
        let body: Vec<Pos2> = d.iter().enumerate().map(|(k, v)| pos2(x(k as f64 / 4.0), y(*v))).collect();
        p.add(Shape::line(body.clone(), Stroke::new(1.6_f32, *barva)));
        if pevne.is_some() {
            for (b, v) in body.iter().zip(d.iter()) {
                if (*v - 100.0).abs() > 10.0 {
                    p.circle_filled(*b, 3.0, CERVENA);
                }
            }
        }
    }
    let mut lx = plot.left() + 6.0;
    for (_, barva, n) in rady {
        p.text(pos2(lx, plot.top() + 2.0), Align2::LEFT_TOP, *n, f.clone(), *barva);
        lx += 60.0;
    }
}
