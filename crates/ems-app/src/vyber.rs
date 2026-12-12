//! Čistá logika výběru více přípojnic: obdélník, přepnutí, zarovnání.

use std::collections::BTreeSet;

/// Indexy přípojnic, jejichž střed leží v obdélníku daném dvěma rohy (libovolné pořadí).
pub fn v_obdelniku(pozice: &[[f32; 2]], a: [f32; 2], b: [f32; 2]) -> Vec<usize> {
    let (x0, x1) = (a[0].min(b[0]), a[0].max(b[0]));
    let (y0, y1) = (a[1].min(b[1]), a[1].max(b[1]));
    pozice
        .iter()
        .enumerate()
        .filter(|(_, p)| p[0] >= x0 && p[0] <= x1 && p[1] >= y0 && p[1] <= y1)
        .map(|(i, _)| i)
        .collect()
}

/// Přidá `i` do výběru, nebo ho odebere, je-li už vybrané.
pub fn prepnout(sel: &mut BTreeSet<usize>, i: usize) {
    if !sel.remove(&i) {
        sel.insert(i);
    }
}

/// Zarovná vybrané na střed výběru. `vodorovne` = stejné y (řada), jinak stejné x (sloupec).
pub fn zarovnat(pozice: &mut [[f32; 2]], sel: &BTreeSet<usize>, vodorovne: bool) {
    let os = if vodorovne { 1 } else { 0 };
    let hodn: Vec<f32> = sel.iter().filter_map(|&i| pozice.get(i)).map(|p| p[os]).collect();
    if hodn.len() < 2 {
        return;
    }
    let stred = (hodn.iter().cloned().fold(f32::MAX, f32::min) + hodn.iter().cloned().fold(f32::MIN, f32::max)) / 2.0;
    let stred = crate::view::snap(stred, crate::view::GRID);
    for &i in sel {
        if let Some(p) = pozice.get_mut(i) {
            p[os] = stred;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn obdelnik_vybere_uvnitr() {
        let p = [[0.0, 0.0], [50.0, 50.0], [100.0, 100.0], [-10.0, 20.0]];
        assert_eq!(v_obdelniku(&p, [60.0, 120.0], [-20.0, -5.0]), vec![0, 1, 3]);
        assert!(v_obdelniku(&p, [200.0, 200.0], [300.0, 300.0]).is_empty());
    }

    #[test]
    fn prepnuti_a_zarovnani() {
        let mut s = BTreeSet::new();
        prepnout(&mut s, 1);
        prepnout(&mut s, 2);
        prepnout(&mut s, 1);
        assert_eq!(s.len(), 1);
        s.insert(0);
        let mut p = [[0.0, 0.0], [10.0, 99.0], [100.0, 200.0]];
        zarovnat(&mut p, &s, true);
        assert_eq!((p[0][1], p[2][1], p[1][1]), (100.0, 100.0, 99.0));
    }
}
