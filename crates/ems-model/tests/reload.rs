//! Přenačtení knihoven po uložení vlastní součástky (samostatný proces kvůli proměnné HOME).

use ems_model::vlastni::{self, Formular, Kategorie, Chovani};
use ems_model::{library, ochrany_lib, prvky_lib, zdroje_lib};

#[test]
fn ulozeni_a_reload() {
    let home = std::env::temp_dir().join(format!("ems-reload-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    std::env::set_var("HOME", &home);

    // první použití načte knihovny bez vlastních položek
    assert!(library::find_cable("Reload kabel").is_none());
    let before = library::cables().len();

    let mk = |k: Kategorie, n: &str| {
        let mut f = Formular { kategorie: k, nazev: n.into(), ..Default::default() };
        f.r = "0,5".into(); f.x = "0,1".into(); f.iz = "100".into(); f.un = "0,4".into();
        f.s_mva = "1".into(); f.u_vn = "22".into(); f.u_nn = "0,4".into(); f.uk = "6".into(); f.pk = "10".into();
        f.in_a = "16".into(); f.icn = "6".into(); f.p_kw = "10".into(); f.s_kva = "10".into(); f.q_kvar = "30".into();
        f.kat_nazev = "Měnič".into();
        f
    };
    for (k, n) in [
        (Kategorie::Kabel, "Reload kabel"),
        (Kategorie::Trafo, "Reload trafo"),
        (Kategorie::Tlumivka, "Reload tlumivka"),
        (Kategorie::Spinac, "Reload spinac"),
        (Kategorie::Ochrana, "Reload ochrana"),
        (Kategorie::Zdroj, "Reload zdroj"),
        (Kategorie::Kompenzace, "Reload komp"),
    ] {
        vlastni::uloz(mk(k, n).sestav().unwrap()).unwrap();
    }
    let mut v = mk(Kategorie::Vlastni, "Reload vlastni");
    v.chovani = Chovani::Zatez;
    vlastni::uloz(v.sestav().unwrap()).unwrap();

    assert_eq!(library::cables().len(), before + 1);
    let c = library::find_cable("Reload kabel").unwrap();
    assert_eq!(c.vyrobce, "Vlastní");
    assert!(library::find_trafo("Reload trafo").is_some());
    assert!(prvky_lib::find_tlumivka("Reload tlumivka").is_some());
    assert!(prvky_lib::find_spinac("Reload spinac").is_some());
    assert!(ochrany_lib::find_ochrana("Reload ochrana").is_some());
    assert!(zdroje_lib::find_zdroj("Reload zdroj").is_some());
    let k = zdroje_lib::find_kompenzace("Reload komp").unwrap();
    assert!(k.q_mvar < 0.0);
    let vl = vlastni::find_vlastni("Reload vlastni").unwrap();
    assert_eq!(vl.znacka.as_ref().unwrap().text, "Měni");
    assert!(library::warnings().is_empty(), "{:?}", library::warnings());
    assert!(prvky_lib::warnings().is_empty());
    assert!(ochrany_lib::warnings().is_empty());
    assert!(zdroje_lib::warnings().is_empty());

    // duplicitní název už nejde uložit
    assert!(mk(Kategorie::Kabel, "Reload kabel").chyby().iter().any(|e| e.contains("existuje")));
    let _ = std::fs::remove_dir_all(&home);
}

/// Soubory bez podlistů se načtou na hlavní list; přiřazení listu přežije uložení.
#[test]
fn podlisty_v_souboru() {
    let ron = include_str!("../../../examples/ukazka.ron");
    let mut net = ems_model::Network::from_ron(ron).unwrap();
    assert!(net.buses.iter().all(|b| b.list.is_empty()));
    assert!(!net.to_ron().contains("list:"));
    net.buses[1].list = "RS1".into();
    let znovu = ems_model::Network::from_ron(&net.to_ron()).unwrap();
    assert_eq!(znovu.buses[1].list, "RS1");
    assert!(znovu.buses[0].list.is_empty());
}
