//! Con el `eco` instalado, entre dos computadoras de mentira que solo escuchan en esta. Sin él
//! instalado, las que lo necesitan no hacen nada.

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::Command;

use super::fake::{Fake, until};
use super::*;

fn only(of: &Fake) -> Computer {
    let look = of.eco.look().unwrap();
    assert!(look.on);
    assert_eq!(look.computers.len(), 1, "{look:?}");
    look.computers.into_iter().next().unwrap()
}

#[test]
fn se_vinculan_piden_se_les_da_y_se_les_saca() {
    let (Some(a), Some(b)) = (Fake::new("a"), Fake::new("b")) else {
        return;
    };
    assert_eq!(a.eco.look().unwrap().computers, []);
    a.pair(&b);
    assert_eq!(a.eco.asks(), Some(vec![]));
    // Cada una ve a la otra una sola vez, en los dos sentidos, y sin permisos todavía.
    let (from_a, from_b) = (only(&a), only(&b));
    assert_eq!(from_b.alias.as_deref(), Some("studio"));
    assert!(from_a.alias.is_some());
    assert_eq!(
        (&from_a.here, &from_b.here),
        (&Some(Rights::default()), &Some(Rights::default()))
    );
    assert!(b.eco.reach("studio").unwrap().rights.is_empty());

    // Se arrepiente antes de que contesten: el pedido desaparece.
    let asking = b.eco.ask_full("studio").unwrap();
    assert_eq!(a.ask().what, Want::Full);
    drop(asking);
    until(|| a.eco.asks()?.is_empty().then_some(()));

    let mut asking = b.eco.ask_full("studio").unwrap();
    a.eco.answer(&a.ask(), Answer::No).unwrap();
    assert!(until(|| asking.done()).is_err());

    let mut asking = b.eco.ask_full("studio").unwrap();
    a.eco.answer(&a.ask(), Answer::Always).unwrap();
    until(|| asking.done()).unwrap();
    assert!(only(&a).here.unwrap().full);
    let there = b.eco.reach("studio").unwrap();
    assert!(there.rights.full && there.rights.watch, "{there:?}");
    assert!(there.address.ends_with(&a.port.to_string()), "{there:?}");

    a.eco.allow(&only(&a), false).unwrap();
    assert!(only(&a).here.unwrap().is_empty());
    until(|| b.eco.reach("studio").ok().filter(|t| t.rights.is_empty()));
    // Y al revés, sin que lo pida.
    b.eco.allow(&only(&b), true).unwrap();
    let alias = from_a.alias.unwrap();
    until(|| a.eco.reach(&alias).ok().filter(|t| t.rights.full));

    b.eco.forget(&only(&b)).unwrap();
    assert_eq!(b.eco.look().unwrap().computers, []);
    until(|| a.eco.reach(&alias).err());
}

#[test]
fn un_codigo_cancelado_no_sirve_y_uno_nuevo_reemplaza_al_anterior() {
    let (Some(a), Some(b)) = (Fake::new("a"), Fake::new("b")) else {
        return;
    };
    let joining = b.eco.clone().inviting_at(a.port);
    let old = a.eco.invite().unwrap();
    let new = a.eco.invite().unwrap();
    assert_ne!(old, new);
    assert!(joining.join(&old, "studio").unwrap().wait().is_err());
    // Cancelar el que ya se reemplazó no toca al que vale.
    a.eco.cancel_invite(&old);
    assert_eq!(
        field(&a.eco.tell("status").unwrap(), "invite").as_ref(),
        Some(&new)
    );
    a.eco.cancel_invite(&new);
    assert!(joining.join(&new, "studio").unwrap().wait().is_err());
    assert_eq!(a.eco.asks(), Some(vec![]));
}

/// Un T3 de mentira: contesta su puerto a quien se conecte.
fn t3(home: &Path) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let dir = home.join(".t3/userdata");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("server-runtime.json"),
        format!("{{\"port\":{port}}}"),
    )
    .unwrap();
    std::thread::spawn(move || {
        for to in listener.incoming() {
            let _ = to.unwrap().write_all(port.to_string().as_bytes());
        }
    });
    port
}

fn says(url: &str) -> Option<String> {
    let mut to = TcpStream::connect(url.strip_prefix("http://")?).ok()?;
    to.set_read_timeout(Some(Duration::from_secs(1))).ok()?;
    let mut text = String::new();
    to.read_to_string(&mut text).ok()?;
    Some(text).filter(|t| !t.is_empty())
}

#[test]
fn el_tunel_llega_se_recompone_y_no_queda_abierto() {
    let (Some(a), Some(b)) = (Fake::new("a"), Fake::new("b")) else {
        return;
    };
    a.pair(&b);
    let why = b.eco.t3("studio").unwrap_err();
    assert!(why.contains("full access"), "{why}");
    a.eco.allow(&only(&a), true).unwrap();
    let why = until(|| b.eco.t3("studio").err().filter(|w| !w.contains("access")));
    assert_eq!(why, "T3 Code is not open there.");

    let first = t3(&a.home);
    let bin = a.home.join(".t3/bin");
    fs::create_dir_all(&bin).unwrap();
    fs::write(
        bin.join("t3"),
        "#!/bin/sh\necho '{\"credential\": \"ABC\"}'\n",
    )
    .unwrap();
    Command::new("chmod")
        .arg("+x")
        .arg(bin.join("t3"))
        .status()
        .unwrap();
    let found = b.eco.t3("studio").unwrap();
    assert_eq!((found.port, &*found.code), (first, "ABC"));
    assert!(!format!("{found:?}").contains("ABC"));
    let near = crate::t3_here(Some(&a.home)).unwrap();
    assert_eq!((near.port, &*near.code), (first, "ABC"));
    let why = crate::t3_here(Some(&b.home)).unwrap_err();
    assert_eq!(why, "T3 Code is not open on this computer.");

    let key = only(&b).key.unwrap();
    let tunnel = Tunnel::open(&b.eco, &key).unwrap();
    let url = tunnel.url();
    assert_eq!(until(|| says(&url)), first.to_string());
    // Allá T3 se abrió de nuevo en otro puerto.
    let second = t3(&a.home);
    tunnel.give_up_waiting();
    assert_eq!(
        until(|| says(&url).filter(|p| *p != first.to_string())),
        second.to_string()
    );
    drop(tunnel);
    until(|| TcpStream::connect(url.strip_prefix("http://").unwrap()).err());
}

#[test]
fn lo_que_contesta_eco() {
    let keys = HashMap::from([
        // La misma, con otro nombre y una sola carpeta.
        ("old".to_owned(), "K1".to_owned()),
        ("linux".into(), "K1".into()),
        ("pc-1".into(), "K2".into()),
    ]);
    let hosts = "old\t10.0.0.2:8443\t/old\tweb\nlinux\t10.0.0.2:8443\t/k\t\npc-1\t10.0.0.3:8443\t/k\t\nmanual\t10.0.0.4:8443\t/k\t\n";
    let known = "K1\tLinux box\t1\t0\tactive\nK2\tStudio\t1\t0\tactive\nK3\t\t1\t0\tactive\nK4\tOld\t1\t0\trevoked\n";
    let access = "peer\tK1\ttrusted\npeer\tK2\tview\ngrant\tK2\tweb\trwx\t0\npeer\tK4\ttrusted\n\
                  agents\tK2\tpc-1\t/k\tcodex,claude\t\t0\tusage\n";
    let all = read::computers(hosts, &keys, access, known, &[]);
    let names: Vec<_> = all
        .iter()
        .map(|c| (&*c.name, c.alias.is_some(), c.here.is_some()))
        .collect();
    let want = [
        ("linux", true, true),
        ("Studio", true, true),
        ("manual", true, false),
        ("Computer K3", false, true),
    ];
    assert_eq!(names, want);
    assert_eq!(all[0].address.as_deref(), Some("10.0.0.2"));
    assert!(all[0].here.as_ref().unwrap().full);
    let studio = all[1].here.as_ref().unwrap();
    let web = Folder {
        name: "web".into(),
        write: true,
        run: true,
    };
    assert!(!studio.full && studio.watch && studio.folders == [web]);
    assert_eq!(studio.agents, ["codex", "claude"]);

    let asks = read::asks(
        "pending\t1234-5678\tK\tboth:8443:linux\t10.0.0.2:1\tT1\nrequest\tT2\tK\tlinux\t--pc\trwxtg\t0\t\n\
         request\tT3\tK\t\tweb\tr\t3600\t/srv/web\nagents-request\tT4\tK\tlinux\tweb\nnone\n",
    );
    let what: Vec<_> = asks.iter().map(|a| (&*a.name, &a.what)).collect();
    let web = Want::Folder(Folder {
        name: "web".into(),
        write: false,
        run: false,
    });
    let pair = Want::Pair {
        digits: "1234-5678".into(),
        both: true,
    };
    let agents = Want::Agents {
        folder: "web".into(),
    };
    assert_eq!(
        what,
        [
            ("linux", &pair),
            ("linux", &Want::Full),
            ("A computer", &web),
            ("linux", &agents)
        ]
    );
}

#[test]
fn lo_que_se_permite_una_vez_se_ve_y_se_corta() {
    let (Some(a), Some(b)) = (Fake::new("a"), Fake::new("b")) else {
        return;
    };
    a.pair(&b);
    let first = t3(&a.home);
    let mut asking = b.eco.ask_full("studio").unwrap();
    a.eco.answer(&a.ask(), Answer::Once).unwrap();
    until(|| asking.done()).unwrap();
    let here = until(|| only(&a).here.filter(|r| r.full));
    assert!(here.once);
    let tunnel = Tunnel::open(&b.eco, &only(&b).key.unwrap()).unwrap();
    let url = tunnel.url();
    assert_eq!(until(|| says(&url)), first.to_string());
    a.eco.allow(&only(&a), false).unwrap();
    assert!(until(|| only(&a).here.filter(|r| !r.full)).is_empty());
    until(|| says(&url).is_none().then_some(()));
    assert!(b.eco.reach("studio").unwrap().rights.is_empty());
}

#[test]
fn sacar_el_permiso_saca_tambien_los_agentes() {
    let (Some(a), Some(b)) = (Fake::new("a"), Fake::new("b")) else {
        return;
    };
    a.pair(&b);
    // La foto es de antes de que los agentes se permitieran en Eco.
    let old = only(&a);
    let alias = old.alias.clone().unwrap();
    a.eco
        .run(&["--host", &alias, "agents", "allow", "codex"], LOCAL)
        .unwrap();
    assert_eq!(only(&a).here.unwrap().agents, ["codex"]);
    a.eco.allow(&old, false).unwrap();
    assert!(only(&a).here.unwrap().is_empty());
    // Sin nombre, Eco no puede: se dice, y olvidarla sí lo corta.
    a.eco
        .run(&["--host", &alias, "agents", "allow", "codex"], LOCAL)
        .unwrap();
    a.eco.run(&["host", "remove", &alias], LOCAL).unwrap();
    let left = only(&a);
    assert!(left.alias.is_none());
    assert!(a.eco.allow(&left, false).unwrap_err().contains("Remove"));
    a.eco.forget(&left).unwrap();
    assert_eq!(a.eco.look().unwrap().computers, []);
    until(|| b.eco.reach("studio").err());
}

#[test]
fn el_tunel_vuelve_cuando_vuelve_el_eco_de_la_otra() {
    let (Some(mut a), Some(b)) = (Fake::new("a"), Fake::new("b")) else {
        return;
    };
    a.pair(&b);
    a.eco.allow(&only(&a), true).unwrap();
    let port = t3(&a.home).to_string();
    let tunnel = Tunnel::open(&b.eco, &only(&b).key.unwrap()).unwrap();
    let url = tunnel.url();
    assert_eq!(until(|| says(&url)), port);
    a.stop();
    a.start();
    tunnel.give_up_waiting();
    assert_eq!(until(|| says(&url)), port);
}

#[test]
fn que_es_un_codigo() {
    for yes in ["LABC-DEFG", " wabcdefg\n", "L234-5678"] {
        assert!(is_code(yes), "{yes}");
    }
    for no in [
        "",
        "LABC",
        "XABC-DEFG",
        "LABC_DEFG",
        "http://p",
        "LABCDEFGHJKM",
        "ñABCDEF",
    ] {
        assert!(!is_code(no), "{no}");
    }
}
