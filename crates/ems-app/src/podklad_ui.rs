//! Podklad DXF: panel s nastavením a kreslení pod schéma.

use crate::dxf_import::{self, Podklad, Tvar};
use crate::view;
use eframe::egui::{self, Color32, FontId, Pos2, Stroke, Vec2};
use ems_model::{Network, PodkladNastaveni};
use std::collections::BTreeSet;

#[derive(Default)]
pub struct Stav {
    pub okno: bool,
    pub cesta: String,
    pub data: Option<Podklad>,
    pub skryte: BTreeSet<usize>,
    pub chyba: Option<String>,
}

impl Stav {
    /// Po otevření projektu načte entity znovu ze souboru uvedeného v projektu.
    pub fn z_projektu(net: &Network) -> Self {
        let mut s = Stav::default();
        if let Some(n) = &net.podklad {
            s.cesta = n.cesta.clone();
            match dxf_import::nacti(&n.cesta) {
                Ok(p) => s.data = Some(p),
                Err(e) => s.chyba = Some(e),
            }
        }
        s
    }

    fn nacti(&mut self, net: &mut Network) -> String {
        match dxf_import::nacti(&self.cesta) {
            Ok(p) => {
                let zprava = p.zprava();
                self.skryte.clear();
                self.data = Some(p);
                self.chyba = None;
                match net.podklad.as_mut() {
                    Some(n) => n.cesta = self.cesta.clone(),
                    None => {
                        net.podklad =
                            Some(PodkladNastaveni { cesta: self.cesta.clone(), meritko: 1.0, posun: [0.0, 0.0], viditelny: true, pruhlednost: 0.5 })
                    }
                }
                zprava
            }
            Err(e) => {
                self.chyba = Some(e.clone());
                format!("Podklad: {e}")
            }
        }
    }

    /// Okno podkladu; vrací stavovou zprávu, když se něco stalo.
    pub fn panel(&mut self, ctx: &egui::Context, net: &mut Network) -> Option<String> {
        let mut zprava = None;
        let mut otevreno = self.okno;
        egui::Window::new("Podklad DXF").open(&mut otevreno).default_width(320.0).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label("Soubor:");
                ui.add(egui::TextEdit::singleline(&mut self.cesta).desired_width(200.0));
                if ui.button("Načíst").clicked() {
                    zprava = Some(self.nacti(net));
                }
            });
            if let Some(e) = &self.chyba {
                ui.colored_label(Color32::from_rgb(220, 80, 80), e);
            }
            if let Some(p) = &self.data {
                ui.label(p.zprava());
            }
            if let Some(n) = net.podklad.as_mut() {
                ui.separator();
                ui.checkbox(&mut n.viditelny, "Viditelný");
                egui::Grid::new("podklad_nast").show(ui, |ui| {
                    ui.label("Měřítko (mm → svět)");
                    ui.add(egui::DragValue::new(&mut n.meritko).speed(0.01).range(0.0001..=1000.0));
                    ui.end_row();
                    ui.label("Posun X");
                    ui.add(egui::DragValue::new(&mut n.posun[0]).speed(1.0));
                    ui.end_row();
                    ui.label("Posun Y");
                    ui.add(egui::DragValue::new(&mut n.posun[1]).speed(1.0));
                    ui.end_row();
                    ui.label("Průhlednost (krytí)");
                    ui.add(egui::Slider::new(&mut n.pruhlednost, 0.05..=1.0));
                    ui.end_row();
                });
                if ui.button("Odebrat podklad").clicked() {
                    net.podklad = None;
                    self.data = None;
                    zprava = Some("Podklad odebrán.".into());
                }
            }
            if let (Some(p), Some(_)) = (&self.data, &net.podklad) {
                ui.separator();
                ui.label("Vrstvy:");
                egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                    for (i, v) in p.vrstvy.iter().enumerate() {
                        let mut on = !self.skryte.contains(&i);
                        if ui.checkbox(&mut on, v).changed() {
                            if on {
                                self.skryte.remove(&i);
                            } else {
                                self.skryte.insert(i);
                            }
                        }
                    }
                });
            }
        });
        self.okno = otevreno;
        zprava
    }

    /// Nakreslí podklad (volat před mřížkou a prvky).
    pub fn kresli(&self, painter: &egui::Painter, net: &Network, origin: Vec2, zoom: f32) {
        let (Some(p), Some(n)) = (&self.data, &net.podklad) else { return };
        if !n.viditelny {
            return;
        }
        let a = (n.pruhlednost.clamp(0.0, 1.0) * 255.0) as u8;
        let barva = Color32::from_rgba_unmultiplied(140, 140, 140, a);
        let stroke = Stroke::new(1.0_f32, barva);
        let m = n.meritko;
        // DXF má Y nahoru, editor dolů
        let s = |q: [f32; 2]| -> Pos2 { view::world_to_screen([q[0] * m + n.posun[0], -q[1] * m + n.posun[1]], origin, zoom) };
        for e in &p.entity {
            if self.skryte.contains(&e.vrstva) {
                continue;
            }
            match &e.tvar {
                Tvar::Cara(x, y) => {
                    painter.line_segment([s(*x), s(*y)], stroke);
                }
                Tvar::Lomena(v, zav) => {
                    let mut b: Vec<Pos2> = v.iter().map(|q| s(*q)).collect();
                    if *zav && b.len() > 2 {
                        b.push(b[0]);
                    }
                    painter.add(egui::Shape::line(b, stroke));
                }
                Tvar::Kruh(c, r) => {
                    painter.circle_stroke(s(*c), r * m * zoom, stroke);
                }
                Tvar::Oblouk(c, r, a0, a1) => {
                    let mut k = *a1 - *a0;
                    if k <= 0.0 {
                        k += 360.0;
                    }
                    let n_seg = ((k / 6.0).ceil() as usize).max(2);
                    let b: Vec<Pos2> = (0..=n_seg)
                        .map(|i| {
                            let t = (a0 + k * i as f32 / n_seg as f32).to_radians();
                            s([c[0] + r * t.cos(), c[1] + r * t.sin()])
                        })
                        .collect();
                    painter.add(egui::Shape::line(b, stroke));
                }
                Tvar::Text(q, v, t) => {
                    let h = v * m * zoom;
                    if h >= 5.0 && !t.is_empty() {
                        painter.text(s(*q), egui::Align2::LEFT_BOTTOM, t, FontId::proportional(h.min(200.0)), barva);
                    }
                }
            }
        }
    }
}
