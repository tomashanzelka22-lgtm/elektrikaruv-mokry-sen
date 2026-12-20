# Elektrikářův mokrý sen

*English:* Open-source electrical grid editor and simulator in Rust: three-phase load flow (L1/L2/L3/N/PE), IEC 60909 short-circuits and protection checks for TN/TT/IT systems. Status: prototype. Licensed under MIT. The docs below are in Czech.

Editor a simulace elektrických sítí v Rustu. Od zásuvky v dílně po vedení 400 kV na stovky km.

Stav: **prototyp**.

## Spuštění

```bash
cargo run -p ems-app              # desktop editor (egui)
cargo run -p ems-cli              # fázový výpočet v terminálu
cargo run -p ems-cli -- moje.ron  # vlastní síť
cargo run -p ems-cli -- --sym     # symetrický NR (sousledná složka)
cargo run -p ems-cli -- --sc      # zkraty ČSN EN 60909-0 + kontrola jističů
cargo test --workspace
```

## Struktura

| crate | co dělá |
|---|---|
| `ems-model` | síť (uzly, vedení, trafa, zátěže), RON formát, přesný π článek vedení, `edit` (editační operace + kontrola sítě), `library` (typické kabely, vedení, trafa) |
| `ems-solver` | `loadflow`: symetrický NR · `phase`: fázový load flow abc + N · `shortcircuit`: zkraty IEC 60909 |
| `ems-cli` | výpis výsledků v terminálu |
| `ems-app` | editor: kreslení sítě, knihovna prvků, undo/redo, zoom, zátěže 1f/2f/3f, uzemnění, jističe, výsledky LF i zkratů |

## Co umí teď

- **Editor** (`cargo run -p ems-app`):
  - Nástroje: Výběr (V), Přípojnice (P), Vedení/kabel (K), Trafo (T), Zátěž (Z), Mazat (X / Delete).
  - Kabel a trafo se kreslí tahem z přípojnice na přípojnici; typ z knihovny (hledání, filtr NN/VN/VVN/ZVN).
  - Kontrola napětí při spojení (trafo se samo otočí VN↔NN), přichycení k mřížce, zoom kolečkem, posun pravým tlačítkem.
  - Undo/redo (Ctrl+Z, Ctrl+Shift+Z / Ctrl+Y), „Nový“, panel „Kontrola sítě“ (ostrovy bez napájení, NN bez uzemnění, nesedící napětí).
  - Značky podle ČSN EN 60617 (trafo s vinutím Y/D, kabel/venkovní vedení se značkami vodičů, jistič, pojistka, RCD, uzemnění, rozdělení PEN, zátěž, zdroj) + legenda.
  - Přepínač **Jednopólové / Vícepólové** schéma: L1, L2, L3, N, PE zvlášť v barvách ČSN EN 60445, zátěž na konkrétní fázi (dvojklik přepne fázi).
  - **Typy sítí** TN-C, TN-S, TN-C-S, TT, IT: nastavení jedním tlačítkem na celou NN síť, automatické rozpoznání, kontroly ochran podle soustavy (TT: RA·IΔn ≤ 50 V, IT: 1. porucha + hlídač izolace), proudový chránič RCD.
  - Knihovna obsahuje **typické** hodnoty — ověřit v katalogu výrobce a podle ČSN 33 2000-5-52.

- **Fázový load flow abc + N + PE** (výchozí). Každá přípojnice = 5 uzlů (L1, L2, L3, N, PE), zem = 0 V.
  - Vedení bez N: přesný π článek pro sousled. i netočivou složku → abc. Platí pro 50 m i 1000 km.
  - Kabel s N a/nebo PE: diagonální model, netočivá smyčka = zL + 3·zN (jako v ČSN).
  - TN-C / TN-S: `bond_n_pe` = rozdělení PEN v uzlu, uzemnění jde na PE (je-li použit), jinak na N.
  - Trafo podle skupiny spojení: Dyn11, Dyn1, YNyn0, YNd11 (včetně posunu ±30°).
  - Zátěže: 3f Y/D, 1f L–N, 2f L–L. Uzemnění N v uzlu (`earth_ohm`).
  - Výsledky: U L–N po fázích, posun N, nesymetrie U2/U1 (mez 2 %), proudy L1/L2/L3/N.
  - Řešení: proudová injekce, pevný bod (jako OpenDSS).
- **Zkraty ČSN EN 60909-0** ve fázovém modelu (ekvivalentní zdroj c·Un/√3 v místě zkratu).
  - Ik3 max/min, Ik2 min, Ik1 max/min, nárazový proud ip (κ z R/X), napájecí síť přes S''k a R/X.
  - Ik max: cmax, KT trafa, 20 °C. Ik min: cmin, R vodičů při 80 °C.
  - K1 = L–PE (TN-S), L–PEN (TN-C), L–E ve VN/VVN (izolovaná síť dá kapacitní proud).
  - Impedance smyčky Zs (c = 1, 20 °C).
  - Ochrany na větvích: jističe B/C/D a pojistky gG.
    Samočinné odpojení Ik1min ≥ Ia do 0,4 s (In ≤ 32 A) nebo 5 s (ČSN 33 2000-4-41),
    Icn ≥ Ik max, přetížení I2 ≤ 1,45·Iz (ČSN 33 2000-4-43).
    Ia pojistek gG je **orientační tabulka** (`GG_TABLE`), před reálným použitím ověřit u výrobce.
- Symetrický load flow (Newton-Raphson) pro rychlé VVN studie a kontrolu.
- Testy: Ferranti proti analytice, shoda abc ↔ symetrický NR, 1f zátěž (I_N = I_L), posun Dyn11/Dyn1,
  Ik3 za trafem s KT, Ik3 = S''k/(√3·Un), Ik2 = √3/2·Ik3, smyčka L–N proti ručnímu výpočtu, kontrola jističe.

PV uzly drží sousledné napětí (bez Q limitů). Odbočky trafa (bez regulace pod zatížením) platí v obou
load flow; zkraty podle IEC 60909 počítají se jmenovitým převodem.

Omezení fázového výpočtu: hvězda zátěže v uzlu bez N se počítá jako trojúhelník (izolovaná soustava).

## Plán

1. Selektivita jističů a pojistek, skutečné časově-proudové charakteristiky výrobců, chrániče RCD
2. Příspěvek motorů a zdrojů ke zkratu
3. Knihovna prvků (kabely, jističe, trafa) + kontroly ČSN 33 2000
4. Editor: podlisty (rozvaděče), mapa tras, úprava PE v editoru, kopírování prvků
5. Q limity zdrojů, řídké matice (`faer`) pro velké sítě
6. Časové řady, reporty PDF
