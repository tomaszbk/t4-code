use super::*;
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("t4-update-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn at(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    /// Una app de mentira, firmada como las de verdad.
    fn app(&self, folder: &str, version: &str, id: &str) -> PathBuf {
        let app = self.at(folder).join(APP);
        fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        let exe = app.join("Contents/MacOS/t4");
        fs::write(&exe, format!("#!/bin/sh\necho {version}\n")).unwrap();
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).unwrap();
        let plist = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>CFBundleIdentifier</key><string>{id}</string>
<key>CFBundleExecutable</key><string>t4</string>
<key>CFBundleShortVersionString</key><string>{version}</string></dict></plist>"#
        );
        fs::write(app.join("Contents/Info.plist"), plist).unwrap();
        let args = ["--force", "--sign", "-"].map(Path::new);
        run("codesign", &[&args[..], &[&app]].concat()).unwrap();
        app
    }

    fn publish(&self, version: &str) -> Feed {
        let app = self.app(&format!("built-{version}"), version, "local.t4");
        let key = signing_key(&self.at("key")).unwrap();
        publish(
            &app,
            None,
            &self.at("feed"),
            &key,
            vec!["Algo nuevo".into()],
        )
        .unwrap();
        Feed::new(self.at("feed").to_str().unwrap(), &public_key(&key)).unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn v(s: &str) -> Version {
    s.parse().unwrap()
}

#[test]
fn versions_compare_by_number() {
    assert!(v("0.1.9") < v("0.1.10") && v("0.9.0") < v("1.0.0"));
    assert_eq!(v("0.1.142").to_string(), "0.1.142");
    for bad in ["", "1", "1.2", "1.2.3.4", "1.2.x", "1.2.-3"] {
        assert!(bad.parse::<Version>().is_err(), "{bad}");
    }
}

#[test]
fn an_update_goes_in_and_can_be_undone() {
    let f = Folder::new();
    let feed = f.publish("0.1.2");
    let app = f.app("installed", "0.1.1", "local.t4");
    let kept = f.at("data/previous/T4.app");
    let release = feed.latest().unwrap();
    assert_eq!(
        (release.version, &release.notes[..]),
        (v("0.1.2"), &["Algo nuevo".to_owned()][..])
    );
    let seen = Mutex::new(0.0);
    let new = feed
        .fetch(&release, &f.at("data/update"), &|p| {
            *seen.lock().unwrap() = p
        })
        .unwrap();
    assert_eq!(*seen.lock().unwrap(), 1.0);
    swap(&app, &new, &kept).unwrap();
    assert_eq!(
        (version_of(&app).unwrap(), version_of(&kept).unwrap()),
        (v("0.1.2"), v("0.1.1"))
    );
    // Para atrás, y otra vez para adelante: queda guardada la otra.
    swap(&app, &kept, &kept).unwrap();
    assert_eq!(
        (version_of(&app).unwrap(), version_of(&kept).unwrap()),
        (v("0.1.1"), v("0.1.2"))
    );
    swap(&app, &kept, &kept).unwrap();
    check(&app).unwrap();
    assert_eq!(version_of(&app).unwrap(), v("0.1.2"));
    for folder in ["installed", "data/previous"] {
        assert_eq!(
            fs::read_dir(f.at(folder)).unwrap().count(),
            1,
            "{folder}: quedaron restos"
        );
    }
}

#[test]
fn it_does_not_take_what_was_changed_or_signed_by_someone_else() {
    let f = Folder::new();
    let feed = f.publish("0.1.2");
    let (release, into) = (feed.latest().unwrap(), f.at("update"));
    let fetch = |r: &Release| feed.fetch(r, &into, &|_| {}).unwrap_err();

    // El archivo cambió, se cortó o le agregaron algo.
    let zip = f.at("feed/T4-mac.zip");
    let good = fs::read(&zip).unwrap();
    let mut changed = good.clone();
    changed[good.len() / 2] ^= 1;
    for bad in [
        changed,
        good[..good.len() - 1].to_vec(),
        [&good[..], b"x"].concat(),
    ] {
        fs::write(&zip, bad).unwrap();
        assert!(fetch(&release).contains("incomplete or was changed"));
    }
    fs::write(&zip, &good).unwrap();
    assert!(feed.fetch(&release, &into, &|_| {}).is_ok());

    // Dice ser otra versión, o no es T4.
    let other = Release {
        version: v("0.1.3"),
        ..release.clone()
    };
    assert!(fetch(&other).contains("not the version"));
    let strange = f.app("strange", "0.1.3", "com.example.otra");
    let key = signing_key(&f.at("key")).unwrap();
    assert!(
        publish(&strange, None, &f.at("feed"), &key, vec![])
            .unwrap_err()
            .contains("not T4")
    );

    // La lista la firmó otra llave, o la tocaron.
    let someone = signing_key(&f.at("other-key")).unwrap();
    let theirs = Feed::new(f.at("feed").to_str().unwrap(), &public_key(&someone)).unwrap();
    assert!(theirs.latest().unwrap_err().contains("not signed"));
    let latest = f.at("feed/latest.json");
    let text = fs::read_to_string(&latest).unwrap();
    fs::write(&latest, text.replace("0.1.2", "0.9.9")).unwrap();
    assert!(feed.latest().unwrap_err().contains("not signed"));
    fs::write(&latest, "{").unwrap();
    assert!(feed.latest().unwrap_err().contains("damaged"));
    fs::remove_file(&latest).unwrap();
    assert!(feed.latest().unwrap_err().contains("Could not open"));
}

#[test]
fn if_it_cannot_replace_the_app_the_app_stays() {
    let f = Folder::new();
    let (app, new) = (
        f.app("installed", "0.1.1", "local.t4"),
        f.app("new", "0.1.2", "local.t4"),
    );
    let kept = f.at("previous/T4.app");
    let only_read = |on: bool| {
        let mode = if on { 0o555 } else { 0o755 };
        fs::set_permissions(f.at("installed"), fs::Permissions::from_mode(mode)).unwrap();
    };
    only_read(true);
    let result = swap(&app, &new, &kept);
    only_read(false);
    assert!(result.is_err());
    check(&app).unwrap();
    assert_eq!(version_of(&app).unwrap(), v("0.1.1"));
    // Y una que se dañó después de bajarla no entra.
    fs::write(new.join("Contents/MacOS/t4"), "otra cosa").unwrap();
    assert!(swap(&app, &new, &kept).unwrap_err().contains("damaged"));
    assert_eq!(version_of(&app).unwrap(), v("0.1.1"));
    assert!(!kept.exists());
}

#[test]
fn with_no_room_on_the_disk_nothing_changes() {
    let f = Folder::new();
    let (image, disk) = (f.at("small.dmg"), f.at("disk"));
    let hdiutil = |args: &[&str]| {
        let out = Command::new("/usr/bin/hdiutil")
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    };
    let (at, on) = (image.to_str().unwrap(), disk.to_str().unwrap());
    hdiutil(&[
        "create", "-size", "16m", "-fs", "APFS", "-volname", "t4", at,
    ]);
    hdiutil(&["attach", "-nobrowse", "-mountpoint", on, at]);
    let result = std::panic::catch_unwind(|| {
        let here = f.app("here", "0.1.1", "local.t4");
        let there = f.app("disk", "0.1.1", "local.t4");
        let big = f.app("big", "0.1.2", "local.t4");
        let filler: Vec<u8> = (0..24_000_000u32)
            .map(|n| (n.wrapping_mul(0x9e37_79b1) >> 24) as u8)
            .collect();
        fs::create_dir_all(big.join("Contents/Resources")).unwrap();
        fs::write(big.join("Contents/Resources/filler"), filler).unwrap();
        let args = ["--force", "--sign", "-"].map(Path::new);
        run("codesign", &[&args[..], &[&big]].concat()).unwrap();

        // La nueva no entra donde está la app.
        let kept = f.at("previous/T4.app");
        assert!(swap(&there, &big, &kept).unwrap_err().contains("full"));
        check(&there).unwrap();
        assert_eq!(version_of(&there).unwrap(), v("0.1.1"));
        assert!(!kept.exists());
        assert!(!f.at("disk/.T4-new.app").exists());

        // La que está no entra donde se guarda la anterior.
        let kept = f.at("disk/previous/T4.app");
        assert!(swap(&big, &here, &kept).unwrap_err().contains("full"));
        check(&big).unwrap();
        assert_eq!(version_of(&big).unwrap(), v("0.1.2"));
        assert!(!kept.exists());
    });
    hdiutil(&["detach", "-force", on]);
    result.unwrap();
}

#[test]
fn what_an_interruption_left_does_not_get_in_the_way() {
    let f = Folder::new();
    let app = f.app("installed", "0.1.1", "local.t4");
    let new = f.app("new", "0.1.2", "local.t4");
    let kept = f.at("data/previous/T4.app");
    fs::create_dir_all(f.at("installed/.T4-new.app/Contents")).unwrap();
    fs::create_dir_all(f.at("data/previous/T4.new/Contents")).unwrap();
    swap(&app, &new, &kept).unwrap();
    assert_eq!(version_of(&kept).unwrap(), v("0.1.1"));
    assert_eq!(fs::read_dir(f.at("installed")).unwrap().count(), 1);

    // La misma otra vez, desde otra ventana que seguía abierta: no se pierde la anterior.
    swap(&app, &new, &kept).unwrap();
    assert_eq!(
        (version_of(&app).unwrap(), version_of(&kept).unwrap()),
        (v("0.1.2"), v("0.1.1"))
    );

    // Si el sistema no deja borrar la guardada, igual se cambian.
    let locked = kept.join("Contents/MacOS/t4");
    let flag =
        |how: &str, path: &Path| run("chflags", &["-R".as_ref(), how.as_ref(), path]).unwrap();
    flag("uchg", &locked);
    let result = swap(&app, &kept, &kept);
    let now = (version_of(&app).unwrap(), version_of(&kept).unwrap());
    flag("nouchg", &f.0);
    result.unwrap();
    assert_eq!(now, (v("0.1.1"), v("0.1.2")));

    // Y mientras otra la está cambiando, espera su turno.
    let other = fs::File::create(f.at("data/previous.lock")).unwrap();
    other.lock().unwrap();
    assert!(swap(&app, &kept, &kept).unwrap_err().contains("Another"));
    // Soltar no es lo mismo que cerrar: un proceso que nace justo ahora hereda el archivo abierto.
    other.unlock().unwrap();
    swap(&app, &kept, &kept).unwrap();
}

#[test]
fn a_cut_between_the_two_steps_keeps_the_previous_one() {
    let f = Folder::new();
    let app = f.app("installed", "0.1.1", "local.t4");
    let new = f.app("new", "0.1.2", "local.t4");
    // Se guardó la que estaba y se cortó antes de poner la nueva.
    let cut = || {
        let kept = f.app("previous", "0.1.1", "local.t4");
        let old = f.app("older", "0.1.0", "local.t4");
        let _ = fs::remove_dir_all(kept.with_extension("new"));
        fs::rename(old, kept.with_extension("new")).unwrap();
        kept
    };
    let kept = cut();
    recover(&app, &kept);
    assert_eq!(version_of(&kept).unwrap(), v("0.1.0"));
    // Seguir sin haberla recuperado deja la que corresponde.
    let kept = cut();
    swap(&app, &new, &kept).unwrap();
    assert_eq!(
        (version_of(&app).unwrap(), version_of(&kept).unwrap()),
        (v("0.1.2"), v("0.1.1"))
    );
    assert!(!kept.with_extension("new").exists());
    // Un resto a medio copiar no reemplaza a nada.
    fs::create_dir_all(kept.with_extension("new").join("Contents")).unwrap();
    recover(&app, &kept);
    assert_eq!(version_of(&kept).unwrap(), v("0.1.1"));
}

#[test]
fn a_download_that_changes_while_it_is_copied_does_not_go_in() {
    let f = Folder::new();
    let app = f.app("installed", "0.1.1", "local.t4");
    let new = f.app("new", "0.1.2", "local.t4");
    let kept = f.at("data/previous/T4.app");
    let exe = new.join("Contents/MacOS/t4");
    let good = fs::read(&exe).unwrap();
    let stop = AtomicU32::new(0);
    std::thread::scope(|s| {
        s.spawn(|| {
            // Otra T4 que baja encima, una y otra vez.
            while stop.load(Ordering::Relaxed) == 0 {
                let _ = fs::remove_file(&exe);
                std::thread::sleep(Duration::from_millis(7));
                fs::write(&exe, &good).unwrap();
                fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).unwrap();
                std::thread::sleep(Duration::from_millis(40));
            }
        });
        for _ in 0..12 {
            let _ = swap(&app, &new, &kept);
            assert!(is_whole(&app));
            assert!(!kept.exists() || is_whole(&kept));
        }
        stop.store(1, Ordering::Relaxed);
    });
}

#[test]
fn through_a_link_it_changes_the_app_and_keeps_the_link() {
    let f = Folder::new();
    let app = f.app("installed", "0.1.1", "local.t4");
    let new = f.app("new", "0.1.2", "local.t4");
    let link = f.at("T4.app");
    std::os::unix::fs::symlink(&app, &link).unwrap();
    swap(&link, &new, &f.at("previous/T4.app")).unwrap();
    assert!(link.is_symlink());
    assert_eq!(version_of(&app).unwrap(), v("0.1.2"));
}

#[test]
fn the_key_is_private_and_stays_the_same() {
    let f = Folder::new();
    let path = f.at("key");
    let first = public_key(&signing_key(&path).unwrap());
    assert_eq!(first, public_key(&signing_key(&path).unwrap()));
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert!(Feed::new("/x", "no").is_err() && Feed::new("/x", &first[2..]).is_err());
}

#[test]
fn on_android_it_leaves_the_installer() {
    let f = Folder::new();
    let mut feed = f.publish("0.1.2");
    feed.android = true;
    assert!(feed.latest().unwrap_err().contains("not out for Android"));
    fs::write(f.at("new.apk"), "un instalador").unwrap();
    let key = signing_key(&f.at("key")).unwrap();
    let app = f.app("built", "0.1.3", "local.t4");
    publish(&app, Some(&f.at("new.apk")), &f.at("feed"), &key, vec![]).unwrap();
    let release = feed.latest().unwrap();
    let apk = feed.fetch(&release, &f.at("update"), &|_| {}).unwrap();
    assert_eq!(fs::read(apk).unwrap(), b"un instalador");
    fs::write(f.at("feed").join(ANDROID), "otro instalado").unwrap();
    assert!(feed.fetch(&release, &f.at("update"), &|_| {}).is_err());
}

#[test]
fn it_also_comes_over_http() {
    let f = Folder::new();
    f.publish("0.1.2");
    let key = public_key(&signing_key(&f.at("key")).unwrap());
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/t4/", server.local_addr().unwrap());
    let folder = f.at("feed");
    std::thread::spawn(move || {
        for stream in server.incoming() {
            let mut stream = stream.unwrap();
            let mut ask = [0; 4096];
            let n = stream.read(&mut ask).unwrap();
            let ask = String::from_utf8_lossy(&ask[..n]).into_owned();
            let path = ask.split(' ').nth(1).unwrap().trim_start_matches("/t4/");
            let (code, body) = match fs::read(folder.join(path)) {
                Ok(b) => ("200 OK", b),
                Err(_) => ("404 Not Found", Vec::new()),
            };
            let head = format!(
                "HTTP/1.1 {code}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            stream
                .write_all(&[head.as_bytes(), &body].concat())
                .unwrap();
        }
    });
    let feed = Feed::new(&base, &key).unwrap();
    let release = feed.latest().unwrap();
    assert!(feed.fetch(&release, &f.at("update"), &|_| {}).is_ok());
    let nowhere = Feed::new(&format!("{base}nada"), &key).unwrap();
    assert!(nowhere.latest().unwrap_err().contains("Could not reach"));
}

#[test]
fn it_opens_the_app_once_the_old_one_is_gone() {
    let f = Folder::new();
    // `open` no se puede probar sin abrir algo: una app que solo deja una marca y termina.
    let app = f.at("Marca.app");
    fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
    let exe = app.join("Contents/MacOS/marca");
    fs::write(&exe, "#!/bin/sh\necho \"$T4_MARCA\" > \"$T4_MARCA\"\n").unwrap();
    fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(
        app.join("Contents/Info.plist"),
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>CFBundleIdentifier</key><string>local.t4.marca</string>
<key>CFBundleExecutable</key><string>marca</string><key>LSUIElement</key><true/></dict></plist>"#,
    )
    .unwrap();
    let mark = f.at("mark");
    let mut old = Command::new("/bin/sleep").arg("60").spawn().unwrap();
    open_after(
        old.id(),
        &app,
        &[("T4_MARCA", mark.to_str().unwrap().to_owned())],
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert!(!mark.exists(), "abrió antes de tiempo");
    old.kill().unwrap();
    old.wait().unwrap();
    let there = (0..100).any(|_| {
        std::thread::sleep(Duration::from_millis(100));
        mark.exists()
    });
    assert!(there, "no abrió");
}

#[test]
fn it_knows_if_it_runs_from_a_package() {
    let exe = Path::new("/Applications/T4.app/Contents/MacOS/t4");
    assert_eq!(bundle_of(exe), Some("/Applications/T4.app".into()));
    assert_eq!(bundle_of(Path::new("/x/target/debug/t4")), None);
    assert_eq!(bundle_of(Path::new("/t4")), None);
}
