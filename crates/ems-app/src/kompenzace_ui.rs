//! Sekce „Kompenzace účiníku“ v panelu přípojnice.

use eframe::egui;
use ems_model::Network;
use ems_solver::kompenzace::{bilance_uzlu, navrhni_baterii, potreba_kvar};

fn cos_fi(p: f64, q: f64) -> f64 {
    let s = p.hypot(q);
    if s < 1e-9 { 1.0 } else { p / s }
}

/// Vykreslí sekci; vrátí `Some((typ, počet))`, když uživatel klikl na „Přidat baterii“.
pub fn kompenzace_ui(
    ui: &mut egui::Ui,
    net: &Network,
    bus: usize,
) -> Option<(&'static ems_model::zdroje_lib::KompenzaceType, usize)> {
    let mut akce = None;
    egui::CollapsingHeader::new("Kompenzace účiníku").id_salt(("kompenzace", bus)).show(ui, |ui| {
        let id = egui::Id::new("kompenzace_cos_cil");
        let mut cil: f64 = ui.data_mut(|d| *d.get_temp_mut_or(id, 0.95_f64));
        let (p, q) = bilance_uzlu(net, Some(bus));
        let (pn, qn) = bilance_uzlu(net, None);
        ui.label(format!("Přípojnice: P {p:.1} kW, Q {q:.1} kvar, cos φ {:.3}", cos_fi(p, q)));
        ui.label(format!("Celá síť: P {pn:.1} kW, Q {qn:.1} kvar, cos φ {:.3}", cos_fi(pn, qn)));
        ui.horizontal(|ui| {
            ui.label("Cílový cos φ");
            ui.add(egui::DragValue::new(&mut cil).speed(0.005).range(0.5..=1.0).max_decimals(3));
        });
        ui.data_mut(|d| d.insert_temp(id, cil));
        let qc = potreba_kvar(p, q, cil);
        ui.label(format!("Potřebné Qc: {qc:.1} kvar"));
        if qc <= 0.0 {
            return;
        }
        match navrhni_baterii(qc, net.buses[bus].v_nom_kv) {
            Some(b) => {
                let pocet = (qc / (b.q_mvar.abs() * 1e3)).ceil().max(1.0) as usize;
                ui.label(format!("Návrh: {} × {} ({:.1} kvar)", pocet, b.name, b.q_mvar.abs() * 1e3));
                if ui.button("Přidat baterii").clicked() {
                    akce = Some((b, pocet));
                }
            }
            None => {
                ui.label("V knihovně není baterie pro dané Un.");
            }
        }
    });
    akce
}
