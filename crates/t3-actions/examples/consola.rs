//! Cada acción a mano, desde la terminal.
//!
//! ```sh
//! T4_PORT=3907 cargo run -q -p t3-actions --example consola -- lista
//! ```
//!
//! `T4_BASE` (o `T4_PORT`) dice qué servidor y `T4_TOKEN_FILE` dónde está el token; si falta,
//! `.local/token-<puerto>`. Los secretos y los códigos se escriben por la entrada, nunca como argumento:
//! los argumentos quedan en el historial. Los que la consola **crea** sí se muestran.

use std::collections::HashMap;
use std::io::{BufRead as _, Write as _};
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use t3_actions::devices::{Known, base_url, devices, read_invitation};
use t3_actions::requests::{Decision, LinkAnswer};
use t3_actions::slash::{self, SlashPlace};
use t3_actions::{
    Access, Delivery, Edit, Failure, InteractionMode, Message, OptionValue, Receipt, Requests,
    RuntimeMode, Selection, SendNow, Server, Turn, Upload, attachments, snooze,
};
use t3_state::Link;
use t3_state::record::{id, str_of};
use t3_wire::Session;

const HELP: &str = "\
Mirar
  config                              proveedores, modelos y opciones
  menu PROVEEDOR [TEXTO]              menú de /
  limites PROVEEDOR CARPETA           modos de permisos que no se pueden usar ahí
  proyectos | lista | explorar RUTA
  hilo HILO                           turno, cola y pedidos, con los números que usan las otras
Crear
  proyecto CARPETA [crear]
  nuevo PROYECTO [TEXTO]              con los valores por defecto de T3
Mensajes            MODO: auto, cola, redirigir, reiniciar
  mandar HILO MODO TEXTO [ARCHIVO…]
  interrumpir HILO | seguir HILO | parar-fondo HILO | parar-subagente HILO SUBAGENTE
  permisos HILO MODO | plan HILO si|no
Cola                N: lugar en la cola, desde 1
  editar HILO N TEXTO | antes HILO N | despues HILO N | ya HILO N | sacar HILO N | soltar HILO
Pedidos             DEL HILO del subagente, si es suyo
  decidir HILO N accept|acceptForSession|acceptAlways|decline|cancel [MOTIVO]
  contestar HILO N RESPUESTA…         una por pregunta: número de opción (1,3) o texto
  descartar HILO N
  secreto HILO N | sin-secreto HILO N | guardar-secreto HILO
  enlace HILO N ACCESO DIRECCION | sin-enlace HILO N
Lista
  pausar HILO [N | FECHA HORA | siempre]   sin nada, muestra el menú
  despertar | resolver | reabrir | fijar | desfijar | visitar | no-leido | titular |
  archivar | desarchivar   HILO
  modelo HILO PROVEEDOR MODELO [OPCION=VALOR…] | renombrar HILO TITULO
Adjuntos
  subir ARCHIVO [guardar]             sube y borra; con `guardar`, no borra
  bajar ADJUNTO ARCHIVO
Equipos             ACCESO: read-only, approval-required, auto-accept-edits, auto, full-access
  equipos [PUERTO…]                   suma otros servidores a los que está conectada la app
  codigo-app NOMBRE | codigo-pc ACCESO | anular-codigo ID
  vincular ACCESO [DIRECCION]         pide el código o el enlace entero
  vincular-con PUERTO ACCESO          conectada a los dos: sin código
  acceso EQUIPO ACCESO | desvincular EQUIPO | revocar SESION";

type Outcome = Result<(), Box<dyn std::error::Error>>;

fn main() -> ExitCode {
    match start() {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}

fn start() -> Outcome {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((action, rest)) = args.split_first() else {
        println!("{HELP}");
        return Ok(());
    };
    let base = std::env::var("T4_BASE").unwrap_or_else(|_| {
        let port = std::env::var("T4_PORT").unwrap_or_else(|_| "3907".into());
        format!("http://127.0.0.1:{port}")
    });
    let console = Console {
        server: connect(&base, std::env::var("T4_TOKEN_FILE").ok())?,
        args: rest,
    };
    match console.run(action) {
        // Se puede terminar acá mismo: consulta antes de repetir.
        Err(error) => match error.downcast::<Failure>().map(|failure| *failure) {
            Ok(Failure::Uncertain(pending)) => {
                println!("En duda: se cortó. Consultando…");
                done(console.server.finish(pending)?)
            }
            Ok(failure) => Err(failure.into()),
            Err(error) => Err(error),
        },
        fine => fine,
    }
}

fn connect(base: &str, token: Option<String>) -> Result<Server, Box<dyn std::error::Error>> {
    let port = base.rsplit(':').next().unwrap_or("");
    let file = token.unwrap_or_else(|| format!(".local/token-{port}"));
    let token = std::fs::read_to_string(&file).map_err(|why| format!("{file}: {why}"))?;
    let session = Session::new(base, token.trim().into());
    Ok(Server::new(Link::open(session)?))
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as i64)
}

/// Algo que no tiene que quedar en el historial.
fn ask(what: &str) -> Result<String, Box<dyn std::error::Error>> {
    eprint!("{what}: ");
    std::io::stderr().flush()?;
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line)?;
    Ok(line.trim().to_string())
}

fn done(receipt: Receipt) -> Outcome {
    println!(
        "hecho{}",
        if receipt.recovered {
            " (con un corte en el medio)"
        } else {
            ""
        }
    );
    Ok(())
}

struct Console<'a> {
    server: Server,
    args: &'a [String],
}

impl Console<'_> {
    fn arg(&self, at: usize) -> Result<&str, String> {
        self.args
            .get(at)
            .map(String::as_str)
            .ok_or_else(|| format!("falta el argumento {}\n\n{HELP}", at + 1))
    }

    /// El elemento N, contado desde 1.
    fn nth<'b, T>(&self, at: usize, all: &'b [T]) -> Result<(usize, &'b T), String> {
        let n: usize = self.arg(at)?.parse().map_err(|_| "se esperaba un número")?;
        let index = n.checked_sub(1).ok_or("se cuenta desde 1")?;
        all.get(index)
            .map(|one| (index, one))
            .ok_or_else(|| format!("no hay {n}"))
    }

    fn access(&self, at: usize) -> Result<Access, String> {
        Access::parse(self.arg(at)?).ok_or_else(|| "no existe ese acceso".into())
    }

    fn turn(&self) -> Result<Turn, Box<dyn std::error::Error>> {
        Ok(Turn::read(&self.server.thread(self.arg(0)?)?))
    }

    fn requests(&self) -> Result<Requests, Box<dyn std::error::Error>> {
        Ok(Requests::read(&self.server.thread(self.arg(0)?)?))
    }

    fn run(&self, action: &str) -> Outcome {
        let server = &self.server;
        match action {
            "config" | "menu" | "limites" | "proyectos" | "lista" | "explorar" | "hilo" => {
                self.look(action)
            }
            "proyecto" => {
                let create = self.args.get(1).is_some_and(|one| one == "crear");
                println!("{:?}", server.add_project(self.arg(0)?, create)?);
                Ok(())
            }
            "nuevo" => self.launch(),
            "mandar" => self.send(),
            "interrumpir" => {
                let run = self.turn()?.active.ok_or("no está trabajando")?;
                done(server.interrupt(self.arg(0)?, &run)?)
            }
            "seguir" => {
                let turn = self.turn()?;
                if !turn.can_resume {
                    return Err("no hay nada para seguir".into());
                }
                match turn.resumable {
                    Some(run) => done(server.continue_run(self.arg(0)?, &run)?),
                    None => done(server.resume_queue(self.arg(0)?)?),
                }
            }
            "parar-fondo" => done(server.stop_background(self.arg(0)?)?),
            "parar-subagente" => done(server.stop_subagent(self.arg(0)?, self.arg(1)?)?),
            "permisos" => {
                let mode = RuntimeMode::parse(self.arg(1)?).ok_or("no existe ese modo")?;
                done(server.set_runtime_mode(self.arg(0)?, mode)?)
            }
            "plan" => {
                let mode = match self.arg(1)? {
                    "si" => InteractionMode::Plan,
                    _ => InteractionMode::Default,
                };
                done(server.set_interaction_mode(self.arg(0)?, mode)?)
            }
            "editar" | "antes" | "despues" | "ya" | "sacar" | "soltar" => self.queue(action),
            "decidir" | "contestar" | "descartar" | "secreto" | "sin-secreto"
            | "guardar-secreto" | "enlace" | "sin-enlace" => self.answer(action),
            "subir" | "bajar" => self.files(action),
            "equipos" | "codigo-app" | "codigo-pc" | "anular-codigo" | "vincular"
            | "vincular-con" | "acceso" | "desvincular" | "revocar" => self.devices(action),
            _ => self.list(action),
        }
    }

    fn look(&self, action: &str) -> Outcome {
        let server = &self.server;
        match action {
            "config" => {
                let config = server.config()?;
                for provider in &config.providers {
                    let ready = if provider.is_healthy() {
                        ""
                    } else {
                        " (no disponible)"
                    };
                    println!("{} — {}{ready}", provider.instance, provider.name);
                    for model in config.models(&provider.instance, None) {
                        let options: Vec<_> =
                            model.options.iter().map(|one| one.id.as_str()).collect();
                        println!("    {}  {}  {}", model.slug, model.name, options.join(","));
                    }
                }
                println!(
                    "por defecto: {:?}",
                    config.default_selection(None, None, now())
                );
            }
            "menu" => {
                let config = server.config()?;
                let provider = config
                    .provider(self.arg(0)?)
                    .ok_or("no existe ese proveedor")?;
                let place = SlashPlace {
                    cwd: None,
                    at_start: true,
                    can_compact: true,
                    can_store_secret: true,
                    can_fork: true,
                    can_clear: config.has("freshContext"),
                };
                let query = self.args.get(1).map_or("", String::as_str);
                for item in slash::menu(provider, place, query) {
                    println!("{}", item.label());
                }
            }
            "limites" => println!("{:?}", server.blocked_modes(self.arg(0)?, self.arg(1)?)?),
            "proyectos" => {
                for one in server.projects()? {
                    println!("{}  {}  {}", one.id, one.title, one.root);
                }
            }
            "lista" => {
                for one in server.shell()?["threads"].as_array().into_iter().flatten() {
                    println!("{}  {}", id(one), str_of(one, "title"));
                }
            }
            "explorar" => {
                let folder = server.browse(self.arg(0)?)?;
                println!("{}", folder.path);
                folder
                    .entries
                    .iter()
                    .for_each(|(name, _)| println!("    {name}"));
            }
            _ => {
                let p = server.thread(self.arg(0)?)?;
                println!("{}", str_of(&p.thread, "title"));
                println!("{:#?}", Turn::read(&p));
                println!("{:#?}", Requests::read(&p));
                for child in server.child_requests(self.arg(0)?)? {
                    println!(
                        "subagente {} ({}): {:#?}",
                        child.thread, child.title, child.requests
                    );
                }
            }
        }
        Ok(())
    }

    fn launch(&self) -> Outcome {
        let shell = self.server.shell()?;
        let project = shell["projects"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|one| id(one) == self.args.first().map_or("", String::as_str))
            .ok_or("no existe ese proyecto")?;
        let config = self.server.config()?;
        let new = self.server.new_thread(&config, project, None, now())?;
        println!("{new:#?}");
        let message = self.args.get(1).map(Message::new);
        done(self.server.launch(&new, message.as_ref())?)
    }

    fn send(&self) -> Outcome {
        let mut message = Message::new(self.arg(2)?);
        message.delivery = match self.arg(1)? {
            "auto" => Delivery::Auto,
            "cola" => Delivery::Queue,
            "redirigir" => Delivery::Steer,
            "reiniciar" => Delivery::Restart,
            _ => return Err("MODO: auto, cola, redirigir o reiniciar".into()),
        };
        if self.args.len() > 3 {
            let max = attachments::max_file_bytes(&self.server.config()?);
            for path in &self.args[3..] {
                let upload = Upload::file(Path::new(path))?;
                message
                    .attachments
                    .push(self.server.upload_file(&upload, max, &mut progress)?);
            }
        }
        done(self.server.send(self.arg(0)?, &message)?)
    }

    fn queue(&self, action: &str) -> Outcome {
        let (server, thread) = (&self.server, self.arg(0)?);
        if action == "soltar" {
            return done(server.resume_queue(thread)?);
        }
        let turn = self.turn()?;
        let (at, one) = self.nth(1, &turn.queue)?;
        done(match action {
            "editar" => {
                let edit = Edit {
                    text: self.arg(2)?.into(),
                    ..Edit::default()
                };
                server.edit_queued(thread, &one.run, &edit)?
            }
            "sacar" => server.cancel_queued(thread, &one.run)?,
            "antes" => server.move_queued(
                thread,
                &one.run,
                turn.move_up(at).ok_or("ya es el primero")?,
            )?,
            "despues" => server.move_queued(
                thread,
                &one.run,
                turn.move_down(at).ok_or("ya es el último")?,
            )?,
            _ => match (one.send_now, turn.active.as_deref()) {
                (Some(SendNow::Start), _) => server.start_queued(thread, &one.run)?,
                (Some(_), Some(active)) => server.promote_queued(thread, &one.run, active)?,
                _ => return Err("ahora no se puede".into()),
            },
        })
    }

    fn answer(&self, action: &str) -> Outcome {
        let (server, thread) = (&self.server, self.arg(0)?);
        if action == "guardar-secreto" {
            println!("{}", server.store_pasted_secret(thread, &ask("Secreto")?)?);
            return Ok(());
        }
        let asked = self.requests()?;
        match action {
            "decidir" => {
                let (_, approval) = self.nth(1, &asked.approvals)?;
                let decision = Decision::parse(self.arg(2)?).ok_or("no existe esa decisión")?;
                let why = self.args.get(3).map(String::as_str);
                return done(server.decide(thread, approval, decision, why)?);
            }
            "contestar" => {
                let (_, questions) = self.nth(1, &asked.questions)?;
                let mut given = HashMap::new();
                for (question, typed) in questions.questions.iter().zip(&self.args[2..]) {
                    let mut answer = question.start();
                    let numbers: Option<Vec<usize>> =
                        typed.split(',').map(|n| n.trim().parse().ok()).collect();
                    match numbers {
                        Some(all) => all
                            .iter()
                            .filter_map(|n| n.checked_sub(1))
                            .for_each(|n| answer.toggle(question, n)),
                        None => answer.write(typed),
                    }
                    given.insert(question.id.clone(), answer);
                }
                return done(server.answer(thread, questions, &given, None)?);
            }
            "descartar" => return done(server.dismiss(thread, self.nth(1, &asked.questions)?.1)?),
            "secreto" => {
                let (_, secret) = self.nth(1, &asked.secrets)?;
                println!("{}: {}", secret.label, secret.reason);
                let values = secret
                    .fields
                    .iter()
                    .map(|field| ask(&field.label))
                    .collect::<Result<Vec<_>, _>>()?;
                let values: Vec<&str> = values.iter().map(String::as_str).collect();
                server.give_secret(thread, secret, &values)?;
            }
            "sin-secreto" => server.decline_secret(thread, self.nth(1, &asked.secrets)?.1)?,
            "enlace" => {
                let answer = LinkAnswer::New {
                    access: self.access(2)?,
                    urls: vec![base_url(self.arg(3)?).ok_or("dirección mal escrita")?],
                    code: ask("Código de la otra PC")?,
                };
                server.answer_link(thread, self.nth(1, &asked.links)?.1, &answer)?;
            }
            _ => server.answer_link(thread, self.nth(1, &asked.links)?.1, &LinkAnswer::Decline)?,
        }
        println!("hecho");
        Ok(())
    }

    fn list(&self, action: &str) -> Outcome {
        let server = &self.server;
        let known = [
            "pausar",
            "despertar",
            "resolver",
            "reabrir",
            "fijar",
            "desfijar",
            "visitar",
            "no-leido",
            "titular",
            "archivar",
            "desarchivar",
            "modelo",
            "renombrar",
        ];
        if !known.contains(&action) {
            return Err(format!("no existe «{action}»\n\n{HELP}").into());
        }
        let thread = self.arg(0)?;
        done(match action {
            "pausar" => {
                let menu = snooze::presets(&server.config()?.settings, now(), false);
                let Ok(when) = self.arg(1) else {
                    for (at, one) in menu.iter().enumerate() {
                        println!("{}  {}  {}", at + 1, one.label, one.when);
                    }
                    return Ok(());
                };
                let until = match when.parse::<usize>() {
                    Ok(_) => snooze::pick(self.nth(1, &menu)?.1, now()),
                    Err(_) if when == "siempre" => Some(snooze::INDEFINITE),
                    Err(_) => snooze::at_date(when, self.arg(2)?, now()),
                };
                server.snooze(thread, until.ok_or("esa hora ya pasó o está mal escrita")?)?
            }
            "despertar" => server.wake(thread)?,
            "resolver" => server.settle(thread)?,
            "reabrir" => server.unsettle(thread)?,
            "fijar" => server.pin(thread)?,
            "desfijar" => server.unpin(thread)?,
            "visitar" => server.visit(thread, now(), true)?,
            "no-leido" => server.mark_unread(thread)?,
            "titular" => server.retitle(thread)?,
            "archivar" if !self.turn()?.can_archive() => return Err("está trabajando".into()),
            "archivar" => server.archive(thread)?,
            "desarchivar" => server.unarchive(thread)?,
            "renombrar" => server.rename(thread, self.arg(1)?)?,
            _ => {
                let mut selection = Selection::new(self.arg(1)?, self.arg(2)?);
                for option in &self.args[3..] {
                    let (key, value) = option.split_once('=').ok_or("OPCION=VALOR")?;
                    let value = match value {
                        "true" | "false" => OptionValue::Flag(value == "true"),
                        text => OptionValue::Text(text.into()),
                    };
                    selection = selection.with(key, value);
                }
                server.set_model(thread, &selection)?
            }
        })
    }

    fn files(&self, action: &str) -> Outcome {
        let server = &self.server;
        if action == "bajar" {
            let url = server.attachment_url(self.arg(0)?)?;
            let mut answer = ureq::get(&url.url).call()?;
            let mut file = std::fs::File::create_new(self.arg(1)?)?;
            let size = std::io::copy(&mut answer.body_mut().as_reader(), &mut file)?;
            println!("{size} bytes");
            return Ok(());
        }
        let upload = Upload::file(Path::new(self.arg(0)?))?;
        let max = attachments::max_file_bytes(&server.config()?);
        let sent = server.upload_file(&upload, max, &mut progress)?;
        println!("{sent:?}");
        if self.args.get(1).is_none_or(|one| one != "guardar") {
            server.discard_upload(&sent.id)?;
            println!("borrado");
        }
        Ok(())
    }

    fn devices(&self, action: &str) -> Outcome {
        let server = &self.server;
        let other = |port: &str| connect(&format!("http://127.0.0.1:{port}"), None);
        let link = |environment: &str| -> Result<_, Box<dyn std::error::Error>> {
            let all = server.peer_links()?;
            let found = all.into_iter().find(|one| one.environment == environment);
            found.ok_or_else(|| "no está vinculada".into())
        };
        match action {
            "equipos" => {
                let others = self
                    .args
                    .iter()
                    .map(|port| known(&other(port)?))
                    .collect::<Result<Vec<_>, _>>()?;
                println!("{:#?}", devices(&known(server)?, &others));
            }
            "codigo-app" | "codigo-pc" => {
                let invite = match action {
                    "codigo-app" => server.invite_app(self.arg(0)?, None)?,
                    _ => server.invite_computer(self.access(0)?)?,
                };
                let left = (invite.expires_at - now()) / 60_000;
                println!(
                    "{}\n{}",
                    invite.code,
                    invite.url(server.link().session().base())
                );
                println!("vence en {left} min; para anularlo: {}", invite.id);
            }
            "anular-codigo" => server.cancel_invite(self.arg(0)?)?,
            "vincular" => {
                let typed = ask("Código o enlace de la otra PC")?;
                let (url, code) = match read_invitation(&typed) {
                    Some(found) => (found.url, found.code),
                    None => (
                        base_url(self.arg(1)?).ok_or("dirección mal escrita")?,
                        typed,
                    ),
                };
                println!("{:?}", server.link_to(&[url], &code, self.access(0)?)?);
            }
            "vincular-con" => {
                let other = other(self.arg(0)?)?;
                let urls = [other.link().session().base().to_string()];
                println!("{:?}", server.link_with(&other, &urls, self.access(1)?)?);
            }
            "acceso" => println!(
                "{:?}",
                server.change_access(&link(self.arg(0)?)?, self.access(1)?)?
            ),
            "desvincular" => println!("{:?}", server.unlink(self.arg(0)?)?),
            _ => server.revoke(self.arg(0)?)?,
        }
        Ok(())
    }
}

fn progress(sent: u64, total: u64) -> bool {
    eprint!("\r{sent} de {total}");
    if sent == total {
        eprintln!();
    }
    true
}

fn known(server: &Server) -> Result<Known, Box<dyn std::error::Error>> {
    server
        .link()
        .client_within(Duration::from_secs(10))
        .ok_or("sin conexión")?;
    let environment = t3_wire::auth::discover(server.link().session().base())?;
    Ok(Known {
        environment: environment.environment_id,
        name: environment.label,
        online: true,
        links: server.peer_links()?,
        access: server.access()?,
    })
}
