//! `ems [--sym|--sc] <síť.ron>` — spočítá síť a vypíše tabulky.
//! Výchozí = fázový load flow (abc + N). `--sym` = symetrický NR. `--sc` = zkraty ČSN EN 60909-0.

use anyhow::Context;
use ems_model::Network;
use ems_solver::{
    phase::PhaseOptions, solve_load_flow, solve_phase_checked, solve_short_circuit, LfOptions,
    ScOptions,
};

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let sym = args.iter().any(|a| a == "--sym");
    let sc = args.iter().any(|a| a == "--sc");
    let path = args
        .iter()
        .find(|a| !a.starts_with("--"))
        .cloned()
        .unwrap_or_else(|| "examples/ukazka.ron".into());
    let text = std::fs::read_to_string(&path).with_context(|| format!("nejde číst {path}"))?;
    let net = Network::from_ron(&text)?;
    if sc {
        print_sc(&net)
    } else if sym {
        print_sym(&net)
    } else {
        print_phase(&net)
    }
}

/// NN v V, ostatní v kV.
fn fmt_u(volts: f64, nom_kv: f64) -> String {
    if nom_kv < 1.0 {
        format!("{volts:.1} V")
    } else {
        format!("{:.3} kV", volts / 1e3)
    }
}

fn print_phase(net: &Network) -> anyhow::Result<()> {
    let rep = solve_phase_checked(net, PhaseOptions::default())?;
    for w in &rep.warnings {
        println!("POZOR: {w}");
    }
    if !rep.warnings.is_empty() {
        println!();
    }
    let r = rep.result;
    println!(
        "Síť: {}   (fázový výpočet abc+N, {} iterací)\n",
        net.name, r.iterations
    );
    println!(
        "{:<22} {:>11} {:>11} {:>11} {:>9} {:>17} {:>7}",
        "Uzel", "U L1-N", "U L2-N", "U L3-N", "U N-PE", "ΔU L1/L2/L3 [%]", "nesym."
    );
    for (b, res) in net.buses.iter().zip(&r.buses) {
        let un = if res.has_neutral {
            fmt_u(res.u_n_v, b.v_nom_kv)
        } else {
            "-".into()
        };
        println!(
            "{:<22} {:>11} {:>11} {:>11} {:>9} {:>5.2}/{:>5.2}/{:>5.2} {:>6.2}%",
            b.name,
            fmt_u(res.u_ln_v[0], b.v_nom_kv),
            fmt_u(res.u_ln_v[1], b.v_nom_kv),
            fmt_u(res.u_ln_v[2], b.v_nom_kv),
            un,
            res.drop_pct[0],
            res.drop_pct[1],
            res.drop_pct[2],
            res.vuf_pct
        );
    }

    println!(
        "\n{:<22} {:>9} {:>8} {:>8} {:>8} {:>8} {:>9} {:>7}",
        "Větev", "P [MW]", "I L1", "I L2", "I L3", "I N", "ztr. kW", "zat. %"
    );
    for (b, res) in net.branches.iter().zip(&r.branches) {
        // U trafa ukazujeme proudy na straně NN (konec), jinak začátek.
        let i = if matches!(b.kind, ems_model::BranchKind::Transformer(_)) {
            &res.i_to_a
        } else {
            &res.i_from_a
        };
        let inn = res
            .i_n_a
            .map(|x| format!("{x:.1}"))
            .unwrap_or_else(|| "-".into());
        let ipe = res
            .i_pe_a
            .map(|x| format!("{x:.1}"))
            .unwrap_or_else(|| "-".into());
        let load = res
            .loading_pct
            .map(|x| format!("{x:.1}"))
            .unwrap_or_else(|| "-".into());
        println!(
            "{:<22} {:>9.4} {:>8.1} {:>8.1} {:>8.1} {:>8} {:>8} {:>9.2} {:>7}",
            b.name,
            res.p_from_mw,
            i[0],
            i[1],
            i[2],
            inn,
            ipe,
            res.loss_mw * 1e3,
            load
        );
    }
    println!(
        "\nZe soustavy: P = {:.3} MW, Q = {:.3} Mvar, ztráty celkem = {:.3} MW",
        r.slack_p_mw, r.slack_q_mvar, r.total_loss_mw
    );
    Ok(())
}

fn print_sym(net: &Network) -> anyhow::Result<()> {
    let r = solve_load_flow(net, LfOptions::default())?;
    println!(
        "Síť: {}   (symetrický NR, {} iterací)\n",
        net.name, r.iterations
    );
    println!(
        "{:<24} {:>9} {:>9} {:>8} {:>8}",
        "Uzel", "U [kV]", "U [p.u.]", "úhel°", "ΔU [%]"
    );
    for (b, res) in net.buses.iter().zip(&r.buses) {
        println!(
            "{:<24} {:>9.3} {:>9.4} {:>8.2} {:>8.2}",
            b.name, res.v_kv, res.v_pu, res.angle_deg, res.drop_pct
        );
    }
    println!(
        "\n{:<24} {:>10} {:>10} {:>10} {:>10} {:>8}",
        "Větev", "P [MW]", "Q [Mvar]", "I [A]", "ztr. [kW]", "zat. %"
    );
    for (b, res) in net.branches.iter().zip(&r.branches) {
        let load = res
            .loading_pct
            .map(|x| format!("{x:.1}"))
            .unwrap_or_else(|| "-".into());
        println!(
            "{:<24} {:>10.4} {:>10.4} {:>10.1} {:>10.2} {:>8}",
            b.name,
            res.p_from_mw,
            res.q_from_mvar,
            res.i_from_a.max(res.i_to_a),
            res.loss_mw * 1e3,
            load
        );
    }
    println!(
        "\nZe soustavy: P = {:.3} MW, Q = {:.3} Mvar, ztráty celkem = {:.3} MW",
        r.slack_p_mw, r.slack_q_mvar, r.total_loss_mw
    );
    Ok(())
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

fn print_sc(net: &Network) -> anyhow::Result<()> {
    let r = solve_short_circuit(net, ScOptions::default())?;
    println!(
        "Síť: {}   (zkraty ČSN EN 60909-0, Ik min při 80 °C)\n",
        net.name
    );
    println!(
        "{:<22} {:<6} {:>10} {:>10} {:>10} {:>10} {:>10} {:>10} {:>5} {:>9}",
        "Uzel", "Síť", "Ik3 max", "ip", "Ik3 min", "Ik2 min", "Ik1 max", "Ik1 min", "K1", "Zs"
    );
    for (b, res) in net.buses.iter().zip(&r.buses) {
        let zs = res
            .zs_ohm
            .map(|z| format!("{z:.3} Ω"))
            .unwrap_or_else(|| "-".into());
        println!(
            "{:<22} {:<6} {:>10} {:>10} {:>10} {:>10} {:>10} {:>10} {:>5} {:>9}",
            b.name,
            res.earthing.map(|e| e.label()).unwrap_or("-"),
            fmt_ka(res.ik3_max_ka),
            fmt_ka(res.ip_ka),
            fmt_ka(res.ik3_min_ka),
            fmt_ka(res.ik2_min_ka),
            fmt_ka(res.ik1_max_ka),
            fmt_ka(res.ik1_min_ka),
            res.k1_kind,
            zs
        );
    }
    if !r.checks.is_empty() {
        println!("\nKontrola ochran (ČSN 33 2000-4-41, -4-43):");
        for c in &r.checks {
            let br = &net.branches[c.branch];
            let p = br.protection.unwrap();
            let mark = |ok: bool| if ok { "OK " } else { "CHYBA" };
            let label = match p.rcd_ma {
                Some(ma) => format!("{}+RCD {ma:.0} mA", p.label()),
                None => p.label(),
            };
            println!(
                "  {:<22} {:<16} Ia = {:>5.0} A (do {} s), Ik1min na konci = {:>6.0} A → odpojení {}  | Icn {:>4.1} kA {}  | I2 ≤ 1,45·Iz {}",
                br.name,
                label,
                c.ia_a,
                c.t_req_s.to_string().replace('.', ","),
                c.ik1_min_a,
                mark(c.disconnects),
                p.icn_ka,
                mark(c.icn_ok),
                c.in_le_iz.map(mark).unwrap_or("-")
            );
            if !c.note.is_empty() {
                println!("      ↳ {}", c.note);
            }
        }
    }
    Ok(())
}
