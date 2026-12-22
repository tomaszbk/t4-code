//! Usa la página sin ventana: la entrada pasa por Rune igual que la del sistema, y el resultado se
//! lee del título que arma la página. Deja capturas de lo que dibuja Rune.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rune::tooling::{HeadlessStepper, HeadlessStepperConfig};
use rune::{App, GesturePhase, Ime, Key, KeyEvent, Mods, PointerButton, WheelEvent};

use crate::view::Browser;

/// Alto de la barra de dirección.
const BAR: f32 = 40.0;

pub struct Script {
    stepper: HeadlessStepper<Browser>,
    out: PathBuf,
    failed: usize,
}

fn stepper(app: App<Browser>, size: (f32, f32)) -> HeadlessStepper<Browser> {
    let config = HeadlessStepperConfig::default()
        .size(size.0, size.1)
        .scale(2.0)
        .dark(false);
    HeadlessStepper::new(app, config).expect("GPU sin ventana")
}

/// Dibuja fuera de pantalla a 120 pasos por segundo, como una pantalla ProMotion.
pub fn draw_forever(app: App<Browser>, size: (f32, f32)) {
    let mut stepper = stepper(app, size);
    let step = Duration::from_micros(8_333);
    loop {
        let start = Instant::now();
        stepper.step_frame().expect("dibujar");
        std::thread::sleep(step.saturating_sub(start.elapsed()));
    }
}

impl Script {
    pub fn new(app: App<Browser>, size: (f32, f32), out: &Path) -> Script {
        std::fs::create_dir_all(out).expect("carpeta de capturas");
        Script {
            stepper: stepper(app, size),
            out: out.to_owned(),
            failed: 0,
        }
    }

    fn step(&mut self) {
        self.stepper.step_frame().expect("dibujar");
        std::thread::sleep(Duration::from_millis(8));
    }

    fn run(&mut self, time: Duration) {
        let end = Instant::now() + time;
        while Instant::now() < end {
            self.step();
        }
    }

    fn wait(&mut self, name: &str, done: impl Fn(&Browser) -> bool) {
        let end = Instant::now() + Duration::from_secs(4);
        while Instant::now() < end {
            self.step();
            if done(self.stepper.state()) {
                println!("ok     {name}");
                return;
            }
        }
        self.failed += 1;
        println!("FALLA  {name}: {}", self.stepper.state().describe());
    }

    /// Espera a que la parte `index` del título diga `want`.
    fn expect(&mut self, name: &str, index: usize, want: &str) {
        self.wait(name, |s| s.title().split(" | ").nth(index) == Some(want));
    }

    fn snap(&mut self, name: &str) {
        self.run(Duration::from_millis(700));
        let frame = self.stepper.read_rgba_buffer().expect("leer el dibujo");
        let png = rune::encode_png_rgba8(frame.width, frame.height, &frame.bytes).expect("PNG");
        let path = self.out.join(format!("{name}.png"));
        std::fs::write(&path, png).expect("guardar la captura");
        println!("captura {}", path.display());
    }

    fn click(&mut self, x: f32, y: f32) {
        let rt = self.stepper.runtime_mut();
        rt.pointer_move(x, y + BAR);
        rt.pointer_down(x, y + BAR);
        rt.pointer_up(x, y + BAR);
        self.step();
    }

    fn key(&mut self, key: Key, mods: Mods) {
        let event = KeyEvent { key, mods };
        self.stepper.runtime_mut().key(event.clone());
        self.step();
        self.stepper.runtime_mut().key_up(event);
        self.step();
    }

    fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            self.key(Key::Text(c.into()), Mods::NONE);
        }
    }

    /// Lo que manda macOS con una tecla muerta: primero la marca, después la letra armada.
    fn compose(&mut self, mark: &str, result: &str) {
        self.stepper.runtime_mut().ime(Ime::Preedit(
            mark.into(),
            Some((mark.len(), mark.len())),
            vec![],
        ));
        self.step();
        let rt = self.stepper.runtime_mut();
        rt.ime(Ime::Preedit(String::new(), None, vec![]));
        rt.ime(Ime::Commit(result.into()));
        self.step();
    }

    fn command(&mut self, c: char, shift: bool) {
        let mut mods = Mods::NONE;
        mods.cmd = true;
        mods.logo = true;
        mods.shift = shift;
        self.key(Key::Command(c), mods);
    }

    pub fn play(mut self) -> usize {
        self.wait("abre y toma el control", Browser::ready);
        self.run(Duration::from_secs(1));
        self.snap("1-pagina");

        self.click(200.0, 112.0);
        self.type_text("El ping");
        self.compose("¨", "ü");
        self.type_text("ino comi");
        self.compose("´", "ó");
        self.type_text(" ñandú");
        self.expect("acentos por tecla muerta y ñ", 1, "El pingüino comió ñandú");

        self.command('a', false);
        self.command('c', false);
        // Sin ventana Rune usa un portapapeles en memoria, no el del sistema. El texto sale de la
        // página, queda ahí y vuelve.
        self.run(Duration::from_millis(500));
        self.key(Key::Right, Mods::NONE);
        self.command('v', false);
        let twice = "El pingüino comió ñandúEl pingüino comió ñandú";
        self.expect("copiar y pegar", 1, twice);
        self.command('z', false);
        self.expect("Cmd+Z", 1, "El pingüino comió ñandú");
        self.command('z', true);
        self.expect("Cmd+Mayús+Z", 1, twice);
        self.command('z', false);

        self.click(200.0, 180.0);
        self.run(Duration::from_millis(300));
        self.type_text("a");
        self.key(Key::Enter, Mods::NONE);
        self.type_text("b");
        self.key(Key::Backspace, Mods::NONE);
        self.type_text("c");
        self.expect("Enter y borrar", 2, "a⏎c");
        self.snap("2-formulario");

        self.click(230.0, 24.0);
        self.click(230.0, 24.0);
        self.wait("doble clic", |s| s.title().starts_with("doble clic"));

        self.click(230.0, 24.0);
        self.run(Duration::from_millis(300));
        self.click(250.0, 105.0);
        self.wait("menú de la página", |s| s.title().starts_with("menú:"));

        self.click(200.0, 285.0);
        self.wait("llega el select", Browser::has_menu);
        self.snap("3-select");
        let (x, y) = self.stepper.state().menu_row(1);
        self.click(x, y);
        self.expect("se elige una opción", 3, "Montevideo");

        self.click(312.0, 24.0);
        self.wait("llega el diálogo", Browser::has_dialog);
        self.snap("4-dialogo");
        self.click(581.0, 414.0);
        self.wait("se acepta", |s| s.title().starts_with("confirmar: true"));

        let rt = self.stepper.runtime_mut();
        rt.button_down(300.0, 500.0 + BAR, PointerButton::Secondary);
        rt.button_up(300.0, 500.0 + BAR, PointerButton::Secondary);
        self.wait("clic derecho", |s| s.title().starts_with("clic derecho"));

        let y = 358.0 + BAR;
        let rt = self.stepper.runtime_mut();
        rt.pointer_move(90.0, y);
        rt.pointer_down(90.0, y);
        self.step();
        for x in 1..=10 {
            self.stepper
                .runtime_mut()
                .pointer_move(90.0 + x as f32 * 12.0, y);
            self.step();
        }
        self.stepper.runtime_mut().pointer_up(210.0, y);
        self.expect("arrastre", 0, "soltado en 120px");

        // Un envión de trackpad: dedos y después inercia que se apaga.
        let mut speed = 40.0;
        while speed > 0.5 {
            let wheel = WheelEvent::new(0.0, -speed)
                .at(30.0, 600.0 + BAR)
                .phase(GesturePhase::Moved)
                .precise(true)
                .momentum(speed < 30.0);
            self.stepper.runtime_mut().wheel_event(wheel);
            self.step();
            speed *= 0.94;
        }
        self.wait("desplaza con inercia", |s| {
            s.title()
                .rsplit(" | ")
                .next()
                .and_then(|n| n.parse::<f32>().ok())
                .is_some_and(|n| n > 300.0)
        });
        self.snap("5-desplazada");

        self.stepper.resize((900.0, 700.0), 2.0).expect("achicar");
        self.wait("cambia de tamaño", |s| s.page_size() == (900.0, 660.0));
        self.snap("6-achicada");
        self.failed
    }
}
