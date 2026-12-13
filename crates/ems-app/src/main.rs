//! Desktop editor. Prototyp: jednopólové schéma, kreslení a úprava sítě, undo/redo,
//! úprava zátěží a jističů, fázový load flow a zkraty ČSN EN 60909-0.

mod dxf;
mod dxf_import;
mod podklad_ui;
mod export;
mod kompenzace_ui;
mod history;
mod library_picker;
mod logic;
mod multiline;
mod selektivita_okno;
mod simulace_okno;
mod soubor;
mod symbols;
mod tools;
mod view;
mod vyber;
mod vlastni_okno;

use eframe::egui::{self, Align2, Color32, FontId, PointerButton, Pos2, Rect, Sense, Stroke, Vec2};
use ems_model::library::{CableType, TrafoType};
use ems_model::prvky_lib::{ReactorType, SwitchType};
use ems_model::ochrany_lib::ProtType;
use ems_model::motory_lib::MotorType;
use ems_model::zdroje_lib::{KompenzaceType, ZdrojType};
use ems_model::vlastni::{Chovani, Formular, VlastniType};
use ems_model::{
    BranchKind, BusKind, EarthingParams, EarthingSystem, EditError, LineParams, Load, LoadConn, McbCurve, Network, NeutralParams,
    Gen, Ph, Port, ProtKind, Protection, ReactorParams, SwitchKind, SwitchParams,
};
use ems_solver::dimenzovani;
use ems_solver::{
    phase::PhaseOptions, solve_phase_checked, solve_short_circuit, PhaseBusResult, PhaseLfResult, ScOptions, ScResult,
};
use history::History;
use library_picker::{Pick, PickerState};
use tools::Tool;

fn main() -> eframe::Result {
    let path = std::env::args().nth(1).unwrap_or_else(|| "examples/ukazka.ron".into());
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1500.0, 860.0]),
        ..Default::default()
    };
    eframe::run_native("Elektrikářův mokrý sen", opts, Box::new(move |_cc| Ok(Box::new(App::load(path)))))
}

#[derive(Clone, Copy, PartialEq)]
enum Sel {
    Bus(usize),
    Branch(usize),
}

#[derive(Clone, Copy, PartialEq)]
enum View {
    None,
    LoadFlow,
    ShortCircuit,
}

/// Akce vzniklá na plátně, provede se až po vykreslení.
enum Act {
    /// Spojení nástrojem Vedení/Trafo (druh podle nástroje).
    Connect(usize, usize),
    /// Spojení tahem z portu (druh podle napětí): (z, port, do, port cíle nebo None = nejbližší).
    Link(usize, Port, usize, Option<Port>),
    /// Tah z portu do prázdna: nová přípojnice na dané poloze + vedení.
    LinkNew(usize, Port, [f32; 2]),
    /// Vložení prvku nástrojem: (nástroj, poloha ve světě, přípojnice pod kurzorem).
    Place(Tool, [f32; 2], Option<usize>),
    RemoveBus(usize),
    RemoveBranch(usize),
    /// Puštění položky knihovny na plátno: (položka, poloha ve světě, přípojnice pod kurzorem).
    Drop(Pick, [f32; 2], Option<usize>),
    /// Ochrana z knihovny puštěná na větev.
    Protect(usize, Protection),
}

struct App {
    path: String,
    net: Network,
    lf: Option<PhaseLfResult>,
    sc: Option<ScResult>,
    view: View,
    status: String,
    selected: Option<Sel>,
    /// Zobrazený podlist ("" = hlavní). Jen pohled, do souboru se neukládá.
    list: String,
    /// Podlisty založené tlačítkem, které ještě nemusí mít žádnou přípojnici.
    prazdne_listy: Vec<String>,
    /// Rozepsané nové jméno aktuálního podlistu.
    prejmenovani: Option<String>,
    /// Multivýběr přípojnic (Shift + klik / obdélník).
    multisel: std::collections::BTreeSet<usize>,
    /// Schránka v aplikaci (kopie podsítě).
    clip: Option<ems_model::edit::Podsit>,
    /// Výběrový obdélník v obrazovkových souřadnicích (začátek, konec).
    rubber: Option<(Pos2, Pos2)>,
    pan: Vec2,
    zoom: f32,
    tool: Tool,
    picker: PickerState,
    cable: Option<&'static CableType>,
    trafo: Option<&'static TrafoType>,
    reactor: Option<&'static ReactorType>,
    switch: Option<&'static SwitchType>,
    /// Ochrana z knihovny (tlačítko v panelu větve).
    ochrana: Option<&'static ProtType>,
    /// Zdroj z knihovny pro nástroj Zdroj.
    zdroj: Option<&'static ZdrojType>,
    /// Kompenzace z knihovny pro nástroj Zátěž.
    kompenzace: Option<&'static KompenzaceType>,
    /// Motor z knihovny (nástroj Zátěž: klik na přípojnici přidá motor).
    motor: Option<&'static MotorType>,
    /// Vlastní sériový prvek (nástroj Tlumivka).
    vlastni_s: Option<&'static VlastniType>,
    /// Vlastní zátěž / zdroj (nástroj Zátěž / Zdroj).
    vlastni_z: Option<&'static VlastniType>,
    /// Otevřené okno „Vlastní součástka“.
    vlastni_okno: Option<Formular>,
    vlastni_chyba: Option<String>,
    /// Větev, jejíž okno selektivity je otevřené.
    selektivita_okno: Option<usize>,
    simulace: simulace_okno::Stav,
    podklad: podklad_ui::Stav,
    new_un_kv: f64,
    new_len_m: f64,
    history: History<Network>,
    /// Čítač změn sítě (pro cache kontroly).
    rev: u64,
    lint_rev: Option<u64>,
    lint_cache: Vec<String>,
    /// Probíhá úprava ve vlastnostech (snímek už je uložen).
    edit_open: bool,
    /// Uzel, ze kterého se táhne nová větev.
    link_from: Option<usize>,
    /// Strana portu, ze kterého se táhne (-1/+1); None = tah z těla přípojnice (nástroje Vedení/Trafo).
    link_side: Option<f32>,
    /// Upozornění z posledního load flow (přetížení, neunesená zátěž …).
    lf_warnings: Vec<String>,
    show_lf_warnings: bool,
    /// Text nápovědy zobrazený při najetí na přípojnici/port (vrátí se po odjetí).
    hover_hint: Option<&'static str>,
    /// Vícepólové zobrazení (jen prohlížení a výběr).
    multi: bool,
    /// Zátěž vybraná ve vícepólovém schématu (index do `net.loads`).
    selected_load: Option<usize>,
    /// Uzel, pro který platí rozpracovaná volba soustavy.
    earth_for: Option<usize>,
    earth_sys: EarthingSystem,
    earth_params: EarthingParams,
    earth_changes: Vec<String>,
    /// Soubor, ze kterého síť je (None = nová nebo nepovedené načtení).
    soubor: Option<String>,
    /// Síť v posledním uloženém/načteném stavu.
    cisto: String,
    ceka: Option<soubor::Akce>,
    /// Uživatel potvrdil zavření bez uložení.
    koncim: bool,
}

impl App {
    fn load(path: String) -> Self {
        let (net, status, otevreny) = match read_net(&path) {
            Ok(n) => (n, format!("Načteno: {path}"), Some(path.clone())),
            Err(e) => (empty_net(), format!("Chyba: {e}"), None),
        };
        let mut varovani = Vec::new();
        if otevreny.is_none() {
            varovani.push(status.clone());
        }
        if let Some(z) = soubor::upozorneni(&path) {
            varovani.push(z);
        }
        let podklad = podklad_ui::Stav::z_projektu(&net);
        let mut app = Self {
            soubor: otevreny,
            cisto: net.to_ron(),
            ceka: None,
            koncim: false,
            path,
            net,
            podklad,
            lf: None,
            sc: None,
            view: View::None,
            status,
            selected: None,
            list: String::new(),
            prazdne_listy: Vec::new(),
            prejmenovani: None,
            multisel: Default::default(),
            clip: None,
            rubber: None,
            pan: Vec2::new(40.0, 40.0),
            zoom: 1.0,
            tool: Tool::Select,
            picker: PickerState::default(),
            cable: None,
            trafo: None,
            reactor: None,
            switch: None,
            ochrana: None,
            zdroj: None,
            kompenzace: None,
            motor: None,
            vlastni_s: None,
            vlastni_z: None,
            vlastni_okno: None,
            selektivita_okno: None,
            simulace: Default::default(),
            vlastni_chyba: None,
            new_un_kv: 0.4,
            new_len_m: 50.0,
            history: History::new(),
            rev: 0,
            lint_rev: None,
            lint_cache: Vec::new(),
            edit_open: false,
            link_from: None,
            link_side: None,
            lf_warnings: Vec::new(),
            show_lf_warnings: false,
            hover_hint: None,
            multi: false,
            selected_load: None,
            earth_for: None,
            earth_sys: EarthingSystem::TnS,
            earth_params: EarthingParams::default(),
            earth_changes: Vec::new(),
        };
        app.varuj(varovani);
        app
    }

    fn open(&mut self) {
        match read_net(&self.path) {
            Ok(n) => {
                self.net = n;
                self.soubor = Some(self.path.clone());
                self.cisto = self.net.to_ron();
                self.podklad = podklad_ui::Stav::z_projektu(&self.net);
                self.history.clear();
                self.reset_listy();
                self.invalidate();
                self.status = format!("Načteno: {}", self.path);
                self.varuj(soubor::upozorneni(&self.path).into_iter().collect());
            }
            Err(e) => {
                self.status = format!("Chyba: {e}");
                self.varuj(vec![self.status.clone()]);
            }
        }
    }

    fn new_network(&mut self) {
        let n = Network::new_empty("Nová síť", 22.0);
        self.history.push(self.net.clone());
        self.net = n;
        self.soubor = None;
        self.cisto = self.net.to_ron();
        self.path = "nova_sit.ron".into();
        self.reset_listy();
        self.invalidate();
        self.status = "Nová síť.".into();
    }

    fn solve_lf(&mut self) {
        match solve_phase_checked(&self.net, PhaseOptions::default()) {
            Ok(rep) => {
                let infeasible = rep.infeasible();
                let r = rep.result;
                self.status = if infeasible {
                    "POZOR: síť zátěž neunese – výsledky jsou pro zmenšenou zátěž (viz upozornění)".to_string()
                } else if rep.warnings.is_empty() {
                    format!("Load flow OK ({} iterací), ztráty {:.3} MW", r.iterations, r.total_loss_mw)
                } else {
                    format!("Load flow spočítán, upozornění: {}", rep.warnings.len())
                };
                self.lf_warnings = rep.warnings;
                self.show_lf_warnings = !self.lf_warnings.is_empty();
                self.lf = Some(r);
                self.view = View::LoadFlow;
            }
            Err(e) => {
                self.lf_warnings = vec![format!("Výpočet nelze provést: {e}"), "Zkontroluj zapojení (panel Kontrola sítě dole).".into()];
                self.show_lf_warnings = true;
                self.status = format!("Chyba výpočtu: {e}");
            }
        }
    }

    /// Okno s upozorněními výpočtu (zavře se tlačítkem, znovu otevře v horní liště).
    fn lf_warnings_window(&mut self, ctx: &egui::Context) {
        if !self.show_lf_warnings || self.lf_warnings.is_empty() {
            return;
        }
        let mut open = true;
        let mut close = false;
        egui::Window::new("⚠ Upozornění")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(460.0)
            .anchor(Align2::CENTER_TOP, Vec2::new(0.0, 60.0))
            .show(ctx, |ui| {
                for (i, w) in self.lf_warnings.iter().enumerate() {
                    let col = if i == 0 && (w.contains("nekonverguje") || w.starts_with("Výpočet nelze")) {
                        Color32::from_rgb(230, 80, 60)
                    } else {
                        Color32::from_rgb(230, 160, 40)
                    };
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(col, "●");
                        ui.label(w);
                    });
                }
                ui.add_space(6.0);
                if ui.button("Rozumím").clicked() {
                    close = true;
                }
            });
        if !open || close {
            self.show_lf_warnings = false;
        }
    }

    fn solve_sc(&mut self) {
        match solve_short_circuit(&self.net, ScOptions::default()) {
            Ok(r) => {
                let bad = r.checks.iter().filter(|c| !c.ok()).count();
                self.status = if bad == 0 {
                    format!("Zkraty OK, jističe: {} v pořádku", r.checks.len())
                } else {
                    format!("Zkraty spočítány, jističe s chybou: {bad} z {}", r.checks.len())
                };
                self.sc = Some(r);
                self.view = View::ShortCircuit;
            }
            Err(e) => self.status = format!("Chyba výpočtu: {e}"),
        }
    }

    /// Síť se změnila: výsledky jsou neplatné, kontrola se přepočítá.
    fn invalidate(&mut self) {
        self.lf = None;
        self.sc = None;
        self.lf_warnings.clear();
        self.show_lf_warnings = false;
        self.view = View::None;
        self.rev += 1;
        self.link_from = None;
        self.status = "Změněno, spočítej znovu.".into();
    }

    /// Stavový řádek se snadno přehlédne, důležité zprávy proto jdou do okna.
    fn varuj(&mut self, zpravy: Vec<String>) {
        if !zpravy.is_empty() {
            self.show_lf_warnings = true;
            self.lf_warnings = zpravy;
        }
    }

    fn neulozeno(&self) -> bool {
        self.net.to_ron() != self.cisto
    }

    fn save(&mut self) {
        if soubor::prepise_cizi(&self.path, self.soubor.as_deref()) {
            self.ceka = Some(soubor::Akce::Prepsat);
        } else {
            self.save_to(self.path.clone());
        }
    }

    fn save_to(&mut self, cesta: String) -> bool {
        let ron = self.net.to_ron();
        match soubor::zapis(&cesta, &ron) {
            Ok(()) => {
                self.status = format!("Uloženo: {cesta}");
                self.cisto = ron;
                self.soubor = Some(cesta);
                true
            }
            Err(e) => {
                self.status = format!("Chyba uložení: {e}");
                self.varuj(vec![self.status.clone()]);
                false
            }
        }
    }

    /// Provede akci hned, nebo se nejdřív zeptá na neuložené změny.
    fn chci(&mut self, akce: soubor::Akce) {
        if self.neulozeno() {
            self.ceka = Some(akce);
        } else {
            self.proved(akce);
        }
    }

    fn proved(&mut self, akce: soubor::Akce) {
        match akce {
            soubor::Akce::Novy => self.new_network(),
            soubor::Akce::Otevrit => self.open(),
            soubor::Akce::Prepsat => {
                self.save_to(self.path.clone());
            }
            // zavírá se v potvrzeni(), kde je k dispozici egui context
            soubor::Akce::Zavrit => {}
        }
    }

    fn potvrzeni(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().close_requested()) && !self.koncim && self.neulozeno() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.ceka = Some(soubor::Akce::Zavrit);
        }
        let Some(akce) = self.ceka else { return };
        match soubor::dialog(ctx, akce, &self.path, self.soubor.is_some()) {
            soubor::Volba::Nic => return,
            soubor::Volba::Zrusit => {
                // „Procházet…“ už přepsalo pole cesty, vrátit na otevřený soubor
                if let (soubor::Akce::Otevrit, Some(s)) = (akce, &self.soubor) {
                    self.path = s.clone();
                }
                self.ceka = None;
                return;
            }
            soubor::Volba::Ulozit => {
                let Some(cesta) = self.soubor.clone() else { return };
                if !self.save_to(cesta) {
                    self.ceka = None;
                    return;
                }
            }
            soubor::Volba::Pokracovat => {}
        }
        self.ceka = None;
        if akce == soubor::Akce::Zavrit {
            self.koncim = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else {
            self.proved(akce);
        }
    }

    fn reset_listy(&mut self) {
        self.list.clear();
        self.prazdne_listy.clear();
        self.prejmenovani = None;
        self.selected = None;
        self.multisel.clear();
    }

    /// Je přípojnice na zobrazeném podlistu? Vícepólové schéma ukazuje vše.
    fn viditelna(&self, i: usize) -> bool {
        self.net.buses.get(i).is_some_and(|b| self.multi || b.list == self.list)
    }

    /// Zruší výběr, který po změně sítě už neexistuje nebo není na zobrazeném podlistu.
    fn fix_selection(&mut self) {
        if !self.list.is_empty() && !logic::listy(&self.net, &self.prazdne_listy).contains(&self.list) {
            self.list.clear();
        }
        let ok = match self.selected {
            Some(Sel::Bus(i)) => self.viditelna(i),
            // větev na jiný list je vidět jako odbočka, stačí jeden konec
            Some(Sel::Branch(k)) => self.net.branches.get(k).is_some_and(|b| self.viditelna(b.from) || self.viditelna(b.to)),
            None => true,
        };
        if !ok {
            self.selected = None;
        }
        let mut multisel = std::mem::take(&mut self.multisel);
        multisel.retain(|&i| self.viditelna(i));
        self.multisel = multisel;
        if self.selected_load.is_some_and(|l| !self.net.loads.get(l).is_some_and(|z| self.viditelna(z.bus))) {
            self.selected_load = None;
        }
    }

    fn prepni_list(&mut self, list: String) {
        self.list = list;
        self.prejmenovani = None;
        self.link_from = None;
        self.rubber = None;
        self.fix_selection();
    }

    fn novy_list(&mut self) {
        let existuje = logic::listy(&self.net, &self.prazdne_listy);
        let nazev = (1..).map(|n| format!("List {n}")).find(|c| !existuje.contains(c)).expect("nekonečný iterátor");
        self.prazdne_listy.push(nazev.clone());
        self.prepni_list(nazev);
    }

    fn prejmenuj_list(&mut self, nazev: &str) {
        let nazev = nazev.trim().to_string();
        let stary = self.list.clone();
        if stary.is_empty() || nazev == stary {
            return;
        }
        if nazev.is_empty() || nazev == logic::nazev_listu("") || logic::listy(&self.net, &self.prazdne_listy).contains(&nazev) {
            self.status = format!("Název listu „{nazev}“ je prázdný nebo obsazený.");
            return;
        }
        self.prazdne_listy.retain(|l| *l != stary);
        if self.net.buses.iter().any(|b| b.list == stary) {
            self.edit(|n| {
                n.buses.iter_mut().filter(|b| b.list == stary).for_each(|b| b.list = nazev.clone());
                Ok::<(), EditError>(())
            });
        } else {
            self.prazdne_listy.push(nazev.clone());
        }
        self.list = nazev;
    }

    fn presun_na_list(&mut self, ids: &[usize], list: String) {
        let ok = self.edit(|n| {
            ids.iter().for_each(|&i| n.buses[i].list = list.clone());
            Ok::<(), EditError>(())
        });
        if ok.is_some() {
            self.status = format!("Přesunuto na list {}: {}", logic::nazev_listu(&list), ids.len());
            self.fix_selection();
        }
    }

    /// Nabídka přesunu vybraných přípojnic na jiný list (jen když nějaký je).
    fn presun_combo(&mut self, ui: &mut egui::Ui, ids: &[usize]) {
        let mut listy = logic::listy(&self.net, &self.prazdne_listy);
        if listy.is_empty() {
            return;
        }
        listy.insert(0, String::new());
        // list přípojnice, ne pohledu: ve vícepólovém schématu se můžou lišit
        let Some(akt) = ids.first().and_then(|&i| self.net.buses.get(i)).map(|b| b.list.clone()) else { return };
        let mut cil = None;
        ui.horizontal(|ui| {
            ui.label("Přesunout na list");
            egui::ComboBox::from_id_salt("presun_list").selected_text(logic::nazev_listu(&akt)).show_ui(ui, |ui| {
                for l in listy {
                    if ui.selectable_label(l == akt, logic::nazev_listu(&l)).clicked() && l != akt {
                        cil = Some(l);
                    }
                }
            });
        });
        if let Some(l) = cil {
            self.presun_na_list(ids, l);
        }
    }

    /// Záložky listů nad plátnem.
    fn listy_radek(&mut self, ui: &mut egui::Ui) {
        let mut cil = None;
        let mut novy = false;
        let mut potvrdit = None;
        ui.horizontal_wrapped(|ui| {
            for l in std::iter::once(String::new()).chain(logic::listy(&self.net, &self.prazdne_listy)) {
                if ui.selectable_label(l == self.list, logic::nazev_listu(&l)).clicked() && l != self.list {
                    cil = Some(l);
                }
            }
            novy = ui.button("+ list").clicked();
            if let Some(mut text) = self.prejmenovani.take() {
                let r = ui.add(egui::TextEdit::singleline(&mut text).desired_width(140.0));
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if ui.button("OK").clicked() || enter {
                    potvrdit = Some(text);
                } else if !ui.button("Zrušit").clicked() {
                    self.prejmenovani = Some(text);
                }
            } else if !self.list.is_empty() && ui.button("Přejmenovat").clicked() {
                self.prejmenovani = Some(self.list.clone());
            }
        });
        ui.separator();
        if let Some(t) = potvrdit {
            self.prejmenuj_list(&t);
        }
        if let Some(l) = cil {
            self.prepni_list(l);
        }
        if novy {
            self.novy_list();
        }
    }

    /// Přepne jednofázovou zátěž na další fázi (L1→L2→L3→L1), s undo.
    fn cycle_load_phase(&mut self, li: usize) {
        let Some(next) = self.net.loads.get(li).and_then(|l| logic::next_phase(l.conn)) else {
            self.status = "Fázi lze přepínat jen u jednofázové zátěže.".into();
            return;
        };
        let name = self.net.loads[li].name.clone();
        if self.edit(|n| {
            n.loads[li].conn = next;
            Ok::<_, EditError>(())
        })
        .is_some()
        {
            self.status = format!("Zátěž {name}: {}", conn_label(next));
        }
    }

    fn set_multi(&mut self, multi: bool) {
        self.multi = multi;
        self.link_from = None;
        self.selected_load = None;
        self.fix_selection();
        if multi {
            self.tool = Tool::Select;
            self.status = "Vícepólové schéma: jen prohlížení a výběr, úpravy v jednopólovém. Dvojklik na 1f zátěž = další fáze.".into();
        } else {
            self.status = self.tool.hint().into();
        }
    }

    /// Provede editační operaci; při úspěchu uloží snímek před změnou.
    fn edit<R>(&mut self, f: impl FnOnce(&mut Network) -> Result<R, EditError>) -> Option<R> {
        let before = self.net.clone();
        match f(&mut self.net) {
            Ok(r) => {
                self.history.push(before);
                self.invalidate();
                Some(r)
            }
            Err(e) => {
                self.status = e.to_string();
                None
            }
        }
    }

    /// Úprava z panelu vlastností: snímek `before` se uloží jednou na začátku úpravy.
    fn commit_edit(&mut self, before: Network) {
        if !self.edit_open {
            self.history.push(before);
            self.edit_open = true;
        }
        self.invalidate();
    }

    fn undo(&mut self) {
        match self.history.undo(self.net.clone()) {
            Some(prev) => self.restore(prev, "Zpět"),
            None => self.status = "Není co vrátit.".into(),
        }
    }

    fn redo(&mut self) {
        match self.history.redo(self.net.clone()) {
            Some(next) => self.restore(next, "Znovu"),
            None => self.status = "Není co opakovat.".into(),
        }
    }

    fn restore(&mut self, net: Network, what: &str) {
        self.net = net;
        self.invalidate();
        self.fix_selection();
        self.status = what.into();
    }

    fn set_tool(&mut self, t: Tool) {
        if self.multi {
            self.status = "Ve vícepólovém schématu nejsou nástroje k dispozici.".into();
            return;
        }
        self.tool = if t == Tool::Delete && self.tool == Tool::Delete { Tool::Select } else { t };
        self.link_from = None;
        self.status = self.tool.hint().into();
    }

    fn delete_selected(&mut self) {
        match self.selected {
            Some(Sel::Bus(i)) => self.act_remove_bus(i),
            Some(Sel::Branch(k)) => self.act_remove_branch(k),
            None => {}
        }
    }

    /// Přípojnice pro hromadné operace: multivýběr, jinak jednotlivě vybraná.
    fn vybrane_prip(&self) -> Vec<usize> {
        if !self.multisel.is_empty() {
            self.multisel.iter().copied().collect()
        } else if let Some(Sel::Bus(i)) = self.selected {
            vec![i]
        } else {
            Vec::new()
        }
    }

    fn delete_multi(&mut self) {
        let ids = self.vybrane_prip();
        let before = self.net.clone();
        let (hotovo, pres) = self.net.remove_buses(&ids);
        if hotovo > 0 {
            self.history.push(before);
            self.invalidate();
        }
        self.multisel.clear();
        self.selected = None;
        self.fix_selection();
        self.status = match (hotovo, pres.is_empty()) {
            (_, true) => format!("Smazáno přípojnic: {hotovo}."),
            (_, false) => format!("Smazáno přípojnic: {hotovo}. Bilanční uzel ({}) nelze smazat, přeskočen.", pres.join(", ")),
        };
    }

    fn copy_multi(&mut self) {
        let ids = self.vybrane_prip();
        if ids.is_empty() {
            return;
        }
        let c = self.net.copy_podsit(&ids);
        self.status = format!("Zkopírováno: {} přípojnic, {} větví.", c.buses.len(), c.branches.len());
        self.clip = Some(c);
    }

    fn paste_multi(&mut self) {
        let Some(mut c) = self.clip.take() else {
            self.status = "Schránka je prázdná.".into();
            return;
        };
        let off = [2.0 * view::GRID; 2];
        let list = self.list.clone();
        let vlozit = |n: &mut Network| {
            let ids = n.paste_podsit(&c, off);
            ids.iter().for_each(|&i| n.buses[i].list = list.clone());
            Ok::<_, EditError>(ids)
        };
        if let Some(ids) = self.edit(vlozit) {
            self.status = format!("Vloženo přípojnic: {}.", ids.len());
            self.multisel = ids.into_iter().collect();
            self.selected = None;
        }
        // další vložení jde o další dva kroky dál
        for b in &mut c.buses {
            b.pos = [b.pos[0] + off[0], b.pos[1] + off[1]];
        }
        self.clip = Some(c);
    }

    fn zarovnat_multi(&mut self, vodorovne: bool) {
        let sel = self.multisel.clone();
        self.edit(|n| {
            let mut pos: Vec<[f32; 2]> = n.buses.iter().map(|b| b.pos).collect();
            vyber::zarovnat(&mut pos, &sel, vodorovne);
            for (b, p) in n.buses.iter_mut().zip(pos) {
                b.pos = p;
            }
            Ok::<(), EditError>(())
        });
    }

    fn multi_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("Vlastnosti");
        ui.label(format!("Vybráno přípojnic: {}", self.multisel.len()));
        ui.horizontal(|ui| {
            if ui.button("Zarovnat vodorovně").clicked() {
                self.zarovnat_multi(true);
            }
            if ui.button("Zarovnat svisle").clicked() {
                self.zarovnat_multi(false);
            }
        });
        let ids = self.vybrane_prip();
        self.presun_combo(ui, &ids);
        ui.label("Tah kterékoli vybrané přípojnice posune všechny. Delete = smazat, Ctrl/Cmd+C / V = kopírovat / vložit, Esc = zrušit výběr.");
    }

    fn handle_keys(&mut self, ctx: &egui::Context) {
        if ctx.wants_keyboard_input() {
            return;
        }
        let multi = self.multi;
        let (mut undo, mut redo, mut esc, mut del, mut bs) = (false, false, false, false, false);
        let mut tool = None;
        let (mut all, mut copy, mut paste) = (false, false, false);
        ctx.input(|i| {
            copy = i.events.iter().any(|e| matches!(e, egui::Event::Copy));
            paste = i.events.iter().any(|e| matches!(e, egui::Event::Paste(_)));
            esc = i.key_pressed(egui::Key::Escape);
            let cmd = i.modifiers.command;
            if cmd && i.key_pressed(egui::Key::Z) {
                if i.modifiers.shift {
                    redo = true;
                } else {
                    undo = true;
                }
            }
            all = cmd && i.key_pressed(egui::Key::A);
            copy |= cmd && i.key_pressed(egui::Key::C);
            paste |= cmd && i.key_pressed(egui::Key::V);
            if cmd && i.key_pressed(egui::Key::Y) {
                redo = true;
            }
            if !cmd && !multi {
                del = i.key_pressed(egui::Key::Delete);
                bs = i.key_pressed(egui::Key::Backspace);
                for t in Tool::ALL {
                    if i.key_pressed(t.key()) {
                        tool = Some(t);
                    }
                }
            }
        });
        if undo {
            self.undo();
        }
        if redo {
            self.redo();
        }
        if !multi {
            if all {
                self.multisel = (0..self.net.buses.len()).filter(|&i| self.viditelna(i)).collect();
                self.selected = None;
                self.status = format!("Vybráno přípojnic: {}", self.multisel.len());
            }
            if copy {
                self.copy_multi();
            }
            if paste {
                self.paste_multi();
            }
        }
        if esc && !self.multisel.is_empty() {
            self.multisel.clear();
            esc = false;
        }
        if esc && !self.multi {
            if self.link_from.is_some() {
                // Esc jen zruší rozdělané tažení
                self.link_from = None;
                self.status = self.tool.hint().into();
            } else {
                self.tool = Tool::Select;
                self.status = Tool::Select.hint().into();
            }
        }
        if let Some(t) = tool {
            self.set_tool(t);
        }
        if (del || bs) && self.tool == Tool::Select && !self.multisel.is_empty() {
            self.delete_multi();
        } else if (del || bs) && self.tool == Tool::Select && self.selected.is_some() {
            self.delete_selected();
        } else if del {
            self.set_tool(Tool::Delete);
        }
    }

    // ---- akce nástrojů ----

    /// Vloží prvek nástrojem `tool` na polohu `pos` (svět), případně připojený k přípojnici `on`.
    /// Chybějící přípojnice vzniknou automaticky; vše je jeden krok zpět.
    /// Vybere položku knihovny (klik v seznamu i přetažení).
    fn choose(&mut self, p: Pick) {
        self.status = format!("Vybráno: {}", library_picker::describe(p));
        match p {
            Pick::Cable(c) => self.cable = Some(c),
            Pick::Trafo(t) => self.trafo = Some(t),
            Pick::Reactor(t) => {
                self.reactor = Some(t);
                self.vlastni_s = None;
            }
            Pick::Vlastni(t) => {
                match t.chovani {
                    Chovani::Seriovy => {
                        self.vlastni_s = Some(t);
                        self.tool = Tool::Reactor;
                        self.status = format!("Vybráno: {} – tahem spoj dvě přípojnice", library_picker::describe(p));
                    }
                    Chovani::Zatez => {
                        self.vlastni_z = Some(t);
                        self.motor = None;
                        self.tool = Tool::Load;
                        self.status = format!("Vybráno: {} – klikni na přípojnici", library_picker::describe(p));
                    }
                    Chovani::Zdroj => {
                        self.vlastni_z = Some(t);
                        self.tool = Tool::Gen;
                        self.status = format!("Vybráno: {} – klikni na přípojnici", library_picker::describe(p));
                    }
                }
            }
            Pick::Switch(t) => self.switch = Some(t),
            Pick::Ochrana(t) => {
                self.ochrana = Some(t);
                self.status = format!("Vybráno: {} – použij v panelu větve", library_picker::describe(p));
            }
            Pick::Zdroj(t) => {
                self.zdroj = Some(t);
                self.vlastni_z = None;
                self.tool = Tool::Gen;
                self.status = format!("Vybráno: {} – klikni na přípojnici", library_picker::describe(p));
            }
            Pick::Motor(t) => {
                self.motor = Some(t);
                self.kompenzace = None;
                self.vlastni_z = None;
                self.tool = Tool::Load;
                self.status = format!("Vybráno: {} – klikni na přípojnici", library_picker::describe(p));
            }
            Pick::Kompenzace(t) => {
                self.kompenzace = Some(t);
                self.motor = None;
                self.vlastni_z = None;
                self.tool = Tool::Load;
                self.status = format!("Vybráno: {} – klikni na přípojnici", library_picker::describe(p));
            }
        }
    }

    /// Položka knihovny puštěná na plátno.
    fn drop_pick(&mut self, p: Pick, pos: [f32; 2], on: Option<usize>) {
        let tool = match p {
            Pick::Cable(_) => Tool::Line,
            Pick::Trafo(t) => {
                if let Some(i) = on {
                    let un = self.net.buses[i].v_nom_kv;
                    if logic::trafo_for_bus(un, Some(t)).is_none_or(|(x, _)| x.name != t.name) {
                        self.varuj(vec![format!("Trafo {} nepasuje na přípojnici {un} kV.", t.name)]);
                        return;
                    }
                }
                Tool::Trafo
            }
            Pick::Reactor(_) => Tool::Reactor,
            Pick::Switch(_) => Tool::Switch,
            Pick::Zdroj(_) => Tool::Gen,
            Pick::Motor(_) | Pick::Kompenzace(_) => Tool::Load,
            Pick::Vlastni(v) => match v.chovani {
                Chovani::Seriovy => Tool::Reactor,
                Chovani::Zatez => Tool::Load,
                Chovani::Zdroj => Tool::Gen,
            },
            Pick::Ochrana(_) => {
                self.varuj(vec!["Jistič nebo pojistku pusť na kolečko uprostřed vedení.".into()]);
                return;
            }
        };
        // nová přípojnice v prázdnu dostane napětí prvku, ne to z lišty
        let rated = match p {
            Pick::Cable(c) => Some(c.u_nom_kv),
            Pick::Reactor(t) => Some(t.params.un_kv),
            Pick::Switch(t) => Some(t.params.un_kv),
            Pick::Motor(t) => Some(t.un_kv),
            Pick::Kompenzace(t) => Some(t.un_kv),
            Pick::Vlastni(v) => Some(v.hodnoty.un_kv),
            Pick::Trafo(_) | Pick::Zdroj(_) | Pick::Ochrana(_) => None,
        };
        self.choose(p);
        self.tool = tool;
        let lista = self.new_un_kv;
        if let Some(kv) = rated.filter(|kv| *kv > 0.0) {
            self.new_un_kv = logic::bus_un(kv);
        }
        self.act_place(tool, pos, on);
        self.new_un_kv = lista;
    }

    fn act_place(&mut self, tool: Tool, pos: [f32; 2], on: Option<usize>) {
        const DY: f32 = 120.0;
        let un_new = self.new_un_kv;
        let list = self.list.clone();
        let below = |p: [f32; 2], dy: f32| view::snap_pos([p[0], p[1] + dy]);
        match tool {
            Tool::Bus => self.act_add_bus(pos),
            Tool::Line | Tool::Reactor | Tool::Switch => {
                let un = on.map_or(un_new, |i| self.net.buses[i].v_nom_kv);
                let (kind, base, note) = if tool == Tool::Line { self.branch_spec(None) } else { self.special_spec(tool, un) };
                let znacka = if tool == Tool::Reactor { self.vlastni_s.and_then(|v| v.znacka.clone()) } else { None };
                let name = tools::unique_name(&base, |n| self.net.branches.iter().any(|b| b.name == n));
                let res = self.edit(|n| {
                    let (a, start) = match on {
                        Some(i) => (i, n.buses[i].pos),
                        None => {
                            let nm = n.unique_bus_name("U");
                            let i = add_bus_free(n, nm, un_new, pos, &list);
                            (i, n.buses[i].pos)
                        }
                    };
                    let un = n.buses[a].v_nom_kv;
                    let nm = n.unique_bus_name("U");
                    let b = add_bus_free(n, nm, un, below(start, DY), &list);
                    let k = add_branch_ported(n, name, a, b, kind, Port::Right, Port::Right)?;
                    n.branches[k].znacka = znacka;
                    Ok(b)
                });
                if let Some(b) = res {
                    self.selected = Some(Sel::Bus(b));
                    self.status = format!("Přidána větev{note}");
                }
            }
            Tool::Trafo => {
                let (t, hv_on) = match on {
                    Some(i) => match logic::trafo_for_bus(self.net.buses[i].v_nom_kv, self.trafo) {
                        Some(x) => x,
                        None => {
                            self.status = format!("Žádné trafo v knihovně pro {} kV.", self.net.buses[i].v_nom_kv);
                            return;
                        }
                    },
                    None => (logic::default_trafo(self.trafo), true),
                };
                let (kind, base, _) = self.branch_spec(Some(t));
                let name = tools::unique_name(&base, |n| self.net.branches.iter().any(|b| b.name == n));
                let (uh, ul) = (t.params.u_hv_kv, t.params.u_lv_kv);
                let res = self.edit(|n| {
                    let (a, start) = match on {
                        Some(i) => (i, n.buses[i].pos),
                        None => {
                            let nm = n.unique_bus_name("U");
                            let i = add_bus_free(n, nm, uh, pos, &list);
                            (i, n.buses[i].pos)
                        }
                    };
                    // druhá strana: pod přípojnicí (NN) nebo nad ní (VN)
                    let (un2, dy) = if hv_on { (ul, DY) } else { (uh, -DY) };
                    let nm = n.unique_bus_name("U");
                    let b = add_bus_free(n, nm, un2, below(start, dy), &list);
                    add_branch_ported(n, name, a, b, kind, Port::Right, Port::Right).map(|_| b)
                });
                if let Some(b) = res {
                    self.selected = Some(Sel::Bus(b));
                    self.status = format!("Přidáno trafo {}", t.name);
                }
            }
            Tool::Load | Tool::Gen => {
                let bus = match on {
                    Some(i) => i,
                    None => {
                        let nm = self.net.unique_bus_name("U");
                        let un = self.new_un_kv;
                        // přípojnice + prvek jako jeden krok
                        let before = self.net.clone();
                        let i = add_bus_free(&mut self.net, nm, un, pos, &self.list);
                        self.history.push(before);
                        self.add_on_bus(tool, i, false);
                        self.invalidate();
                        return;
                    }
                };
                self.add_on_bus(tool, bus, true);
            }
            Tool::Select | Tool::Delete => {}
        }
    }

    /// Zátěž nebo zdroj na přípojnici. `snapshot` = uložit krok zpět.
    fn add_on_bus(&mut self, tool: Tool, bus: usize, snapshot: bool) {
        if tool == Tool::Load && self.motor.is_some() {
            let t = self.motor.unwrap();
            let name = format!("M{} {}", self.net.motory.len() + 1, t.name);
            let m = t.to_motor(name.clone(), bus);
            if snapshot {
                self.history.push(self.net.clone());
            }
            self.net.motory.push(m);
            self.invalidate();
            self.selected = Some(Sel::Bus(bus));
            self.status = format!("Přidán motor {name}");
        } else if tool == Tool::Load {
            if snapshot {
                self.act_add_load(bus);
            } else {
                let (load, name) = self.new_load(bus);
                let _ = self.net.add_load(load);
                self.selected = Some(Sel::Bus(bus));
                self.status = format!("Přidána přípojnice a zátěž {name}");
            }
        } else {
            let name = format!("G{}", self.net.gens.len() + 1);
            let label = name.clone();
            let gen = match (self.vlastni_z.filter(|v| v.chovani == Chovani::Zdroj), self.zdroj) {
                (Some(v), _) => v.to_gen(format!("{name} {}", v.name), bus),
                (None, Some(z)) => z.to_gen(format!("{name} {}", z.name), bus),
                (None, None) => Gen { name, bus, p_mw: logic::default_gen_mw(self.net.buses[bus].v_nom_kv), znacka: None, profil: Default::default() },
            };
            let p_mw = gen.p_mw;
            if snapshot {
                self.history.push(self.net.clone());
            }
            self.net.gens.push(gen);
            self.invalidate();
            self.selected = Some(Sel::Bus(bus));
            self.status = format!("Přidán zdroj {label} ({:.0} kW)", p_mw * 1e3);
        }
    }

    fn act_add_bus(&mut self, pos: [f32; 2]) {
        let name = self.net.unique_bus_name("U");
        let un = self.new_un_kv;
        let label = name.clone();
        let list = self.list.clone();
        if let Some(id) = self.edit(|n| Ok::<_, EditError>(add_bus_free(n, name, un, pos, &list))) {
            self.selected = Some(Sel::Bus(id));
            self.status = format!("Přidána přípojnice {label} ({un} kV)");
        }
    }

    /// Parametry nové větve: trafo (pokud zadané), jinak vybraný kabel / obecné vedení. Vrací (druh, základ názvu, poznámka).
    fn branch_spec(&self, trafo: Option<&'static TrafoType>) -> (BranchKind, String, String) {
        let len_m = self.new_len_m;
        if let Some(t) = trafo {
            (BranchKind::Transformer(t.params.clone()), t.name.to_string(), String::new())
        } else if let Some(c) = self.cable {
            (BranchKind::Line(c.to_line(len_m / 1e3)), format!("{} ({} m)", c.name, tools::fmt_len_m(len_m)), String::new())
        } else {
            let n = NeutralParams { r_ohm_km: 0.387, x_ohm_km: 0.08 };
            let p = LineParams {
                length_km: len_m / 1e3,
                r_ohm_km: 0.387,
                x_ohm_km: 0.08,
                i_max_a: Some(100.0),
                neutral: Some(n),
                pe: Some(n),
                ..Default::default()
            };
            (BranchKind::Line(p), self.net.unique_branch_name("K"), " (kabel nevybrán, obecné parametry)".into())
        }
    }

    /// Tlumivka / spínač pro spojení přípojnic `from`–`to`: vybraný typ z knihovny, jinak obecné parametry.
    /// Vrací (druh, základ názvu, poznámka).
    fn special_spec(&self, tool: Tool, un_kv: f64) -> (BranchKind, String, String) {
        if tool == Tool::Reactor {
            if let Some(v) = self.vlastni_s {
                return (BranchKind::Reactor(v.to_reactor()), v.name.to_string(), String::new());
            }
            match self.reactor {
                Some(t) => (BranchKind::Reactor(t.params.clone()), t.name.to_string(), String::new()),
                None => (
                    BranchKind::Reactor(ReactorParams { r_ohm: 0.005, x_ohm: 1.0, in_a: 630.0, un_kv }),
                    self.net.unique_branch_name("TL"),
                    " (tlumivka nevybrána, obecné parametry)".into(),
                ),
            }
        } else {
            match self.switch {
                Some(t) => (BranchKind::Switch(t.params.clone()), t.name.to_string(), String::new()),
                None => (
                    BranchKind::Switch(SwitchParams { un_kv, in_a: 630.0, ..Default::default() }),
                    self.net.unique_branch_name("Q"),
                    " (spínač nevybrán, obecné parametry)".into(),
                ),
            }
        }
    }

    /// Spojení nástrojem Tlumivka / Spínač (tah mezi přípojnicemi). Napětí musí sedět jako u vedení.
    fn act_connect_special(&mut self, from: usize, to: usize, tool: Tool) {
        if from == to {
            self.status = "Vyber jiný uzel než výchozí.".into();
            return;
        }
        let (ua, ub) = (self.net.buses[from].v_nom_kv, self.net.buses[to].v_nom_kv);
        if logic::connect_kind(ua, ub) != logic::ConnKind::Line {
            self.status = format!("Tlumivka a spínač spojují jen přípojnice stejného napětí ({ua} kV a {ub} kV).");
            return;
        }
        let (kind, base, note) = self.special_spec(tool, ua);
        let name = tools::unique_name(&base, |n| self.net.branches.iter().any(|b| b.name == n));
        let (fp, tp) = self.nearest_ports(from, to);
        let label = name.clone();
        let znacka = if tool == Tool::Reactor { self.vlastni_s.and_then(|v| v.znacka.clone()) } else { None };
        let res = self.edit(|n| {
            let k = add_branch_ported(n, name, from, to, kind, fp, tp)?;
            n.branches[k].znacka = znacka;
            Ok(k)
        });
        if res.is_some() {
            self.status = format!("Přidáno: {label}{note}");
        }
    }

    /// Spojení nástrojem Vedení / Trafo: druh dán parametrem (trafo vždy z knihovny/výběru).
    fn act_connect(&mut self, from: usize, to: usize, kind: logic::ConnKind) {
        if from == to {
            self.status = "Vyber jiný uzel než výchozí.".into();
            return;
        }
        let trafo = match kind {
            logic::ConnKind::Line => None,
            logic::ConnKind::Trafo => {
                let Some(t) = self.trafo else {
                    self.status = "Nejdřív vyber trafo v knihovně.".into();
                    return;
                };
                Some(t)
            }
        };
        let (fp, tp) = self.nearest_ports(from, to);
        self.connect_with(from, to, trafo, fp, tp);
    }

    /// Porty dvou přípojnic, které jsou k sobě nejblíž.
    fn nearest_ports(&self, a: usize, b: usize) -> (Port, Port) {
        let (xa, xb) = (self.net.buses[a].pos[0], self.net.buses[b].pos[0]);
        (logic::nearest_port(xa, xb), logic::nearest_port(xb, xa))
    }

    /// Spojení tahem z portu: druh podle napětí, trafo vybrané nebo automaticky z knihovny.
    fn act_link(&mut self, from: usize, fp: Port, to: usize, tp: Option<Port>) {
        if from == to {
            return;
        }
        let (ua, ub) = (self.net.buses[from].v_nom_kv, self.net.buses[to].v_nom_kv);
        let trafo = match logic::connect_kind(ua, ub) {
            logic::ConnKind::Line => None,
            logic::ConnKind::Trafo => match logic::auto_trafo(ua, ub, self.trafo) {
                Some(t) => Some(t),
                None => {
                    self.status =
                        format!("Žádné trafo v knihovně pro {ua}/{ub} kV – vyber trafo nebo uprav napětí.");
                    return;
                }
            },
        };
        // cíl na tělo přípojnice: port blíž ke zdrojovému portu
        let tp = tp.unwrap_or_else(|| {
            let sx = self.net.buses[from].pos[0] + logic::port_side(fp) * 60.0;
            logic::nearest_port(self.net.buses[to].pos[0], sx)
        });
        self.connect_with(from, to, trafo, fp, tp);
    }

    fn connect_with(&mut self, from: usize, to: usize, trafo: Option<&'static TrafoType>, fp: Port, tp: Port) {
        let (kind, base, note) = self.branch_spec(trafo);
        let name = tools::unique_name(&base, |n| self.net.branches.iter().any(|b| b.name == n));
        let label = name.clone();
        if self.edit(|n| add_branch_ported(n, name, from, to, kind, fp, tp)).is_some() {
            self.status = format!("Přidáno: {label}{note}");
        }
    }

    /// Tah z portu do prázdna: nová přípojnice (stejné Un) + vedení, jeden krok zpět.
    fn act_link_new(&mut self, from: usize, fp: Port, pos: [f32; 2]) {
        let Some(un) = self.net.buses.get(from).map(|b| b.v_nom_kv) else { return };
        let bus_name = self.net.unique_bus_name("U");
        let (kind, base, note) = self.branch_spec(None);
        let name = tools::unique_name(&base, |n| self.net.branches.iter().any(|b| b.name == n));
        let label = bus_name.clone();
        let list = self.list.clone();
        let res = self.edit(|n| {
            let j = add_bus_free(n, bus_name, un, pos, &list);
            let pos = n.buses[j].pos;
            // nová přípojnice se připojí portem natočeným ke zdroji
            let tp = logic::nearest_port(pos[0], n.buses[from].pos[0]);
            match add_branch_ported(n, name, from, j, kind, fp, tp) {
                Ok(_) => Ok(j),
                Err(e) => {
                    let _ = n.remove_bus(j);
                    Err(e)
                }
            }
        });
        if let Some(j) = res {
            self.selected = Some(Sel::Bus(j));
            self.status = format!("Přidána přípojnice {label} a vedení{note}");
        }
    }

    /// Nová zátěž: vybraná kompenzace z knihovny, jinak 3 kW na L1. Vrací (zátěž, název).
    fn new_load(&self, bus: usize) -> (Load, String) {
        let n = self.net.loads.len() + 1;
        match (self.vlastni_z.filter(|v| v.chovani == Chovani::Zatez), self.kompenzace) {
            (Some(v), _) => {
                let name = format!("V{n} {}", v.name);
                (v.to_load(name.clone(), bus), name)
            }
            (None, Some(k)) => {
                let name = format!("K{n} {}", k.name);
                (k.to_load(name.clone(), bus), name)
            }
            (None, None) => {
                let name = format!("Z{n}");
                (Load { name: name.clone(), bus, p_mw: 0.003, q_mvar: 0.0, conn: LoadConn::Phase(Ph::A), znacka: None, profil: Default::default() }, name)
            }
        }
    }

    fn act_add_load(&mut self, bus: usize) {
        let (load, name) = self.new_load(bus);
        if self.edit(|n| n.add_load(load)).is_some() {
            self.selected = Some(Sel::Bus(bus));
            self.status = format!("Přidána zátěž {name}");
        }
    }

    fn act_remove_bus(&mut self, i: usize) {
        if self.edit(|n| n.remove_bus(i)).is_some() {
            self.selected = None;
            self.status = "Uzel smazán.".into();
        }
    }

    fn act_remove_branch(&mut self, k: usize) {
        if self.edit(|n| n.remove_branch(k)).is_some() {
            self.selected = None;
            self.status = "Větev smazána.".into();
        }
    }

    fn apply(&mut self, act: Act) {
        match act {
            Act::Connect(a, b) if matches!(self.tool, Tool::Reactor | Tool::Switch) => {
                self.act_connect_special(a, b, self.tool)
            }
            Act::Connect(a, b) => {
                let kind = if self.tool == Tool::Trafo { logic::ConnKind::Trafo } else { logic::ConnKind::Line };
                self.act_connect(a, b, kind)
            }
            Act::Link(a, fp, b, tp) => self.act_link(a, fp, b, tp),
            Act::LinkNew(a, fp, p) => self.act_link_new(a, fp, p),
            Act::Place(t, p, on) => self.act_place(t, p, on),
            Act::RemoveBus(i) => self.act_remove_bus(i),
            Act::RemoveBranch(k) => self.act_remove_branch(k),
            Act::Drop(p, pos, on) => self.drop_pick(p, pos, on),
            Act::Protect(k, pr) => {
                if self.edit(|n| Ok::<_, EditError>(n.branches[k].protection = Some(pr))).is_some() {
                    self.selected = Some(Sel::Branch(k));
                }
            }
        }
        self.fix_selection();
    }
}

fn read_net(path: &str) -> Result<Network, String> {
    let t = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    Network::from_ron(&t).map_err(|e| e.to_string())
}

fn empty_net() -> Network {
    Network { name: "Nová síť".into(), base_mva: 100.0, f_hz: 50.0, buses: vec![], branches: vec![], loads: vec![], gens: vec![], motory: vec![], podklad: None }
}

/// Poloviční šířka přípojnice na obrazovce [px] a rozměry portů.
const BUS_HALF_W: f32 = 50.0;
const PORT_R: f32 = 5.0;
const PORT_HIT_R: f32 = 9.0;
/// Rozestup paralelních větví [px při zoomu 1].
const PARALLEL_GAP: f32 = 44.0;
const HINT_PORT: &str = "Táhni z uzlu na jinou přípojnici (nebo do prázdna = nová přípojnice)";
const HINT_BODY: &str = "Táhni = posun přípojnice";
const GREEN: Color32 = Color32::from_rgb(70, 180, 100);
const ORANGE: Color32 = Color32::from_rgb(235, 160, 40);
const RED: Color32 = Color32::from_rgb(220, 60, 60);
const GRAY: Color32 = Color32::from_rgb(140, 140, 150);
const BLUE: Color32 = Color32::from_rgb(90, 150, 220);

/// Barva uzlu: ΔU (mez ±10 %) a nesymetrie (mez 2 %) podle ČSN EN 50160.
fn bus_color(b: &PhaseBusResult) -> Color32 {
    let d = b.worst_drop_pct().abs();
    if d > 10.0 || b.vuf_pct > 2.0 {
        RED
    } else if d > 5.0 || b.vuf_pct > 1.0 {
        ORANGE
    } else {
        GREEN
    }
}

fn loading_color(pct: Option<f64>) -> Color32 {
    match pct {
        Some(p) if p > 100.0 => RED,
        Some(p) if p > 80.0 => ORANGE,
        Some(_) => BLUE,
        None => GRAY,
    }
}

fn ok_color(ok: bool) -> Color32 {
    if ok {
        GREEN
    } else {
        RED
    }
}

fn fmt_u(volts: f64, nom_kv: f64) -> String {
    if nom_kv < 1.0 {
        format!("{volts:.1} V")
    } else {
        format!("{:.3} kV", volts / 1e3)
    }
}

fn fmt_ka(ka: f64) -> String {
    if ka.is_infinite() {
        "∞".into()
    } else if ka < 1.0 {
        format!("{:.0} A", ka * 1e3)
    } else {
        format!("{ka:.2} kA")
    }
}

fn conn_label(c: LoadConn) -> String {
    match c {
        LoadConn::Wye => "3f hvězda (Y)".into(),
        LoadConn::Delta => "3f trojúhelník (D)".into(),
        LoadConn::Phase(p) => format!("1f L{}–N", p.idx() + 1),
        LoadConn::LineLine(a, b) => format!("2f L{}–L{}", a.idx() + 1, b.idx() + 1),
    }
}

const CONNS: [LoadConn; 8] = [
    LoadConn::Wye,
    LoadConn::Delta,
    LoadConn::Phase(Ph::A),
    LoadConn::Phase(Ph::B),
    LoadConn::Phase(Ph::C),
    LoadConn::LineLine(Ph::A, Ph::B),
    LoadConn::LineLine(Ph::B, Ph::C),
    LoadConn::LineLine(Ph::C, Ph::A),
];

impl eframe::App for App {
    // Cmd+Q na macOS obchází close_requested, proto se práce odloží do zálohy.
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if !self.koncim && self.neulozeno() {
            let _ = soubor::zapis(&soubor::zaloha(&self.path), &self.net.to_ron());
        }
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.potvrzeni(ctx);
        if self.ceka.is_none() {
            self.handle_keys(ctx);
        }
        if !ctx.input(|i| i.pointer.any_down()) && !ctx.wants_keyboard_input() {
            self.edit_open = false;
        }
        self.lf_warnings_window(ctx);
        selektivita_okno::okno(ctx, &mut self.selektivita_okno, &self.net, self.sc.as_ref());
        simulace_okno::okno(ctx, &mut self.simulace, &self.net);
        if let Some(z) = self.podklad.panel(ctx, &mut self.net) {
            self.status = z;
        }
        match vlastni_okno::okno(ctx, &mut self.vlastni_okno, &mut self.vlastni_chyba) {
            vlastni_okno::Vysledek::Nic => {}
            vlastni_okno::Vysledek::Zavrit => {
                self.vlastni_okno = None;
                self.vlastni_chyba = None;
            }
            vlastni_okno::Vysledek::Ulozeno(nazev) => {
                self.vlastni_okno = None;
                self.vlastni_chyba = None;
                self.picker.search = nazev.clone();
                self.status = format!("Vlastní součástka „{nazev}“ uložena do knihovny.");
            }
        }

        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("Soubor:");
                ui.add(egui::TextEdit::singleline(&mut self.path).desired_width(240.0));
                if ui.button("Nový").clicked() {
                    self.chci(soubor::Akce::Novy);
                }
                if ui.button("Otevřít").clicked() {
                    self.chci(soubor::Akce::Otevrit);
                }
                if ui.button("Procházet…").clicked() {
                    if let Some(p) = soubor::vyber_soubor(&self.path, false) {
                        self.path = p;
                        self.chci(soubor::Akce::Otevrit);
                    }
                }
                if ui.button("Uložit").clicked() {
                    self.save();
                }
                if ui.button("Uložit jako…").clicked() {
                    // přepsání potvrzuje už systémový dialog
                    if let Some(p) = soubor::vyber_soubor(&self.path, true) {
                        self.path = p.clone();
                        self.save_to(p);
                    }
                }
                if ui.button("PDF protokol").clicked() {
                    let cesta = export::cesta_s_priponou(&self.path, "pdf");
                    self.status = match export::uloz_pdf(&self.net, self.lf.as_ref(), self.sc.as_ref(), &cesta) {
                        Ok(()) => format!("Protokol uložen: {cesta}"),
                        Err(e) => format!("Chyba exportu: {e}"),
                    };
                }
                if ui.button("Export DXF").clicked() {
                    let cesta = export::cesta_s_priponou(&self.path, "dxf");
                    self.status = match dxf::uloz_dxf(&self.net, &cesta) {
                        Ok(()) => format!("DXF uloženo: {cesta}"),
                        Err(e) => format!("Chyba exportu: {e}"),
                    };
                }
                if ui.button("Kusovník CSV").clicked() {
                    let cesta = export::cesta_s_priponou(&self.path, "csv");
                    self.status = match export::uloz_csv(&self.net, &cesta) {
                        Ok(()) => format!("Kusovník uložen: {cesta}"),
                        Err(e) => format!("Chyba exportu: {e}"),
                    };
                }
                ui.separator();
                if ui.add_enabled(self.history.can_undo(), egui::Button::new("⬅")).on_hover_text("Zpět (Ctrl+Z)").clicked() {
                    self.undo();
                }
                if ui.add_enabled(self.history.can_redo(), egui::Button::new("➡")).on_hover_text("Znovu (Ctrl+Shift+Z)").clicked() {
                    self.redo();
                }
                ui.separator();
                if ui.selectable_label(!self.multi, "Jednopólové").clicked() && self.multi {
                    self.set_multi(false);
                }
                if ui.selectable_label(self.multi, "Vícepólové").clicked() && !self.multi {
                    self.set_multi(true);
                }
                ui.separator();
                if ui.button("Load flow (abc)").clicked() {
                    self.solve_lf();
                }
                if !self.lf_warnings.is_empty()
                    && ui
                        .button(egui::RichText::new(format!("⚠ {}", self.lf_warnings.len())).color(Color32::from_rgb(230, 160, 40)))
                        .on_hover_text("Upozornění z výpočtu")
                        .clicked()
                {
                    self.show_lf_warnings = true;
                }
                if ui.button("Zkraty (60909)").clicked() {
                    self.solve_sc();
                }
                if ui.button("Podklad DXF…").clicked() {
                    self.podklad.okno = !self.podklad.okno;
                }
                if ui.button("Simulace dne").clicked() {
                    self.simulace.spust(&self.net);
                }
                ui.separator();
                if self.lf.is_some() && ui.selectable_label(self.view == View::LoadFlow, "zobrazit LF").clicked() {
                    self.view = View::LoadFlow;
                }
                if self.sc.is_some() && ui.selectable_label(self.view == View::ShortCircuit, "zobrazit zkraty").clicked() {
                    self.view = View::ShortCircuit;
                }
            });
        });

        // před bočními panely, aby byl přes celou šířku
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.add(egui::Label::new(&self.status).truncate());
        });

        egui::SidePanel::left("tools").default_width(260.0).show(ctx, |ui| self.tools_panel(ui));

        egui::SidePanel::right("props").default_width(370.0).show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| match self.selected {
                _ if self.multisel.len() > 1 => self.multi_panel(ui),
                Some(Sel::Bus(i)) => self.bus_panel(ui, i),
                Some(Sel::Branch(k)) => self.branch_panel(ui, k),
                None => {
                    ui.heading("Vlastnosti");
                    ui.label("Klikni na uzel nebo na kolečko uprostřed větve.");
                    ui.label("Tah po prázdném místě = posun plátna, kolečko = zoom.");
                    self.summary(ui);
                }
            });
        });

        if self.lint_rev != Some(self.rev) {
            self.lint_cache = self.net.lint();
            self.lint_rev = Some(self.rev);
        }
        egui::TopBottomPanel::bottom("lint").show(ctx, |ui| {
            let title = if self.lint_cache.is_empty() {
                "Kontrola sítě".to_string()
            } else {
                format!("Kontrola sítě ({})", self.lint_cache.len())
            };
            egui::CollapsingHeader::new(title).default_open(true).show(ui, |ui| {
                if self.lint_cache.is_empty() {
                    ui.colored_label(GREEN, "Bez varování");
                }
                for w in &self.lint_cache {
                    ui.colored_label(ORANGE, format!("⚠ {w}"));
                }
                if let Some(r) = &self.lf {
                    for n in dimenzovani::kontrola_jistice_kabelu(&self.net, r).iter().filter(|n| !n.ok) {
                        ui.colored_label(RED, format!("✖ Jistič–kabel: {}", n.text));
                    }
                    for (i, du) in dimenzovani::ubytek_pct(&self.net, r) {
                        let mez = dimenzovani::mez_ubytku_pct(&self.net, i);
                        if du.abs() > mez {
                            ui.colored_label(ORANGE, format!("⚠ Úbytek na {}: {:.2} % > {mez:.0} %", self.net.buses[i].name, du.abs()));
                        }
                    }
                }
            });
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            // po smazání / undo může zobrazený list zaniknout
            self.fix_selection();
            if !self.multi {
                self.listy_radek(ui);
            }
            self.canvas(ui)
        });
    }
}

impl App {
    fn tools_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("Nástroje");
        ui.add_enabled_ui(!self.multi, |ui| {
            for t in Tool::ALL {
                let clicked = if t.places() {
                    // tah z panelu na plátno = vložení prvku
                    ui.dnd_drag_source(egui::Id::new(("tool_dnd", t.label())), t, |ui| {
                        ui.selectable_label(self.tool == t, t.label())
                    })
                    .inner
                    .clicked()
                } else {
                    ui.selectable_label(self.tool == t, t.label()).clicked()
                };
                if clicked {
                    self.set_tool(t);
                }
            }
            ui.small("Prvek lze i přetáhnout myší na plátno.");
        });
        egui::CollapsingHeader::new("Legenda značek").show(ui, |ui| symbols::legend(ui));
        ui.separator();
        ui.heading("Knihovna");
        if ui.button("+ Vlastní součástka").on_hover_text("Přidat vlastní součástku do knihovny").clicked() {
            self.vlastni_chyba = None;
            self.vlastni_okno = Some(Formular::default());
        }
        ui.label("Un nové přípojnice [kV]");
        ui.add(egui::DragValue::new(&mut self.new_un_kv).speed(0.1).range(0.1..=1200.0));
        ui.label("Délka nového kabelu [m]");
        ui.add(egui::DragValue::new(&mut self.new_len_m).speed(1.0).range(0.1..=1e6));
        if let Some(c) = self.cable {
            ui.label(format!("Kabel: {}", library_picker::describe(Pick::Cable(c))));
        }
        if let Some(t) = self.trafo {
            ui.label(format!("Trafo: {}", library_picker::describe(Pick::Trafo(t))));
        }
        if let Some(t) = self.reactor {
            ui.label(format!("Tlumivka: {}", library_picker::describe(Pick::Reactor(t))));
        }
        if let Some(t) = self.switch {
            ui.label(format!("Spínač: {}", library_picker::describe(Pick::Switch(t))));
        }
        // výběr, který mění chování nástrojů, jde zrušit
        let clear = |ui: &mut egui::Ui, what: &str, text: String| -> bool {
            ui.horizontal_wrapped(|ui| {
                let x = ui.small_button("×").on_hover_text(format!("Zrušit výběr ({what})")).clicked();
                ui.label(text);
                x
            })
            .inner
        };
        if let Some(t) = self.ochrana {
            if clear(ui, "ochrana", format!("Ochrana: {}", library_picker::describe(Pick::Ochrana(t)))) {
                self.ochrana = None;
            }
        }
        if let Some(t) = self.zdroj {
            if clear(ui, "zdroj", format!("Zdroj: {}", library_picker::describe(Pick::Zdroj(t)))) {
                self.zdroj = None;
            }
        }
        if let Some(t) = self.vlastni_s {
            if clear(ui, "vlastní sériový prvek", format!("Vlastní ({}): {} – použij nástroj Tlumivka", t.kategorie, t.name)) {
                self.vlastni_s = None;
            }
        }
        if let Some(t) = self.vlastni_z {
            if clear(ui, "vlastní zátěž/zdroj", format!("Vlastní ({}): {} – klikni na přípojnici", t.kategorie, t.name)) {
                self.vlastni_z = None;
            }
        }
        if let Some(t) = self.motor {
            if clear(ui, "motor", format!("Motor (nástroj Zátěž): {}", library_picker::describe(Pick::Motor(t)))) {
                self.motor = None;
            }
        }
        if let Some(t) = self.kompenzace {
            if clear(ui, "kompenzace", format!("Kompenzace (nástroj Zátěž): {}", library_picker::describe(Pick::Kompenzace(t)))) {
                self.kompenzace = None;
            }
        }
        ui.separator();
        let current = match self.tool {
            Tool::Trafo => self.trafo.map(Pick::Trafo),
            Tool::Reactor if self.vlastni_s.is_some() => self.vlastni_s.map(Pick::Vlastni),
            Tool::Reactor => self.reactor.map(Pick::Reactor),
            Tool::Switch => self.switch.map(Pick::Switch),
            Tool::Gen if self.vlastni_z.is_some_and(|v| v.chovani == Chovani::Zdroj) => self.vlastni_z.map(Pick::Vlastni),
            Tool::Load if self.vlastni_z.is_some_and(|v| v.chovani == Chovani::Zatez) => self.vlastni_z.map(Pick::Vlastni),
            Tool::Gen => self.zdroj.map(Pick::Zdroj),
            Tool::Load if self.motor.is_some() => self.motor.map(Pick::Motor),
            Tool::Load => self.kompenzace.map(Pick::Kompenzace),
            _ => self.cable.map(Pick::Cable),
        };
        egui::ScrollArea::vertical().show(ui, |ui| {
            if let Some(p) = library_picker::picker(ui, &mut self.picker, current) {
                self.choose(p);
            }
        });
    }
}

impl App {
    /// Motory na přípojnici `i`: parametry a kontrola poklesu napětí při rozběhu.
    fn motory_panel(&mut self, ui: &mut egui::Ui, i: usize) -> bool {
        use ems_model::Rozbeh;
        use ems_solver::rozbeh::{pokles_pri_rozbehu, rozbeh_ok, MEZ_POKLES_ROZBEH_PCT};
        let mut changed = false;
        let idx: Vec<usize> = (0..self.net.motory.len()).filter(|&k| self.net.motory[k].bus == i).collect();
        if idx.is_empty() {
            return false;
        }
        let pokles: Vec<f64> = idx.iter().map(|&k| pokles_pri_rozbehu(&self.net, &self.net.motory[k])).collect();
        let mut remove = None;
        ui.separator();
        ui.heading("Motory");
        for (n, &k) in idx.iter().enumerate() {
            let m = &mut self.net.motory[k];
            ui.separator();
            ui.horizontal(|ui| {
                changed |= ui.add(egui::TextEdit::singleline(&mut m.name).desired_width(170.0)).changed();
                if ui.small_button("✕").clicked() {
                    remove = Some(k);
                }
            });
            ui.horizontal(|ui| {
                ui.label("P [kW]");
                changed |= ui.add(egui::DragValue::new(&mut m.p_kw).speed(0.1).range(0.1..=5000.0).max_decimals(2)).changed();
                ui.label("cos φ");
                changed |= ui.add(egui::DragValue::new(&mut m.cos_phi).speed(0.01).range(0.3..=1.0).max_decimals(2)).changed();
            });
            ui.horizontal(|ui| {
                ui.label("η");
                changed |= ui.add(egui::DragValue::new(&mut m.ucinnost).speed(0.005).range(0.3..=1.0).max_decimals(3)).changed();
                ui.label("Ia/In");
                changed |= ui.add(egui::DragValue::new(&mut m.ia_in).speed(0.1).range(1.0..=12.0).max_decimals(1)).changed();
                ui.label("cos φ rozběhu");
                changed |= ui.add(egui::DragValue::new(&mut m.cos_rozbeh).speed(0.01).range(0.1..=1.0).max_decimals(2)).changed();
            });
            let jmeno = match m.rozbeh {
                Rozbeh::Primy => "Přímý",
                Rozbeh::HvezdaTrojuhelnik => "Hvězda–trojúhelník",
                Rozbeh::SoftStart(_) => "Softstart",
                Rozbeh::Menic => "Frekvenční měnič",
            };
            ui.horizontal(|ui| {
                ui.label("Rozběh");
                egui::ComboBox::from_id_salt(("rozbeh", k)).selected_text(jmeno).show_ui(ui, |ui| {
                    for (txt, r) in [
                        ("Přímý", Rozbeh::Primy),
                        ("Hvězda–trojúhelník", Rozbeh::HvezdaTrojuhelnik),
                        ("Softstart", Rozbeh::SoftStart(3.0)),
                        ("Frekvenční měnič", Rozbeh::Menic),
                    ] {
                        let sel = std::mem::discriminant(&m.rozbeh) == std::mem::discriminant(&r);
                        if ui.selectable_label(sel, txt).clicked() && !sel {
                            m.rozbeh = r;
                            changed = true;
                        }
                    }
                });
                if let Rozbeh::SoftStart(ref mut lim) = m.rozbeh {
                    ui.label("limit ×In");
                    changed |= ui.add(egui::DragValue::new(lim).speed(0.1).range(1.0..=8.0).max_decimals(1)).changed();
                }
            });
            ui.label(format!("In {:.1} A · příkon {:.2} kW", m.in_a(), m.p_el_kw()));
            let d = pokles[n];
            let (col, txt) = if !d.is_finite() {
                (ORANGE, "Pokles napětí při rozběhu nelze určit (bez napájení)".to_string())
            } else if rozbeh_ok(d) {
                (GREEN, format!("Pokles napětí při rozběhu {d:.1} % (OK)"))
            } else {
                (RED, format!("Pokles napětí při rozběhu {d:.1} % (příliš, mez {MEZ_POKLES_ROZBEH_PCT:.0} %)"))
            };
            ui.colored_label(col, txt);
        }
        if let Some(k) = remove {
            self.net.motory.remove(k);
            changed = true;
        }
        changed
    }

    fn bus_panel(&mut self, ui: &mut egui::Ui, i: usize) {
        ui.heading("Uzel");
        self.presun_combo(ui, &[i]);
        let before = self.net.clone();
        let mut changed = false;
        let bus = &mut self.net.buses[i];
        changed |= ui.text_edit_singleline(&mut bus.name).changed();
        ui.horizontal(|ui| {
            ui.label("Un [kV]");
            changed |= ui.add(egui::DragValue::new(&mut bus.v_nom_kv).speed(0.1).range(0.0..=1200.0)).changed();
        });
        ui.horizontal(|ui| {
            let mut earthed = bus.earth_ohm.is_some();
            if ui.checkbox(&mut earthed, "Uzemnění N").changed() {
                bus.earth_ohm = earthed.then_some(2.0);
                changed = true;
            }
            if let Some(r) = &mut bus.earth_ohm {
                changed |= ui.add(egui::DragValue::new(r).speed(0.1).range(0.01..=1000.0).suffix(" Ω")).changed();
            }
        });
        changed |= ui.checkbox(&mut bus.bond_n_pe, "Rozdělení PEN (spojka N–PE)").changed();
        if let BusKind::Slack { .. } = bus.kind {
            ui.label("Typ: napájecí síť (slack)");
            ui.horizontal(|ui| {
                let mut has = bus.sk_mva.is_some();
                if ui.checkbox(&mut has, "S''k sítě").changed() {
                    bus.sk_mva = has.then_some(1000.0);
                    changed = true;
                }
                if let Some(sk) = &mut bus.sk_mva {
                    changed |= ui.add(egui::DragValue::new(sk).speed(10.0).range(1.0..=1e6).suffix(" MVA")).changed();
                }
            });
        } else {
            ui.horizontal(|ui| {
                let mut pv = matches!(bus.kind, BusKind::Pv { .. });
                if ui.checkbox(&mut pv, "Regulace napětí (PV)").changed() {
                    bus.kind = if pv { BusKind::Pv { v_pu: 1.0 } } else { BusKind::Pq };
                    changed = true;
                }
                if let BusKind::Pv { v_pu } = &mut bus.kind {
                    changed |= ui.add(egui::DragValue::new(v_pu).speed(0.001).range(0.8..=1.2).suffix(" p.u.")).changed();
                }
            });
        }

        let n_loads = self.net.loads.len();
        let mut remove = None;
        let mut cycle = None;
        let sel_load = self.selected_load;
        for (li, load) in self.net.loads.iter_mut().enumerate().filter(|(_, l)| l.bus == i) {
            ui.separator();
            if sel_load == Some(li) {
                ui.colored_label(BLUE, "▶ vybraná ve vícepólovém schématu");
            }
            ui.horizontal(|ui| {
                changed |= ui.add(egui::TextEdit::singleline(&mut load.name).desired_width(170.0)).changed();
                if ui.small_button("✕").clicked() {
                    remove = Some(li);
                }
            });
            ui.horizontal(|ui| {
                ui.label("Profil");
                egui::ComboBox::from_id_salt(("profil_z", li)).selected_text(load.profil.nazev()).show_ui(ui, |ui| {
                    for pr in ems_model::Profil::VSE {
                        changed |= ui.selectable_value(&mut load.profil, pr, pr.nazev()).changed();
                    }
                });
            });
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt(("conn", li)).selected_text(conn_label(load.conn)).show_ui(ui, |ui| {
                    for c in CONNS {
                        changed |= ui.selectable_value(&mut load.conn, c, conn_label(c)).changed();
                    }
                });
                if logic::next_phase(load.conn).is_some() && ui.button("Přepnout fázi").clicked() {
                    cycle = Some(li);
                }
            });
            ui.horizontal(|ui| {
                ui.label("P [kW]");
                let mut p = load.p_mw * 1e3;
                if ui.add(egui::DragValue::new(&mut p).speed(0.1).max_decimals(2)).changed() {
                    load.p_mw = p / 1e3;
                    changed = true;
                }
                ui.label("Q [kvar]");
                let mut q = load.q_mvar * 1e3;
                if ui.add(egui::DragValue::new(&mut q).speed(0.1).max_decimals(2)).changed() {
                    load.q_mvar = q / 1e3;
                    changed = true;
                }
            });
        }
        if let Some(li) = remove {
            self.net.loads.remove(li);
            changed = true;
        }
        for (gi, g) in self.net.gens.iter_mut().enumerate().filter(|(_, g)| g.bus == i) {
            ui.separator();
            ui.label(format!("Zdroj {}", g.name));
            ui.horizontal(|ui| {
                ui.label("Profil");
                egui::ComboBox::from_id_salt(("profil_g", gi)).selected_text(g.profil.nazev()).show_ui(ui, |ui| {
                    for pr in ems_model::Profil::VSE {
                        changed |= ui.selectable_value(&mut g.profil, pr, pr.nazev()).changed();
                    }
                });
            });
        }
        if ui.button("+ Přidat zátěž").clicked() {
            self.net.loads.push(Load { name: format!("Z{}", n_loads + 1), bus: i, p_mw: 0.003, q_mvar: 0.0, conn: LoadConn::Phase(Ph::A), znacka: None, profil: Default::default() });
            changed = true;
        }
        changed |= self.motory_panel(ui, i);
        ui.separator();
        if let Some((typ, pocet)) = kompenzace_ui::kompenzace_ui(ui, &self.net, i) {
            for k in 0..pocet {
                let name = format!("{} {}", typ.name, self.net.loads.len() + 1 + k);
                self.net.loads.push(typ.to_load(name, i));
            }
            changed = true;
        }
        if changed {
            self.commit_edit(before);
        }
        if let Some(li) = cycle {
            self.cycle_load_phase(li);
        }

        if self.net.buses[i].v_nom_kv <= 1.0 {
            self.earthing_ui(ui, i);
        }

        let kv = self.net.buses[i].v_nom_kv;
        if let Some(b) = self.lf.as_ref().map(|r| &r.buses[i]) {
            ui.separator();
            ui.heading("Load flow");
            egui::Grid::new("phases").striped(true).show(ui, |ui| {
                for h in ["", "U L–N", "ΔU %", "úhel°"] {
                    ui.label(h);
                }
                ui.end_row();
                for k in 0..3 {
                    ui.label(format!("L{}", k + 1));
                    ui.label(fmt_u(b.u_ln_v[k], kv));
                    let col = if b.drop_pct[k].abs() > 10.0 { RED } else if b.drop_pct[k].abs() > 5.0 { ORANGE } else { GREEN };
                    ui.colored_label(col, format!("{:.2}", b.drop_pct[k]));
                    ui.label(format!("{:.1}", b.angle_deg[k]));
                    ui.end_row();
                }
            });
            ui.label(format!("U sdružená: {} / {} / {}", fmt_u(b.u_ll_v[0], kv), fmt_u(b.u_ll_v[1], kv), fmt_u(b.u_ll_v[2], kv)));
            if b.has_neutral {
                ui.label(format!("Posun N proti zemi: {}", fmt_u(b.u_n_v, kv)));
            }
            ui.colored_label(ok_color(b.vuf_pct <= 2.0), format!("Nesymetrie U2/U1: {:.2} % (mez 2 %)", b.vuf_pct));
        }
        if let Some(s) = self.sc.as_ref().map(|r| &r.buses[i]) {
            ui.separator();
            ui.heading("Zkraty");
            egui::Grid::new("sc").striped(true).show(ui, |ui| {
                let row = |ui: &mut egui::Ui, a: &str, b: String| {
                    ui.label(a);
                    ui.label(b);
                    ui.end_row();
                };
                row(ui, "Ik3 max", fmt_ka(s.ik3_max_ka));
                row(ui, "ip (nárazový)", fmt_ka(s.ip_ka));
                row(ui, "Ik3 min", fmt_ka(s.ik3_min_ka));
                row(ui, "Ik2 min", fmt_ka(s.ik2_min_ka));
                row(ui, &format!("Ik1 max ({})", s.k1_kind), fmt_ka(s.ik1_max_ka));
                row(ui, &format!("Ik1 min ({})", s.k1_kind), fmt_ka(s.ik1_min_ka));
                row(ui, "R/X", format!("{:.3}", s.r_x));
                if let Some(z) = s.zs_ohm {
                    row(ui, "Zs smyčka", format!("{z:.3} Ω"));
                }
                if let Some(e) = s.earthing {
                    row(ui, "Soustava", e.label().to_string());
                }
            });
        }
    }

    /// Volba a použití soustavy sítě (TN-C/TN-S/TN-C-S/TT/IT) pro NN uzel.
    fn earthing_ui(&mut self, ui: &mut egui::Ui, i: usize) {
        ui.separator();
        ui.heading("Soustava sítě");
        let detected = self.net.detect_earthing(i);
        if self.earth_for != Some(i) {
            self.earth_for = Some(i);
            self.earth_sys = detected.unwrap_or(EarthingSystem::TnS);
            self.earth_params = EarthingParams::default();
            self.earth_changes.clear();
        }
        match detected {
            Some(e) => ui.label(format!("Typ sítě: {} (zjištěno)", e.label())),
            None => ui.label("Typ sítě: nezjištěno"),
        };
        egui::ComboBox::from_id_salt("earth_sys").selected_text(self.earth_sys.label()).show_ui(ui, |ui| {
            for e in EarthingSystem::ALL {
                ui.selectable_value(&mut self.earth_sys, e, e.label());
            }
        });
        ui.small(self.earth_sys.describe());
        let sys = self.earth_sys;
        ui.horizontal(|ui| {
            if sys != EarthingSystem::IT {
                ui.label("RB [Ω]");
                ui.add(egui::DragValue::new(&mut self.earth_params.rb_ohm).speed(0.1).range(0.01..=1000.0));
            }
            if matches!(sys, EarthingSystem::TT | EarthingSystem::IT) {
                ui.label("RA [Ω]");
                ui.add(egui::DragValue::new(&mut self.earth_params.ra_ohm).speed(0.5).range(0.01..=1000.0));
            }
        });
        if matches!(sys, EarthingSystem::TnCS | EarthingSystem::TT) {
            let island = self.net.galvanic_island(i);
            let cur = self.earth_params.split_bus.and_then(|b| self.net.buses.get(b)).map(|b| b.name.clone());
            egui::ComboBox::from_label("Místo rozdělení PEN")
                .selected_text(cur.unwrap_or_else(|| "první uzel za zdrojem".into()))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.earth_params.split_bus, None, "první uzel za zdrojem");
                    for b in island {
                        if let Some(bus) = self.net.buses.get(b) {
                            ui.selectable_value(&mut self.earth_params.split_bus, Some(b), bus.name.clone());
                        }
                    }
                });
        }
        if ui.button("Použít na celou NN síť").clicked() {
            let params = self.earth_params;
            if let Some(changes) = self.edit(|n| n.apply_earthing(i, sys, params)) {
                self.status = if changes.is_empty() { "Soustava nastavena.".into() } else { changes.join("; ") };
                self.earth_changes = changes;
            }
        }
        if !self.earth_changes.is_empty() {
            egui::CollapsingHeader::new(format!("Provedené změny ({})", self.earth_changes.len())).show(ui, |ui| {
                for c in &self.earth_changes {
                    ui.small(c);
                }
            });
        }
    }

    /// Volba portu větve (Střed / Vlevo / Vpravo). Vrací true při změně.
    fn port_combo(ui: &mut egui::Ui, id: &str, port: &mut Option<Port>) -> bool {
        let label = |p: Option<Port>| match p {
            None => "Střed",
            Some(Port::Left) => "Vlevo",
            Some(Port::Right) => "Vpravo",
        };
        let mut changed = false;
        egui::ComboBox::from_id_salt(id).selected_text(label(*port)).width(70.0).show_ui(ui, |ui| {
            for p in [None, Some(Port::Left), Some(Port::Right)] {
                changed |= ui.selectable_value(port, p, label(p)).changed();
            }
        });
        changed
    }

    fn branch_panel(&mut self, ui: &mut egui::Ui, k: usize) {
        ui.heading("Větev");
        let before = self.net.clone();
        let cable = self.cable;
        let (lib_reactor, lib_switch) = (self.reactor, self.switch);
        let lib_prot = self.ochrana;
        let ik3_from = self.sc.as_ref().and_then(|r| r.buses.get(self.net.branches[k].from)).map(|b| b.ik3_max_ka);
        let mut changed = false;
        let lf_ib = self.lf.as_ref().and_then(|r| dimenzovani::ib_vetve(r, k));
        let kv_from = self.net.buses[self.net.branches[k].from].v_nom_kv;
        let mut navrh_msg: Option<String> = None;
        let from = self.net.buses[self.net.branches[k].from].name.clone();
        let to = self.net.buses[self.net.branches[k].to].name.clone();
        let br = &mut self.net.branches[k];
        changed |= ui.text_edit_singleline(&mut br.name).changed();
        ui.label(format!("{from} → {to}"));
        ui.horizontal(|ui| {
            ui.label("Připojení:");
            changed |= Self::port_combo(ui, "port_from", &mut br.from_port);
            ui.label("→");
            changed |= Self::port_combo(ui, "port_to", &mut br.to_port);
        });
        match &mut br.kind {
            BranchKind::Line(p) => {
                egui::Grid::new("line").show(ui, |ui| {
                    ui.label("Délka [m]");
                    let mut m = p.length_km * 1e3;
                    if ui.add(egui::DragValue::new(&mut m).speed(1.0).range(0.1..=5e6)).changed() {
                        p.length_km = m / 1e3;
                        changed = true;
                    }
                    ui.end_row();
                    ui.label("R1 [Ω/km]");
                    changed |= ui.add(egui::DragValue::new(&mut p.r_ohm_km).speed(0.01).range(0.0..=100.0)).changed();
                    ui.end_row();
                    ui.label("X1 [Ω/km]");
                    changed |= ui.add(egui::DragValue::new(&mut p.x_ohm_km).speed(0.01).range(0.0..=10.0)).changed();
                    ui.end_row();
                    ui.label("Iz [A]");
                    let mut iz = p.i_max_a.unwrap_or(0.0);
                    if ui.add(egui::DragValue::new(&mut iz).speed(1.0).range(0.0..=1e5)).changed() {
                        p.i_max_a = (iz > 0.0).then_some(iz);
                        changed = true;
                    }
                    ui.end_row();
                });
                if ui
                    .add_enabled(cable.is_some(), egui::Button::new("Použít vybraný kabel z knihovny"))
                    .on_hover_text("Nahradí parametry vedení vybraným kabelem, délka i jistič zůstanou.")
                    .clicked()
                {
                    if let Some(c) = cable {
                        *p = c.to_line(p.length_km);
                        changed = true;
                    }
                }
                if ui
                    .button("Navrhnout kabel")
                    .on_hover_text("Nejmenší kabel z knihovny pro Ib z posledního load flow (úbytek do 5 %), délka zůstane.")
                    .clicked()
                {
                    match lf_ib {
                        None => navrh_msg = Some("Navrhnout kabel: nejdřív spusť Load flow.".to_string()),
                        Some(ib) => match dimenzovani::navrhni_kabel(ib, p.length_km, kv_from, dimenzovani::MEZ_UBYTEK_OSTATNI_PCT, None, p.pe.is_some()) {
                            Some(c) => {
                                *p = c.to_line(p.length_km);
                                changed = true;
                                navrh_msg = Some(format!("Navržen kabel {} (Ib {ib:.1} A, Iz {:.0} A)", c.name, c.iz_a));
                            }
                            None => navrh_msg = Some(format!("Pro Ib {ib:.1} A nebyl v knihovně vhodný kabel.")),
                        },
                    }
                }
                ui.label(match (p.neutral.is_some(), p.pe.is_some()) {
                    (false, false) => "Vodiče: jen fáze (složky 0/1)",
                    (true, false) => "Vodiče: fáze + N/PEN",
                    (false, true) => "Vodiče: fáze + PE",
                    (true, true) => "Vodiče: fáze + N + PE (TN-S)",
                });
            }
            BranchKind::Reactor(p) => {
                egui::Grid::new("reactor").show(ui, |ui| {
                    ui.label("R [Ω]");
                    changed |= ui.add(egui::DragValue::new(&mut p.r_ohm).speed(0.001).range(0.0..=1000.0)).changed();
                    ui.end_row();
                    ui.label("X [Ω]");
                    changed |= ui.add(egui::DragValue::new(&mut p.x_ohm).speed(0.01).range(0.0..=1000.0)).changed();
                    ui.end_row();
                    ui.label("In [A]");
                    changed |= ui.add(egui::DragValue::new(&mut p.in_a).speed(1.0).range(0.0..=1e5)).changed();
                    ui.end_row();
                    ui.label("Un [kV]");
                    changed |= ui.add(egui::DragValue::new(&mut p.un_kv).speed(0.1).range(0.0..=1200.0)).changed();
                    ui.end_row();
                });
                if ui
                    .add_enabled(lib_reactor.is_some(), egui::Button::new("Použít vybranou tlumivku z knihovny"))
                    .on_hover_text("Nahradí parametry tlumivky vybraným typem z knihovny.")
                    .clicked()
                {
                    if let Some(t) = lib_reactor {
                        *p = t.params.clone();
                        changed = true;
                    }
                }
                ui.label("Jen sériová impedance R + jX (bez N/PE a příčné admitance, Z0 = Z1).");
            }
            BranchKind::Switch(p) => {
                egui::ComboBox::from_label("Druh").selected_text(p.kind.label()).show_ui(ui, |ui| {
                    for k in SwitchKind::ALL {
                        changed |= ui.selectable_value(&mut p.kind, k, k.label()).changed();
                    }
                });
                egui::Grid::new("switch").show(ui, |ui| {
                    ui.label("Un [kV]");
                    changed |= ui.add(egui::DragValue::new(&mut p.un_kv).speed(0.1).range(0.0..=1200.0)).changed();
                    ui.end_row();
                    ui.label("In [A]");
                    changed |= ui.add(egui::DragValue::new(&mut p.in_a).speed(1.0).range(0.0..=1e5)).changed();
                    ui.end_row();
                    ui.label("Icw [kA]");
                    changed |= ui.add(egui::DragValue::new(&mut p.icw_ka).speed(0.5).range(0.0..=300.0)).changed();
                    ui.end_row();
                    ui.label("Icn [kA]");
                    changed |= ui.add(egui::DragValue::new(&mut p.icn_ka).speed(0.5).range(0.0..=300.0)).changed();
                    ui.end_row();
                });
                let (txt, col) = if p.closed { ("Stav: zapnuto", GREEN) } else { ("Stav: VYPNUTO (větev se nepočítá)", RED) };
                ui.colored_label(col, txt);
                if ui.button(if p.closed { "Vypnout" } else { "Zapnout" }).clicked() {
                    p.closed = !p.closed;
                    changed = true;
                }
                if ui
                    .add_enabled(lib_switch.is_some(), egui::Button::new("Použít vybraný spínač z knihovny"))
                    .on_hover_text("Nahradí parametry vybraným typem z knihovny, stav zapnuto/vypnuto zůstane.")
                    .clicked()
                {
                    if let Some(t) = lib_switch {
                        let closed = p.closed;
                        *p = t.params.clone();
                        p.closed = closed;
                        changed = true;
                    }
                }
                if let Some(ik) = ik3_from.filter(|ik| ik.is_finite()) {
                    let need = format!("Ik3 max na začátku {ik:.1} kA");
                    if p.kind == SwitchKind::CircuitBreaker && p.icn_ka > 0.0 {
                        ui.colored_label(ok_color(p.icn_ka >= ik), format!("Vypínací schopnost Icn {:.1} kA ≥ {need}", p.icn_ka));
                    } else if p.icw_ka > 0.0 {
                        ui.colored_label(ok_color(p.icw_ka >= ik), format!("Výdržný proud Icw {:.1} kA ≥ {need}", p.icw_ka));
                    }
                }
            }
            BranchKind::Transformer(t) => {
                ui.label(format!("{} MVA, {}/{} kV, uk {} %, Pk {} kW", t.s_mva, t.u_hv_kv, t.u_lv_kv, t.uk_pct, t.pk_kw));
                egui::ComboBox::from_label("Skupina spojení").selected_text(format!("{:?}", t.vector_group)).show_ui(ui, |ui| {
                    for vg in ems_model::VectorGroup::ALL {
                        changed |= ui.selectable_value(&mut t.vector_group, vg, format!("{vg:?}")).changed();
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Odbočka").on_hover_text("Přepínač bez zatížení na VN. Kladná poloha snižuje napětí NN.");
                    changed |= ui.add(egui::DragValue::new(&mut t.tap_pos).speed(0.05).range(-8..=8)).changed();
                    changed |= ui.add(egui::DragValue::new(&mut t.tap_step_pct).speed(0.05).range(0.0..=5.0).prefix("krok ").suffix(" %")).changed();
                });
            }
        }

        ui.separator();
        let mut has = br.protection.is_some();
        if ui.checkbox(&mut has, "Jistič na začátku větve").changed() {
            br.protection = has.then_some(Protection { kind: ProtKind::Mcb(McbCurve::B), in_a: 16.0, icn_ka: 10.0, rcd_ma: None });
            changed = true;
        }
        if let Some(o) = lib_prot {
            if ui
                .button("Použít vybranou ochranu z knihovny")
                .on_hover_text(library_picker::describe(Pick::Ochrana(o)))
                .clicked()
            {
                br.protection = Some(o.protection);
                changed = true;
            }
        }
        if let Some(p) = &mut br.protection {
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("curve").selected_text(match p.kind {
                    ProtKind::Mcb(c) => format!("{c:?}"),
                    ProtKind::FuseGg => "gG".to_string(),
                }).width(50.0).show_ui(ui, |ui| {
                    for c in McbCurve::ALL {
                        changed |= ui.selectable_value(&mut p.kind, ProtKind::Mcb(c), format!("{c:?}")).changed();
                    }
                    changed |= ui.selectable_value(&mut p.kind, ProtKind::FuseGg, "gG").changed();
                });
                changed |= ui.add(egui::DragValue::new(&mut p.in_a).speed(1.0).range(0.5..=6300.0).prefix("In ").suffix(" A")).changed();
                changed |= ui.add(egui::DragValue::new(&mut p.icn_ka).speed(0.5).range(1.0..=150.0).prefix("Icn ").suffix(" kA")).changed();
            });
            ui.horizontal(|ui| {
                let mut rcd = p.rcd_ma.is_some();
                if ui.checkbox(&mut rcd, "Proudový chránič (RCD)").changed() {
                    p.rcd_ma = rcd.then_some(30.0);
                    changed = true;
                }
                if let Some(ma) = &mut p.rcd_ma {
                    egui::ComboBox::from_id_salt("rcd_ma").selected_text(format!("IΔn {ma:.0} mA")).show_ui(ui, |ui| {
                        for v in logic::RCD_MA {
                            changed |= ui.selectable_value(ma, v, format!("{v:.0} mA")).changed();
                        }
                    });
                }
            });
        }
        if changed {
            self.commit_edit(before);
        }
        if let Some(m) = navrh_msg {
            self.status = m;
        }
        if self.net.branches[k].protection.is_some() && ui.button("Selektivita").on_hover_text("Graf t–I ochran na cestě k napájení").clicked() {
            self.selektivita_okno = Some(k);
        }

        if let Some(r) = self.lf.as_ref().map(|r| &r.branches[k]) {
            ui.separator();
            ui.heading("Load flow");
            let i = if matches!(self.net.branches[k].kind, BranchKind::Transformer(_)) { &r.i_to_a } else { &r.i_from_a };
            ui.label(format!("I L1/L2/L3: {:.1} / {:.1} / {:.1} A", i[0], i[1], i[2]));
            if let Some(n) = r.i_n_a {
                ui.label(format!("I N: {n:.1} A"));
            }
            if let Some(pe) = r.i_pe_a {
                ui.label(format!("I PE: {pe:.1} A"));
            }
            ui.label(format!("P = {:.2} kW, ztráty {:.2} kW", r.p_from_mw * 1e3, r.loss_mw * 1e3));
            if let Some(p) = r.loading_pct {
                ui.colored_label(loading_color(Some(p)), format!("Zatížení {p:.1} %"));
            }
            if let Some(prot) = self.net.branches[k].protection {
                let ib = r.max_phase_a();
                ui.colored_label(ok_color(ib <= prot.in_a), format!("Ib = {ib:.1} A ≤ In = {} A", prot.in_a));
            }
        }
        if let Some(c) = self.sc.as_ref().and_then(|r| r.checks.iter().find(|c| c.branch == k)) {
            ui.separator();
            ui.heading("Kontrola jističe");
            ui.colored_label(
                ok_color(c.disconnects),
                format!(
                    "Odpojení do {} s: Ik1min na konci {:.0} A ≥ Ia {:.0} A",
                    c.t_req_s.to_string().replace('.', ","),
                    c.ik1_min_a,
                    c.ia_a
                ),
            );
            ui.colored_label(ok_color(c.icn_ok), "Vypínací schopnost Icn ≥ Ik max na začátku");
            if let Some(ok) = c.in_le_iz {
                ui.colored_label(ok_color(ok), "Ochrana proti přetížení I2 ≤ 1,45·Iz");
            }
            if let Some(ok) = c.rcd_ok {
                ui.colored_label(ok_color(ok), if ok { "RCD: chrání (IΔn dostatečně citlivý)" } else { "RCD: nechrání" });
            }
            if !c.note.is_empty() {
                ui.label(&c.note);
            }
            if !c.disconnects {
                ui.label("Tip: zkrať vedení, zvětši průřez, nebo dej jistič s nižším Ia / proudový chránič.");
            }
        }
    }

    fn summary(&self, ui: &mut egui::Ui) {
        match self.view {
            View::LoadFlow => {
                let Some(r) = &self.lf else { return };
                ui.separator();
                ui.heading("Větve");
                egui::Grid::new("branches").striped(true).show(ui, |ui| {
                    for h in ["Větev", "L1 A", "L2 A", "L3 A", "N A", "zat. %"] {
                        ui.label(h);
                    }
                    ui.end_row();
                    for (b, res) in self.net.branches.iter().zip(&r.branches) {
                        let i = if matches!(b.kind, BranchKind::Transformer(_)) { &res.i_to_a } else { &res.i_from_a };
                        ui.label(&b.name);
                        for k in 0..3 {
                            ui.label(format!("{:.1}", i[k]));
                        }
                        ui.label(res.i_n_a.map(|x| format!("{x:.1}")).unwrap_or_else(|| "-".into()));
                        let pct = res.loading_pct.map(|p| format!("{p:.1}")).unwrap_or_else(|| "-".into());
                        ui.colored_label(loading_color(res.loading_pct), pct);
                        ui.end_row();
                    }
                });
                ui.label(format!("Ze soustavy: {:.3} MW / {:.3} Mvar", r.slack_p_mw, r.slack_q_mvar));
            }
            View::ShortCircuit => {
                let Some(r) = &self.sc else { return };
                ui.separator();
                ui.heading("Zkraty");
                egui::Grid::new("scsum").striped(true).show(ui, |ui| {
                    for h in ["Uzel", "Ik3 max", "Ik1 min", "Zs"] {
                        ui.label(h);
                    }
                    ui.end_row();
                    for (b, s) in self.net.buses.iter().zip(&r.buses) {
                        ui.label(&b.name);
                        ui.label(fmt_ka(s.ik3_max_ka));
                        ui.label(fmt_ka(s.ik1_min_ka));
                        ui.label(s.zs_ohm.map(|z| format!("{z:.3} Ω")).unwrap_or_else(|| "-".into()));
                        ui.end_row();
                    }
                });
                ui.separator();
                ui.heading("Jističe");
                for c in &r.checks {
                    let br = &self.net.branches[c.branch];
                    let p = br.protection.unwrap();
                    ui.colored_label(
                        ok_color(c.ok()),
                        format!("{} {}: Ik1min {:.0} A / Ia {:.0} A", br.name, p.label(), c.ik1_min_a, c.ia_a),
                    );
                }
            }
            View::None => {}
        }
    }

    /// Vícepólové schéma: kreslí `multiline::draw`, klik vybírá uzel/větev/zátěž.
    fn canvas_multi(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, origin: Vec2) {
        use multiline::Hit;
        let selected = match (self.selected_load, self.selected) {
            (Some(l), _) => Some(Hit::Load(l)),
            (None, Some(Sel::Bus(b))) => Some(Hit::Bus(b)),
            (None, Some(Sel::Branch(k))) => Some(Hit::Branch(k)),
            _ => None,
        };
        let dark = ui.visuals().dark_mode;
        let hit = {
            let ctx = multiline::MlCtx { net: &self.net, lf: self.lf.as_ref(), origin, zoom: self.zoom, dark, selected };
            multiline::draw(ui, painter, &ctx)
        };
        let double = ui.input(|i| i.pointer.button_double_clicked(PointerButton::Primary));
        match hit {
            Some(Hit::Bus(b)) => {
                self.selected = Some(Sel::Bus(b));
                self.selected_load = None;
            }
            Some(Hit::Branch(k)) => {
                self.selected = Some(Sel::Branch(k));
                self.selected_load = None;
            }
            Some(Hit::Load(l)) => {
                if let Some(bus) = self.net.loads.get(l).map(|x| x.bus) {
                    self.selected = Some(Sel::Bus(bus));
                    self.selected_load = Some(l);
                    if double {
                        self.cycle_load_phase(l);
                    }
                }
            }
            None => {}
        }
        self.fix_selection();
    }

    fn canvas(&mut self, ui: &mut egui::Ui) {
        let (resp, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
        let canvas_rect = resp.rect;
        // posun plochy: tah levým na prázdném místě (prvky mají přednost), nebo pravým / prostředním
        let shift = ui.input(|i| i.modifiers.shift);
        if !self.multi && resp.drag_started_by(PointerButton::Primary) && shift {
            if let Some(p) = resp.interact_pointer_pos() {
                self.rubber = Some((p, p));
            }
        }
        if let Some((a, _)) = self.rubber {
            if let Some(p) = ui.input(|i| i.pointer.latest_pos()) {
                self.rubber = Some((a, p));
            }
            if resp.drag_stopped() {
                let (a, b) = self.rubber.take().unwrap();
                let (o, z) = (canvas_rect.min.to_vec2() + self.pan, self.zoom);
                let pos: Vec<[f32; 2]> = self.net.buses.iter().map(|b| b.pos).collect();
                let mut hit = vyber::v_obdelniku(&pos, view::screen_to_world(a, o, z), view::screen_to_world(b, o, z));
                hit.retain(|&i| self.viditelna(i));
                self.multisel.extend(hit);
                self.selected = None;
                self.selected_load = None;
            }
        }
        if (resp.dragged_by(PointerButton::Primary) && self.rubber.is_none())
            || resp.dragged_by(PointerButton::Secondary)
            || resp.dragged_by(PointerButton::Middle)
        {
            self.pan += resp.drag_delta();
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        // zoom kolem kurzoru (kolečko / pinch)
        if let Some(hp) = ui.input(|i| i.pointer.hover_pos()).filter(|p| canvas_rect.contains(*p)) {
            let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
            let factor = pinch * (scroll * 0.0015).exp();
            if (factor - 1.0).abs() > 1e-6 {
                let (pan, zoom) = view::zoom_at(self.pan, self.zoom, hp - canvas_rect.min, factor);
                self.pan = pan;
                self.zoom = zoom;
            }
        }
        let zoom = self.zoom;
        let origin = canvas_rect.min.to_vec2() + self.pan;
        let to_screen = |p: [f32; 2]| view::world_to_screen(p, origin, zoom);
        // bod připojení větve: port na konci přípojnice (obrazovkové px), nebo střed
        let attach = |p: [f32; 2], port: Option<Port>| -> Pos2 {
            let c = to_screen(p);
            let q = logic::attach_point([c.x, c.y], port, BUS_HALF_W);
            Pos2::new(q[0], q[1])
        };
        let pointer = ui.input(|i| i.pointer.latest_pos());
        let mut act: Option<Act> = None;
        if resp.clicked() {
            if !shift {
                self.multisel.clear();
            }
            self.selected = None;
            self.selected_load = None;
            if !self.multi && self.tool.places() {
                if let Some(p) = resp.interact_pointer_pos() {
                    act = Some(Act::Place(self.tool, view::snap_pos(view::screen_to_world(p, origin, zoom)), None));
                }
            }
        }
        let text_col = ui.visuals().text_color();
        let font = FontId::proportional(12.0);
        let small = FontId::proportional(11.0);
        let lf = if self.view == View::LoadFlow { self.lf.as_ref() } else { None };
        let (ubytky, zle_jistice): (Vec<f64>, Vec<usize>) = match lf {
            Some(r) => (
                dimenzovani::ubytek_pct(&self.net, r).into_iter().map(|(_, p)| p).collect(),
                dimenzovani::kontrola_jistice_kabelu(&self.net, r).iter().filter(|n| !n.ok).map(|n| n.vetev).collect(),
            ),
            None => (Vec::new(), Vec::new()),
        };
        let sc = if self.view == View::ShortCircuit { self.sc.as_ref() } else { None };

        self.podklad.kresli(&painter, &self.net, origin, zoom);
        // mřížka
        let mut step = view::GRID * zoom;
        while step < 8.0 {
            step *= 2.0;
        }
        let grid_col = ui.visuals().faint_bg_color;
        let mut x = canvas_rect.left() + (origin.x - canvas_rect.left()).rem_euclid(step);
        while x < canvas_rect.right() {
            painter.line_segment([Pos2::new(x, canvas_rect.top()), Pos2::new(x, canvas_rect.bottom())], Stroke::new(1.0_f32, grid_col));
            x += step;
        }
        let mut y = canvas_rect.top() + (origin.y - canvas_rect.top()).rem_euclid(step);
        while y < canvas_rect.bottom() {
            painter.line_segment([Pos2::new(canvas_rect.left(), y), Pos2::new(canvas_rect.right(), y)], Stroke::new(1.0_f32, grid_col));
            y += step;
        }
        let hint = if self.multi { "Vícepólové schéma: klik = vybrat, dvojklik na 1f zátěž = další fáze" } else { self.tool.hint() };
        painter.text(canvas_rect.left_top() + Vec2::new(8.0, 6.0), Align2::LEFT_TOP, hint, small.clone(), text_col);

        if self.multi {
            self.canvas_multi(ui, &painter, origin);
            return;
        }
        let scale = zoom.clamp(0.5, 2.0);
        let bg = ui.visuals().panel_fill;

        // větve
        let mut new_sel = None;
        // počet odboček na jiný list u každé přípojnice (aby se nekryly)
        let mut odbocky = vec![0.0_f32; self.net.buses.len()];
        let mut skok = None;
        for (k, br) in self.net.branches.iter().enumerate() {
            let (vf, vt) = (self.viditelna(br.from), self.viditelna(br.to));
            if !vf && !vt {
                continue;
            }
            let mut port_a = attach(self.net.buses[br.from].pos, br.from_port);
            let mut port_b = attach(self.net.buses[br.to].pos, br.to_port);
            // druhý konec na jiném listu: místo něj krátká odbočka od místní přípojnice
            let mut jinam = None;
            if vf != vt {
                let (zde, tam, port) = if vf { (br.from, br.to, br.from_port) } else { (br.to, br.from, br.to_port) };
                let side = port.map_or(1.0, logic::port_side);
                let dolu = if self.net.buses[tam].pos[1] >= self.net.buses[zde].pos[1] { 1.0 } else { -1.0 };
                let start = if vf { port_a } else { port_b };
                let konec = start + Vec2::new(side * (30.0 + 70.0 * odbocky[zde]), dolu * 80.0) * scale;
                odbocky[zde] += 1.0;
                if vf {
                    port_b = konec;
                } else {
                    port_a = konec;
                }
                jinam = Some((tam, konec, dolu));
            }
            // paralelní větve: odsunout do stran, k portům vedou krátké šikmé přívody
            let par = if jinam.is_some() { 0.0 } else { logic::parallel_offset(&self.net, k) };
            let (mut a, mut b, mut out) = (port_a, port_b, Vec2::ZERO);
            if par != 0.0 {
                let d = (port_b - port_a).normalized();
                let flip = if br.from > br.to { -1.0 } else { 1.0 };
                let off = Vec2::new(-d.y, d.x) * (flip * par * PARALLEL_GAP * scale);
                let stub = d * (12.0 * scale).min((port_b - port_a).length() * 0.2);
                a = port_a + stub + off;
                b = port_b - stub + off;
                out = off.normalized();
            }
            let res = lf.and_then(|r| r.branches.get(k));
            let check = sc.and_then(|r| r.checks.iter().find(|c| c.branch == k));
            let col = match (res, check) {
                _ if zle_jistice.contains(&k) => RED,
                (Some(r), _) => loading_color(r.loading_pct),
                (_, Some(c)) => ok_color(c.ok()),
                _ => GRAY,
            };
            let sty = symbols::Sty { stroke: Stroke::new(2.5_f32, col), bg, scale };
            if par != 0.0 {
                painter.line_segment([port_a, a], sty.stroke);
                painter.line_segment([b, port_b], sty.stroke);
            }
            let len = (b - a).length();
            let dir = if len > 0.1 { (b - a) / len } else { Vec2::Y };
            let mid = a + (b - a) * 0.5;
            let normal = Vec2::new(-dir.y, dir.x) * 28.0;
            let mut name = br.name.clone();
            match &br.kind {
                BranchKind::Transformer(t) => {
                    let half = (22.0 * scale).min(len * 0.5);
                    let hv_first = self.net.buses[br.from].v_nom_kv >= self.net.buses[br.to].v_nom_kv;
                    let (p1, p2) = (mid - dir * half, mid + dir * half);
                    painter.line_segment([a, p1], sty.stroke);
                    painter.line_segment([p2, b], sty.stroke);
                    let (hv, lv) = if hv_first { (p1, p2) } else { (p2, p1) };
                    symbols::transformer(&painter, hv, lv, t.vector_group, &sty);
                    name = format!("{name}  {:?}", t.vector_group);
                }
                BranchKind::Reactor(p) => {
                    match &br.znacka {
                        Some(z) => symbols::znacka_serial(&painter, a, b, z, &sty),
                        None => symbols::reactor(&painter, a, b, &sty),
                    }
                    name = format!("{name}  X {:.2} Ω", p.x_ohm);
                    let selected = self.selected == Some(Sel::Branch(k));
                    painter.circle_filled(mid + normal * 0.45, if selected { 5.0 } else { 2.5 }, if selected { text_col } else { col });
                }
                BranchKind::Switch(p) => {
                    symbols::switch(&painter, a, b, p.kind, p.closed, &sty);
                    name = format!("{name}  {}{}", p.kind.label(), if p.closed { "" } else { " (vypnuto)" });
                    let selected = self.selected == Some(Sel::Branch(k));
                    painter.circle_filled(mid + normal * 0.45, if selected { 5.0 } else { 2.5 }, if selected { text_col } else { col });
                }
                BranchKind::Line(p) => {
                    let (kf, kt) = (self.net.buses[br.from].v_nom_kv, self.net.buses[br.to].v_nom_kv);
                    let (n, pe) = (p.neutral.is_some(), p.pe.is_some());
                    let cond = symbols::Conductors { phases: 3, n, pe, pen: logic::is_pen(n, pe, kf, kt) };
                    let kind = if p.overhead { symbols::LineKind::Overhead } else { symbols::LineKind::Cable };
                    symbols::line(&painter, a, b, kind, cond, &sty);
                    // úchyt pro výběr větve
                    let selected = self.selected == Some(Sel::Branch(k));
                    painter.circle_filled(mid, if selected { 6.0 } else { 3.5 }, if selected { text_col } else { col });
                }
            }
            let hit = ui.interact(Rect::from_center_size(mid, Vec2::splat(22.0)), ui.id().with(("br", k)), Sense::click());
            if matches!(hit.dnd_hover_payload::<Pick>().as_deref(), Some(Pick::Ochrana(_))) {
                painter.circle_stroke(mid, 11.0, Stroke::new(2.0_f32, GREEN));
                if let Some(Pick::Ochrana(o)) = hit.dnd_release_payload::<Pick>().as_deref() {
                    act = Some(Act::Protect(k, o.protection));
                }
            }
            if hit.clicked() {
                if self.tool == Tool::Delete {
                    act = Some(Act::RemoveBranch(k));
                } else {
                    new_sel = Some(Sel::Branch(k));
                    self.selected_load = None;
                }
            }
            // ochrana (jistič / pojistka + případně RCD) 20 % od začátku větve
            if let Some(p) = br.protection {
                let at = a + (b - a) * 0.2;
                let box_col = check.map(|c| ok_color(c.ok())).unwrap_or(text_col);
                let psty = symbols::Sty { stroke: Stroke::new(1.8_f32, box_col), bg, scale };
                match p.kind {
                    ProtKind::Mcb(_) => symbols::mcb(&painter, at, dir, &psty),
                    ProtKind::FuseGg => symbols::fuse(&painter, at, dir, &psty),
                }
                let mut label = p.label();
                if let Some(ma) = p.rcd_ma {
                    symbols::rcd(&painter, at + dir * (18.0 * scale), dir, &psty);
                    label = format!("{label} + RCD {ma:.0} mA");
                }
                let (p, al) = side_label(at, normal * 0.9, out, 0.0);
                painter.text(p, al, label, small.clone(), box_col);
            }
            let (p, al) = side_label(mid, normal, out, 0.0);
            painter.text(p, al, name, small.clone(), text_col);
            if let Some((tam, konec, dolu)) = jinam {
                let cil = &self.net.buses[tam];
                let al = if dolu > 0.0 { Align2::CENTER_TOP } else { Align2::CENTER_BOTTOM };
                let text = format!("→ {} / {}", logic::nazev_listu(&cil.list), cil.name);
                let r = painter.text(konec + Vec2::new(0.0, 4.0 * dolu), al, text, font.clone(), BLUE);
                let hit = ui.interact(r.expand(3.0), ui.id().with(("skok", k)), Sense::click());
                if hit.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    skok = Some(tam);
                }
            }
            if let Some(r) = res {
                let pct = r.loading_pct.map(|p| format!(" | {p:.0} %")).unwrap_or_default();
                let n = r.neutral_a().filter(|x| *x > 0.05).map(|x| format!(" | N {x:.1} A")).unwrap_or_default();
                let (p, al) = side_label(mid, -normal, out, 1.0);
                painter.text(p, al, format!("max {:.1} A{n}{pct}", r.max_phase_a()), small.clone(), col);
            }
            if let Some(c) = check {
                let t = if c.disconnects { "vypne".to_string() } else { format!("NEVYPNE {:.0} < {:.0} A", c.ik1_min_a, c.ia_a) };
                let (p, al) = side_label(mid, -normal, out, 1.0);
                painter.text(p, al, t, small.clone(), ok_color(c.ok()));
            }
        }

        // uzly
        // skryté přípojnice mají prázdný obdélník, takže je target_at netrefí
        let bus_rects: Vec<Rect> = (0..self.net.buses.len())
            .map(|i| match self.viditelna(i) {
                true => Rect::from_center_size(to_screen(self.net.buses[i].pos), Vec2::new(2.0 * BUS_HALF_W, 8.0)),
                false => Rect::NOTHING,
            })
            .collect();
        // přípojnice pod kurzorem: tělo (+6 px) nebo některý z jejích portů
        let target_at = |p: Pos2| -> Option<usize> {
            bus_rects.iter().position(|b| {
                b.expand(6.0).contains(p)
                    || [-1.0_f32, 1.0].iter().any(|&side| {
                        let c = b.center();
                        let pp = logic::port_pos([c.x, c.y], side, BUS_HALF_W);
                        Pos2::new(pp[0], pp[1]).distance(p) <= PORT_HIT_R
                    })
            })
        };
        // port přípojnice `j` přímo pod kurzorem
        let port_at = |j: usize, p: Pos2| -> Option<Port> {
            let c = bus_rects[j].center();
            [-1.0_f32, 1.0].into_iter().find_map(|side| {
                let pp = logic::port_pos([c.x, c.y], side, BUS_HALF_W);
                (Pos2::new(pp[0], pp[1]).distance(p) <= PORT_HIT_R).then(|| logic::side_port(side))
            })
        };
        let mut hover_hint: Option<&'static str> = None;
        for i in 0..self.net.buses.len() {
            if !self.viditelna(i) {
                continue;
            }
            let rect = bus_rects[i];
            let r = ui.interact(rect.expand(6.0), ui.id().with(("bus", i)), Sense::click_and_drag());
            // porty (uzly) na obou koncích; registrované po těle přípojnice, takže mají přednost
            let mut port_hover = [false; 2];
            if self.tool != Tool::Delete {
                for (s, side) in [-1.0_f32, 1.0].into_iter().enumerate() {
                    let c = rect.center();
                    let pp = logic::port_pos([c.x, c.y], side, BUS_HALF_W);
                    let pr = ui.interact(
                        Rect::from_center_size(Pos2::new(pp[0], pp[1]), Vec2::splat(2.0 * PORT_HIT_R)),
                        ui.id().with(("port", i, s)),
                        Sense::click_and_drag(),
                    );
                    port_hover[s] = pr.hovered() || pr.dragged();
                    if pr.hovered() || pr.dragged() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
                        hover_hint = Some(HINT_PORT);
                    }
                    if pr.drag_started_by(PointerButton::Primary) {
                        self.link_from = Some(i);
                        self.link_side = Some(side);
                    }
                    if pr.drag_stopped() && self.link_side.is_some() {
                        let from = self.link_from.take();
                        self.link_side = None;
                        if let (Some(from), Some(p)) = (from, pointer.filter(|p| canvas_rect.contains(*p))) {
                            let fp = logic::side_port(side);
                            match target_at(p) {
                                Some(j) if j == from => {}
                                Some(j) => act = Some(Act::Link(from, fp, j, port_at(j, p))),
                                None => {
                                    act = Some(Act::LinkNew(
                                        from,
                                        fp,
                                        view::snap_pos(view::screen_to_world(p, origin, zoom)),
                                    ))
                                }
                            }
                        }
                    }
                }
            }
            let on_port = port_hover[0] || port_hover[1];
            // posun přípojnice tahem: všechny nástroje kromě Mazat a Vedení/Trafo (tam tah = spojení)
            if !matches!(self.tool, Tool::Delete | Tool::Line | Tool::Trafo | Tool::Reactor | Tool::Switch) {
                if r.hovered() && !on_port {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                    hover_hint = Some(HINT_BODY);
                }
                if r.drag_started_by(PointerButton::Primary) {
                    self.history.push(self.net.clone());
                }
                if r.drag_started() && !self.multisel.contains(&i) {
                    self.multisel.clear();
                }
                if r.clicked() {
                    if shift {
                        if self.multisel.is_empty() {
                            if let Some(Sel::Bus(j)) = self.selected {
                                self.multisel.insert(j);
                            }
                        }
                        vyber::prepnout(&mut self.multisel, i);
                    } else {
                        self.multisel.clear();
                    }
                }
                if r.drag_started() || r.clicked() {
                    new_sel = Some(Sel::Bus(i));
                    self.selected_load = None;
                }
                let skupina = self.multisel.contains(&i) && self.multisel.len() > 1;
                if r.dragged_by(PointerButton::Primary) {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                    let d = r.drag_delta() / zoom;
                    let ids: Vec<usize> = if skupina { self.multisel.iter().copied().collect() } else { vec![i] };
                    for j in ids {
                        self.net.buses[j].pos[0] += d.x;
                        self.net.buses[j].pos[1] += d.y;
                    }
                }
                if r.drag_stopped() {
                    let ids: Vec<usize> = if skupina { self.multisel.iter().copied().collect() } else { vec![i] };
                    for j in ids {
                        let p = self.net.buses[j].pos;
                        self.net.buses[j].pos = view::snap_pos(p);
                    }
                    self.rev += 1;
                }
            }
            match self.tool {
                Tool::Line | Tool::Trafo | Tool::Reactor | Tool::Switch => {
                    if r.drag_started_by(PointerButton::Primary) {
                        if self.tool == Tool::Trafo && self.trafo.is_none() {
                            self.status = "Nejdřív vyber trafo v knihovně.".into();
                        } else {
                            if self.tool == Tool::Line && self.cable.is_none() {
                                self.status = "Kabel nevybrán, použiju obecné parametry.".into();
                            }
                            self.link_from = Some(i);
                            self.link_side = None;
                        }
                    }
                    if r.drag_stopped() && self.link_side.is_none() {
                        if let (Some(from), Some(p)) = (self.link_from.take(), pointer) {
                            if let Some(to) = target_at(p) {
                                act = Some(Act::Connect(from, to));
                            }
                        }
                    }
                    // klik bez tahu = odbočka / trafo z této přípojnice (tlumivka a spínač jen tahem)
                    if r.clicked() && matches!(self.tool, Tool::Line | Tool::Trafo) {
                        act = Some(Act::Place(self.tool, self.net.buses[i].pos, Some(i)));
                    }
                }
                Tool::Load | Tool::Gen => {
                    if r.clicked() {
                        act = Some(Act::Place(self.tool, self.net.buses[i].pos, Some(i)));
                    }
                }
                Tool::Delete => {
                    if r.clicked() {
                        act = Some(Act::RemoveBus(i));
                    }
                }
                Tool::Select | Tool::Bus => {}
            }
            let rect = Rect::from_center_size(to_screen(self.net.buses[i].pos), Vec2::new(2.0 * BUS_HALF_W, 8.0));
            let bus = &self.net.buses[i];
            let lres = lf.and_then(|r| r.buses.get(i));
            let sres = sc.and_then(|r| r.buses.get(i));
            let col = match (lres, sres) {
                (Some(b), _) => bus_color(b),
                (_, Some(_)) => BLUE,
                _ => GRAY,
            };
            symbols::busbar(
                &painter,
                rect.left_center(),
                rect.right_center(),
                &symbols::Sty { stroke: Stroke::new(5.0_f32, col), bg, scale },
            );
            if self.tool != Tool::Delete {
                let is_target = self.link_from.is_some_and(|f| f != i) && pointer.and_then(target_at) == Some(i);
                for (s, side) in [-1.0_f32, 1.0].into_iter().enumerate() {
                    let c = rect.center();
                    let pp = logic::port_pos([c.x, c.y], side, BUS_HALF_W);
                    let pc = Pos2::new(pp[0], pp[1]);
                    let fill = if port_hover[s] || is_target { GREEN } else { bg };
                    painter.circle_filled(pc, PORT_R, fill);
                    painter.circle_stroke(pc, PORT_R, Stroke::new(1.5_f32, col));
                }
            }
            if self.multisel.contains(&i) {
                painter.rect_filled(rect.expand(4.0), 3.0_f32, BLUE.gamma_multiply(0.25));
                painter.rect_stroke(rect.expand(4.0), 3.0_f32, Stroke::new(2.0_f32, BLUE), egui::StrokeKind::Outside);
            }
            if self.selected == Some(Sel::Bus(i)) || new_sel == Some(Sel::Bus(i)) {
                painter.rect_stroke(rect.expand(3.0), 3.0_f32, Stroke::new(1.5_f32, text_col), egui::StrokeKind::Outside);
            }
            let is_slack = matches!(bus.kind, BusKind::Slack { .. });
            let label = if is_slack { format!("{}  (síť)", bus.name) } else { bus.name.clone() };
            if is_slack {
                symbols::grid_infeed(&painter, rect.center_top(), &symbols::Sty { stroke: Stroke::new(2.0_f32, text_col), bg, scale });
                painter.text(rect.left_top() + Vec2::new(0.0, -6.0), Align2::LEFT_BOTTOM, label, font.clone(), text_col);
            } else {
                painter.text(rect.center_top() - Vec2::new(0.0, 6.0), Align2::CENTER_BOTTOM, label, font.clone(), text_col);
            }

            // značky pod přípojnicí: uzemnění, rozdělení PEN, generátory, zátěže
            enum Below {
                Earth,
                ProtEarth,
                PenSplit,
                Gen(Option<ems_model::Znacka>),
                Load(LoadConn, Option<ems_model::Znacka>),
                Motor(Option<ems_model::Znacka>),
            }
            let mut items: Vec<Below> = Vec::new();
            if bus.earth_ohm.is_some() {
                items.push(if logic::bus_uses_pe(&self.net, i) { Below::ProtEarth } else { Below::Earth });
            }
            if bus.bond_n_pe {
                items.push(Below::PenSplit);
            }
            items.extend(self.net.gens.iter().filter(|g| g.bus == i).map(|g| Below::Gen(g.znacka.clone())));
            items.extend(self.net.loads.iter().filter(|l| l.bus == i).map(|l| Below::Load(l.conn, l.znacka.clone())));
            items.extend(self.net.motory.iter().filter(|m| m.bus == i).map(|m| Below::Motor(m.znacka.clone())));
            let bsty = symbols::Sty { stroke: Stroke::new(1.8_f32, text_col), bg, scale };
            for (it, dx) in items.iter().zip(logic::spread(items.len(), 90.0)) {
                let at = rect.center_bottom() + Vec2::new(dx, 0.0);
                match it {
                    Below::Earth => symbols::earth(&painter, at, &bsty),
                    Below::ProtEarth => symbols::protective_earth(&painter, at, &bsty),
                    Below::PenSplit => symbols::pen_split(&painter, at, &bsty),
                    Below::Gen(Some(z)) | Below::Load(_, Some(z)) | Below::Motor(Some(z)) => symbols::znacka_below(&painter, at, z, &bsty),
                    Below::Gen(None) => symbols::generator(&painter, at, &bsty),
                    Below::Motor(None) => symbols::motor(&painter, at, &bsty),
                    Below::Load(c, None) => symbols::load(&painter, at, *c, &bsty),
                }
            }
            let text_y = if items.is_empty() { 6.0 } else { 6.0 + 60.0 * scale };
            let below = rect.center_bottom() + Vec2::new(0.0, text_y);
            if let Some(b) = lres {
                let (lo, hi) = b.u_ln_v.iter().fold((f64::MAX, 0.0_f64), |(lo, hi), &u| (lo.min(u), hi.max(u)));
                let u = if (hi - lo) / hi.max(1e-9) < 1e-3 {
                    fmt_u(hi, bus.v_nom_kv)
                } else {
                    format!("{}…{}", fmt_u(lo, bus.v_nom_kv), fmt_u(hi, bus.v_nom_kv))
                };
                let du = ubytky.get(i).copied().unwrap_or(0.0).abs();
                let du_col = if du <= dimenzovani::MEZ_UBYTEK_SVETLO_PCT {
                    GREEN
                } else if du <= dimenzovani::MEZ_UBYTEK_OSTATNI_PCT {
                    ORANGE
                } else {
                    RED
                };
                painter.text(below, Align2::CENTER_TOP, format!("{u}  ΔU {:.2} %  nesym {:.2} %", b.worst_drop_pct(), b.vuf_pct), small.clone(), du_col);
            }
            if let Some(s) = sres {
                let zs = s.zs_ohm.map(|z| format!("  Zs {z:.3} Ω")).unwrap_or_default();
                painter.text(
                    below,
                    Align2::CENTER_TOP,
                    format!("Ik3 {}  Ik1min {}{zs}", fmt_ka(s.ik3_max_ka), fmt_ka(s.ik1_min_ka)),
                    small.clone(),
                    text_col,
                );
            }
        }

        // tažení z portu / těla mimo plátno nebo zrušené: zahodit
        if self.link_from.is_some() && !ui.input(|i| i.pointer.primary_down()) {
            self.link_from = None;
            self.link_side = None;
        }
        // nápověda při najetí na přípojnici / port
        if let Some(h) = hover_hint {
            if self.status != h {
                self.status = h.into();
            }
            self.hover_hint = Some(h);
        } else if let Some(h) = self.hover_hint.take() {
            if self.status == h {
                self.status = self.tool.hint().into();
            }
        }

        // přetažení nástroje z panelu na plátno
        if let Some(p) = pointer.filter(|p| canvas_rect.contains(*p)) {
            if let Some(t) = resp.dnd_hover_payload::<Tool>() {
                let on = target_at(p);
                if let Some(j) = on {
                    painter.rect_stroke(bus_rects[j].expand(4.0), 3.0_f32, Stroke::new(2.0_f32, GREEN), egui::StrokeKind::Outside);
                }
                let what = if on.is_some() { "připojit k přípojnici" } else { "vložit sem" };
                painter.text(p + Vec2::new(14.0, 14.0), Align2::LEFT_TOP, format!("{} – {what}", t.label()), small.clone(), text_col);
            }
            // pozor: release_payload zahodí i náklad jiného typu, proto nejdřív kontrola typu
            if let Some(t) = resp.dnd_hover_payload::<Tool>().and_then(|_| resp.dnd_release_payload::<Tool>()) {
                let on = target_at(p);
                let pos = match on {
                    Some(j) => self.net.buses[j].pos,
                    None => view::snap_pos(view::screen_to_world(p, origin, zoom)),
                };
                self.tool = *t;
                act = Some(Act::Place(*t, pos, on));
            }
        }

        // přetažení položky knihovny na plátno
        if let Some(p) = pointer.filter(|p| canvas_rect.contains(*p)) {
            if let Some(pick) = resp.dnd_hover_payload::<Pick>() {
                if let Some(j) = target_at(p) {
                    painter.rect_stroke(bus_rects[j].expand(4.0), 3.0_f32, Stroke::new(2.0_f32, GREEN), egui::StrokeKind::Outside);
                }
                painter.text(p + Vec2::new(14.0, 14.0), Align2::LEFT_TOP, library_picker::describe(*pick), small.clone(), text_col);
            }
            if let Some(pick) = resp.dnd_release_payload::<Pick>() {
                let on = target_at(p);
                let pos = match on {
                    Some(j) => self.net.buses[j].pos,
                    None => view::snap_pos(view::screen_to_world(p, origin, zoom)),
                };
                act = Some(Act::Drop(*pick, pos, on));
            }
        }

        // gumová čára při tažení nové větve
        if let (Some(from), Some(p)) = (self.link_from, pointer) {
            if let Some(fr) = bus_rects.get(from) {
                let start = match self.link_side {
                    Some(side) => {
                        let c = fr.center();
                        let pp = logic::port_pos([c.x, c.y], side, BUS_HALF_W);
                        Pos2::new(pp[0], pp[1])
                    }
                    None => fr.center(),
                };
                painter.line_segment([start, p], Stroke::new(2.0_f32, BLUE));
                if let Some(t) = target_at(p).filter(|t| *t != from) {
                    painter.rect_stroke(bus_rects[t].expand(4.0), 3.0_f32, Stroke::new(2.0_f32, GREEN), egui::StrokeKind::Outside);
                }
            }
        }

        if let Some((a, b)) = self.rubber {
            let r = Rect::from_two_pos(a, b);
            painter.rect_filled(r, 0.0_f32, BLUE.gamma_multiply(0.15));
            painter.rect_stroke(r, 0.0_f32, Stroke::new(1.0_f32, BLUE), egui::StrokeKind::Inside);
        }
        if new_sel.is_some() {
            self.selected = new_sel;
        }
        if let Some(a) = act {
            self.apply(a);
        }
        if let Some(j) = skok {
            let pos = self.net.buses[j].pos;
            self.pan = canvas_rect.size() / 2.0 - Vec2::new(pos[0], pos[1]) * zoom;
            self.multisel.clear();
            self.selected = Some(Sel::Bus(j));
            self.prepni_list(self.net.buses[j].list.clone());
        }
    }
}

/// Umístění popisku větve. Jediná větev: `anchor + def`. Paralelní (`out` = směr ven od sousedů):
/// text roste směrem ven, `line` = pořadí řádku.
// shortcut: prostřední ze 3+ paralelních větví má popisky na výchozím místě a mohou se krýt se sousedy.
fn side_label(anchor: Pos2, def: Vec2, out: Vec2, line: f32) -> (Pos2, Align2) {
    if out == Vec2::ZERO {
        (anchor + def, Align2::CENTER_CENTER)
    } else if out.x.abs() > 0.5 {
        let al = if out.x > 0.0 { Align2::LEFT_CENTER } else { Align2::RIGHT_CENTER };
        (anchor + out * 12.0 + Vec2::new(0.0, 14.0 * line), al)
    } else {
        (anchor + out * (14.0 + 14.0 * line), Align2::CENTER_CENTER)
    }
}

/// Nová přípojnice; na obsazeném místě se posune vedle.
fn add_bus_free(n: &mut Network, name: String, un: f64, pos: [f32; 2], list: &str) -> usize {
    let pos = logic::free_spot(n, pos, BUS_HALF_W, list);
    let i = n.add_bus(name, un, pos);
    n.buses[i].list = list.into();
    i
}

/// Přidá větev a nastaví porty podle skutečného from/to (trafo se může otočit VN↔NN).
fn add_branch_ported(
    n: &mut Network,
    name: String,
    from: usize,
    to: usize,
    kind: BranchKind,
    fp: Port,
    tp: Port,
) -> Result<usize, EditError> {
    let k = n.add_branch(name, from, to, kind)?;
    let (a, b) = if n.branches[k].from == from { (fp, tp) } else { (tp, fp) };
    n.set_branch_ports(k, Some(a), Some(b))?;
    Ok(k)
}

#[cfg(test)]
mod port_tests {
    use super::*;
    use ems_model::TrafoParams;

    #[test]
    fn ported_trafo_keeps_ports_after_swap() {
        let mut n = Network::new_empty("t", 22.0);
        let lv = n.add_bus("NN".into(), 0.4, [0.0, 200.0]);
        let t = BranchKind::Transformer(TrafoParams { s_mva: 0.4, u_hv_kv: 22.0, u_lv_kv: 0.4, uk_pct: 4.0, pk_kw: 4.6, ..Default::default() });
        // tah z NN (port vlevo) na VN (port vpravo) → trafo se otočí na VN→NN
        let k = add_branch_ported(&mut n, "T".into(), lv, 0, t, Port::Left, Port::Right).unwrap();
        let b = &n.branches[k];
        assert_eq!((b.from, b.to), (0, lv));
        assert_eq!((b.from_port, b.to_port), (Some(Port::Right), Some(Port::Left)));
    }

    #[test]
    fn ported_line() {
        let mut n = Network::new_empty("t", 0.4);
        let u = n.add_bus("U1".into(), 0.4, [300.0, 100.0]);
        let k = add_branch_ported(&mut n, "K".into(), 0, u, BranchKind::Line(LineParams::default()), Port::Right, Port::Left).unwrap();
        assert_eq!((n.branches[k].from_port, n.branches[k].to_port), (Some(Port::Right), Some(Port::Left)));
    }
}

#[cfg(test)]
mod list_tests {
    use super::*;

    #[test]
    fn podlisty_stav_aplikace() {
        let mut a = App::load(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/ukazka.ron").into());
        // jen přepnutí pohledu není změna
        a.novy_list();
        a.prepni_list(String::new());
        assert!(!a.neulozeno() && !a.history.can_undo());
        a.selected = Some(Sel::Bus(1));
        a.presun_na_list(&[1], "List 1".into());
        assert!(a.neulozeno() && a.history.can_undo() && a.selected.is_none());
        a.prepni_list("List 1".into());
        a.act_add_bus([0.0, 0.0]);
        assert_eq!(a.net.buses.last().unwrap().list, "List 1");
        a.prejmenuj_list("RS1");
        assert_eq!(a.list, "RS1");
        a.undo();
        assert!(a.list.is_empty());
        a.prepni_list("List 1".into());
        a.open();
        assert!(a.list.is_empty() && a.multisel.is_empty() && !a.neulozeno());
    }
}
