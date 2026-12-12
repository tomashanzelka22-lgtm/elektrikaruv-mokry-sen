//! Nástroje editoru a čisté pomocné funkce (pojmenování větví).

use eframe::egui::Key;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Select,
    Bus,
    Line,
    Trafo,
    Reactor,
    Switch,
    Load,
    Gen,
    Delete,
}

impl Tool {
    pub const ALL: [Tool; 9] = [Tool::Select, Tool::Bus, Tool::Line, Tool::Trafo, Tool::Reactor, Tool::Switch, Tool::Load, Tool::Gen, Tool::Delete];

    /// Nástroje, které vkládají prvek (lze je i přetáhnout z panelu na plátno).
    pub fn places(self) -> bool {
        matches!(self, Tool::Bus | Tool::Line | Tool::Trafo | Tool::Load | Tool::Gen)
    }

    pub fn label(self) -> &'static str {
        match self {
            Tool::Select => "Výběr (V)",
            Tool::Bus => "Přípojnice (P)",
            Tool::Line => "Vedení/kabel (K)",
            Tool::Trafo => "Trafo (T)",
            Tool::Reactor => "Tlumivka (R)",
            Tool::Switch => "Spínač (S)",
            Tool::Load => "Zátěž (Z)",
            Tool::Gen => "Zdroj (G)",
            Tool::Delete => "Mazat (X / Del)",
        }
    }

    pub fn key(self) -> Key {
        match self {
            Tool::Select => Key::V,
            Tool::Bus => Key::P,
            Tool::Line => Key::K,
            Tool::Trafo => Key::T,
            Tool::Reactor => Key::R,
            Tool::Switch => Key::S,
            Tool::Load => Key::Z,
            Tool::Gen => Key::G,
            Tool::Delete => Key::X,
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Tool::Select => "Výběr: klik = vybrat, tah = posun přípojnice, tah z kolečka = připojit",
            Tool::Bus => "Přípojnice: klikni na prázdné místo; tah = posun, tah z kolečka = připojit",
            Tool::Line => "Vedení: klik = nové vedení (na přípojnici = odbočka), tah mezi přípojnicemi = spojit",
            Tool::Trafo => "Trafo: klik = nové trafo s přípojnicemi (na přípojnici = připojit), tah mezi přípojnicemi = spojit",
            Tool::Reactor => "Tlumivka: tah mezi přípojnicemi = sériová tlumivka (typ z knihovny)",
            Tool::Switch => "Spínač: tah mezi přípojnicemi = spínací prvek (typ z knihovny); zapnout/vypnout v panelu větve",
            Tool::Load => "Zátěž: klik na přípojnici, nebo do prázdna (vznikne i přípojnice)",
            Tool::Gen => "Zdroj: klik na přípojnici, nebo do prázdna (vznikne i přípojnice)",
            Tool::Delete => "Mazat: klikni na uzel nebo kolečko větve",
        }
    }
}

/// Délka v metrech do názvu: "50", "12,5".
pub fn fmt_len_m(m: f64) -> String {
    if (m - m.round()).abs() < 0.05 {
        format!("{:.0}", m)
    } else {
        format!("{:.1}", m).replace('.', ",")
    }
}

/// Vrátí `base`, pokud je volné, jinak `base #2`, `base #3`, …
pub fn unique_name(base: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(base) {
        return base.to_string();
    }
    (2..)
        .map(|n| format!("{base} #{n}"))
        .find(|c| !taken(c))
        .expect("nekonečný iterátor")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn len_format() {
        assert_eq!(fmt_len_m(50.0), "50");
        assert_eq!(fmt_len_m(12.5), "12,5");
    }

    #[test]
    fn unique_adds_suffix() {
        let used = ["K", "K #2"];
        assert_eq!(unique_name("A", |n| used.contains(&n)), "A");
        assert_eq!(unique_name("K", |n| used.contains(&n)), "K #3");
    }

    #[test]
    fn tool_keys_are_distinct() {
        for (i, a) in Tool::ALL.iter().enumerate() {
            for b in &Tool::ALL[i + 1..] {
                assert_ne!(a.key(), b.key());
            }
        }
    }
}
