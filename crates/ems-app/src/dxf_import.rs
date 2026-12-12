//! Import ASCII DXF jako podklad pod schéma. Obecné DXF nemá elektrický význam,
//! proto se nepřevádí na prvky sítě, jen se uchová geometrie pro kreslení.
//! Souřadnice zůstávají v DXF (Y nahoru); převod do editoru dělá kreslení.

type P = [f32; 2];

#[derive(Debug, Clone, PartialEq)]
pub enum Tvar {
    Cara(P, P),
    /// Lomená čára (LWPOLYLINE, POLYLINE); `true` = uzavřená.
    Lomena(Vec<P>, bool),
    Kruh(P, f32),
    /// Oblouk, úhly ve stupních proti směru hodinových ručiček (Y nahoru).
    Oblouk(P, f32, f32, f32),
    Text(P, f32, String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entita {
    /// Index do `Podklad::vrstvy`.
    pub vrstva: usize,
    pub tvar: Tvar,
}

#[derive(Debug, Clone, Default)]
pub struct Podklad {
    pub entity: Vec<Entita>,
    /// Ohraničení geometrie (min, max) v souřadnicích DXF; None = prázdné.
    pub bbox: Option<(P, P)>,
    pub vrstvy: Vec<String>,
    /// Počet bloků (INSERT), které se přeskočily.
    pub bloky: usize,
    /// Počet ostatních přeskočených entit.
    pub preskoceno: usize,
}

impl Podklad {
    pub fn zprava(&self) -> String {
        let mut s = format!("Podklad: {} entit, {} vrstev", self.entity.len(), self.vrstvy.len());
        if self.bloky > 0 {
            s += &format!("; přeskočeno bloků (INSERT): {}", self.bloky);
        }
        if self.preskoceno > 0 {
            s += &format!("; přeskočeno ostatních entit: {}", self.preskoceno);
        }
        s
    }
}

pub fn nacti(cesta: &str) -> Result<Podklad, String> {
    let b = std::fs::read(cesta).map_err(|e| format!("{cesta}: {e}"))?;
    parsuj_bajty(&b)
}

pub fn parsuj_bajty(b: &[u8]) -> Result<Podklad, String> {
    if b.starts_with(b"AutoCAD Binary DXF") {
        return Err("Binární DXF není podporováno; ulož v AutoCADu jako ASCII DXF.".into());
    }
    parsuj(&String::from_utf8_lossy(b))
}

type Skupiny = Vec<(i32, String)>;

fn hodnota(g: &Skupiny, kod: i32) -> Option<f32> {
    g.iter().find(|(k, _)| *k == kod).and_then(|(_, v)| v.parse().ok())
}

/// Zbaví MTEXT formátovacích kódů.
fn plain_mtext(s: &str) -> String {
    let mut o = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\\' => match it.next() {
                Some('P') | Some('p') => o.push(' '),
                Some('\\') => o.push('\\'),
                Some(x) if "fFHCcQTAWLlOoKk".contains(x) => {
                    for d in it.by_ref() {
                        if d == ';' {
                            break;
                        }
                    }
                }
                _ => {}
            },
            '{' | '}' => {}
            _ => o.push(c),
        }
    }
    o.trim().to_string()
}

pub fn parsuj(text: &str) -> Result<Podklad, String> {
    let radky: Vec<&str> = text.lines().collect();
    let mut pary: Skupiny = Vec::new();
    for ch in radky.chunks(2) {
        if ch.len() < 2 {
            break;
        }
        let Ok(k) = ch[0].trim().parse::<i32>() else {
            return Err("Soubor nevypadá jako ASCII DXF (neplatný kód skupiny).".into());
        };
        pary.push((k, ch[1].trim().to_string()));
    }
    if !pary.iter().any(|(k, v)| *k == 0 && v == "SECTION") {
        return Err("Soubor nevypadá jako ASCII DXF (chybí SECTION).".into());
    }
    // sekce ENTITIES
    let mut i = 0;
    let mut nalezeno = false;
    while i + 1 < pary.len() {
        if pary[i] == (0, "SECTION".to_string()) && pary[i + 1] == (2, "ENTITIES".to_string()) {
            i += 2;
            nalezeno = true;
            break;
        }
        i += 1;
    }
    if !nalezeno {
        return Err("DXF neobsahuje sekci ENTITIES.".into());
    }
    // rozdělení na entity
    let mut ent: Vec<(String, Skupiny)> = Vec::new();
    while i < pary.len() {
        let (k, v) = &pary[i];
        if *k == 0 {
            if v == "ENDSEC" {
                break;
            }
            ent.push((v.clone(), Vec::new()));
        } else if let Some(e) = ent.last_mut() {
            e.1.push((*k, v.clone()));
        }
        i += 1;
    }

    let mut p = Podklad::default();
    let vrstva = |p: &mut Podklad, g: &Skupiny| -> usize {
        let n = g.iter().find(|(k, _)| *k == 8).map(|(_, v)| v.clone()).unwrap_or_else(|| "0".into());
        match p.vrstvy.iter().position(|x| *x == n) {
            Some(i) => i,
            None => {
                p.vrstvy.push(n);
                p.vrstvy.len() - 1
            }
        }
    };
    let bod = |g: &Skupiny, kx: i32, ky: i32| -> P { [hodnota(g, kx).unwrap_or(0.0), hodnota(g, ky).unwrap_or(0.0)] };
    // otevřená POLYLINE: (vrstva, body, uzavřená)
    let mut poly: Option<(usize, Vec<P>, bool)> = None;
    for (typ, g) in &ent {
        let tvar = match typ.as_str() {
            "LINE" => Some(Tvar::Cara(bod(g, 10, 20), bod(g, 11, 21))),
            "LWPOLYLINE" => {
                let mut body: Vec<P> = Vec::new();
                for (k, v) in g {
                    let x: f32 = v.parse().unwrap_or(0.0);
                    match k {
                        10 => body.push([x, 0.0]),
                        20 => {
                            if let Some(b) = body.last_mut() {
                                b[1] = x;
                            }
                        }
                        _ => {}
                    }
                }
                let zav = hodnota(g, 70).map(|f| f as i32 & 1 == 1).unwrap_or(false);
                Some(Tvar::Lomena(body, zav))
            }
            "POLYLINE" => {
                let vr = vrstva(&mut p, g);
                poly = Some((vr, Vec::new(), hodnota(g, 70).map(|f| f as i32 & 1 == 1).unwrap_or(false)));
                None
            }
            "VERTEX" => {
                if let Some((_, b, _)) = poly.as_mut() {
                    b.push(bod(g, 10, 20));
                }
                None
            }
            "SEQEND" => {
                if let Some((vr, b, z)) = poly.take() {
                    p.entity.push(Entita { vrstva: vr, tvar: Tvar::Lomena(b, z) });
                }
                None
            }
            "CIRCLE" => Some(Tvar::Kruh(bod(g, 10, 20), hodnota(g, 40).unwrap_or(0.0))),
            "ARC" => Some(Tvar::Oblouk(bod(g, 10, 20), hodnota(g, 40).unwrap_or(0.0), hodnota(g, 50).unwrap_or(0.0), hodnota(g, 51).unwrap_or(360.0))),
            "TEXT" | "MTEXT" => {
                let mut t = String::new();
                // MTEXT: souvislé kusy (kód 3) předcházejí poslední (kód 1)
                for (k, v) in g {
                    if *k == 3 {
                        t += v;
                    }
                }
                if let Some((_, v)) = g.iter().find(|(k, _)| *k == 1) {
                    t += v;
                }
                if typ == "MTEXT" {
                    t = plain_mtext(&t);
                }
                Some(Tvar::Text(bod(g, 10, 20), hodnota(g, 40).unwrap_or(2.5), t))
            }
            "INSERT" => {
                p.bloky += 1;
                None
            }
            _ => {
                p.preskoceno += 1;
                None
            }
        };
        if let Some(t) = tvar {
            let vr = vrstva(&mut p, g);
            p.entity.push(Entita { vrstva: vr, tvar: t });
        }
    }
    // ohraničení
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    let mut pridej = |q: P, r: f32| {
        for a in 0..2 {
            lo[a] = lo[a].min(q[a] - r);
            hi[a] = hi[a].max(q[a] + r);
        }
    };
    for e in &p.entity {
        match &e.tvar {
            Tvar::Cara(a, b) => {
                pridej(*a, 0.0);
                pridej(*b, 0.0);
            }
            Tvar::Lomena(v, _) => v.iter().for_each(|q| pridej(*q, 0.0)),
            Tvar::Kruh(c, r) | Tvar::Oblouk(c, r, _, _) => pridej(*c, *r),
            Tvar::Text(q, _, _) => pridej(*q, 0.0),
        }
    }
    if lo[0] <= hi[0] {
        p.bbox = Some((lo, hi));
    }
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ems_model::Network;

    fn dxf(ent: &str) -> String {
        format!("0\nSECTION\n2\nENTITIES\n{ent}0\nENDSEC\n0\nEOF\n")
    }

    #[test]
    fn maly_dxf() {
        let t = dxf(concat!(
            "0\nLINE\n8\nZDI\n10\n0.0\n20\n0.0\n11\n100.0\n21\n50.0\n",
            "0\nLWPOLYLINE\n8\nZDI\n90\n3\n70\n1\n10\n0\n20\n0\n10\n10\n20\n0\n10\n10\n20\n10\n",
            "0\nCIRCLE\n8\nKRUHY\n10\n20\n20\n20\n40\n5\n",
            "0\nTEXT\n8\nTXT\n10\n1\n20\n2\n40\n3\n1\nMístnost\n",
            "0\nMTEXT\n8\nTXT\n10\n1\n20\n2\n40\n3\n1\n{\\fArial;Hala}\\Pdva\n",
            "0\nINSERT\n8\n0\n2\nBLK\n10\n0\n20\n0\n",
            "0\nHATCH\n8\n0\n",
        ));
        let p = parsuj(&t).unwrap();
        assert_eq!(p.entity.len(), 5);
        assert_eq!(p.vrstvy, vec!["ZDI", "KRUHY", "TXT"]);
        assert_eq!(p.bloky, 1);
        assert_eq!(p.preskoceno, 1);
        assert_eq!(p.entity[0].tvar, Tvar::Cara([0.0, 0.0], [100.0, 50.0]));
        assert_eq!(p.entity[1].tvar, Tvar::Lomena(vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]], true));
        assert_eq!(p.entity[3].tvar, Tvar::Text([1.0, 2.0], 3.0, "Místnost".into()));
        assert_eq!(p.entity[4].tvar, Tvar::Text([1.0, 2.0], 3.0, "Hala dva".to_string()));
        assert_eq!(p.bbox, Some(([0.0, 0.0], [100.0, 50.0])));
        assert!(p.zprava().contains("bloků"));
    }

    #[test]
    fn polyline_vertex() {
        let t = dxf("0\nPOLYLINE\n8\nA\n70\n0\n0\nVERTEX\n8\nA\n10\n1\n20\n2\n0\nVERTEX\n8\nA\n10\n3\n20\n4\n0\nSEQEND\n");
        let p = parsuj(&t).unwrap();
        assert_eq!(p.entity[0].tvar, Tvar::Lomena(vec![[1.0, 2.0], [3.0, 4.0]], false));
    }

    #[test]
    fn binarni_odmitnut() {
        let e = parsuj_bajty(b"AutoCAD Binary DXF\r\n\x1a\x00").unwrap_err();
        assert!(e.contains("Binární"));
    }

    #[test]
    fn roundtrip_vlastni_export() {
        let p = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/ukazka.ron");
        let net = Network::from_ron(&std::fs::read_to_string(p).unwrap()).unwrap();
        assert!(net.podklad.is_none(), "staré RON bez podkladu se načte");
        let pod = parsuj(&crate::dxf::to_dxf(&net)).unwrap();
        assert!(!pod.entity.is_empty());
        assert!(pod.vrstvy.iter().any(|v| v == "PRIPOJNICE"));
        assert!(pod.entity.iter().any(|e| matches!(e.tvar, Tvar::Cara(..))));
        assert!(pod.entity.iter().any(|e| matches!(e.tvar, Tvar::Text(..))));
        assert!(pod.bbox.is_some());
    }
}
