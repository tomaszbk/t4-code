//! La conexión con una pestaña y el camino de cada cuadro hasta la superficie de Rune.
//!
//! Tres hilos: el del socket (en `t3-wire`) confirma y deja el JPEG; uno decodifica, siempre el
//! más nuevo; y uno abre la pestaña, escucha sus cambios y vuelve a conectar.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use rune::native_surface::{ByteFrame, Format};
use rune::{ColorInfo, NativeSurface, Waker};
use t3_wire::preview::{self, End, Event, Notice, Options, Preview, Tab, TabEvent};
use t3_wire::{Client, Session};
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};

/// Lo que el hilo de conexión le cuenta a la ventana.
pub enum Msg {
    Connected(Arc<Preview>),
    Tab(Box<Tab>),
    Notice(Notice),
    /// Se cortó. Con `true` ya está reintentando.
    Ended(bool),
    Failed(String),
}

/// Un cuadro listo para dibujar, para quien mide.
pub struct Decoded<'a> {
    pub id: u64,
    pub received: Instant,
    pub decoded: Instant,
    pub jpeg_bytes: usize,
    pub width: usize,
    pub bgra: &'a [u8],
}

type Observer = Box<dyn FnMut(&Decoded) + Send>;

struct Pending {
    frame: Option<(Instant, Vec<u8>)>,
    closed: bool,
}

/// Deja un solo JPEG esperando: si llega otro antes de decodificarlo, lo reemplaza.
#[derive(Clone)]
pub struct Painter {
    slot: Arc<(Mutex<Pending>, Condvar)>,
    pub received: Arc<AtomicU64>,
    pub received_bytes: Arc<AtomicU64>,
}

impl Painter {
    pub fn new(surface: Option<NativeSurface>, mut observer: Option<Observer>) -> Painter {
        let painter = Painter {
            slot: Arc::new((
                Mutex::new(Pending {
                    frame: None,
                    closed: false,
                }),
                Condvar::new(),
            )),
            received: Arc::default(),
            received_bytes: Arc::default(),
        };
        let slot = painter.slot.clone();
        std::thread::spawn(move || {
            let mut id = 0;
            loop {
                let (received, jpeg) = {
                    let (pending, ready) = &*slot;
                    let mut pending = pending.lock().unwrap();
                    loop {
                        if let Some(frame) = pending.frame.take() {
                            break frame;
                        }
                        if pending.closed {
                            return;
                        }
                        pending = ready.wait(pending).unwrap();
                    }
                };
                let Some((width, height, bgra)) = decode(&jpeg) else {
                    continue;
                };
                id += 1;
                if let Some(observer) = &mut observer {
                    observer(&Decoded {
                        id,
                        received,
                        decoded: Instant::now(),
                        jpeg_bytes: jpeg.len(),
                        width,
                        bgra: &bgra,
                    });
                }
                if let Some(surface) = &surface {
                    let frame = ByteFrame::new(
                        width as u32,
                        height as u32,
                        Format::Bgra,
                        ColorInfo::default(),
                        [bgra, Vec::new()],
                    );
                    if let Err(e) = surface.push_bytes(frame, id) {
                        eprintln!("cuadro rechazado: {e}");
                    }
                }
            }
        });
        painter
    }

    pub fn push(&self, jpeg: Vec<u8>) {
        self.received.fetch_add(1, Ordering::Relaxed);
        self.received_bytes
            .fetch_add(jpeg.len() as u64, Ordering::Relaxed);
        let (pending, ready) = &*self.slot;
        pending.lock().unwrap().frame = Some((Instant::now(), jpeg));
        ready.notify_one();
    }

    pub fn close(&self) {
        self.slot.0.lock().unwrap().closed = true;
        self.slot.1.notify_one();
    }
}

/// JPEG a BGRA.
pub fn decode(jpeg: &[u8]) -> Option<(usize, usize, Vec<u8>)> {
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::BGRA);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(jpeg), options);
    let bgra = decoder.decode().ok()?;
    let (width, height) = decoder.dimensions()?;
    Some((width, height, bgra))
}

/// El despertador de la ventana. Existe recién cuando Rune llama a `setup`.
pub type SharedWaker = Arc<Mutex<Option<Waker>>>;

#[derive(Clone)]
struct Out {
    messages: Sender<Msg>,
    waker: SharedWaker,
}

impl Out {
    /// Falso si la ventana ya no está.
    fn send(&self, message: Msg) -> bool {
        let sent = self.messages.send(message).is_ok();
        let waker = self.waker.lock().unwrap().clone();
        if let Some(waker) = waker {
            waker();
        }
        sent
    }
}

/// Abre `url` en una pestaña nueva y la mantiene conectada. Cierra la pestaña cuando se suelta el
/// receptor.
pub fn open(
    session: Session,
    thread: String,
    url: String,
    options: Options,
    painter: Painter,
    waker: SharedWaker,
) -> Receiver<Msg> {
    let (messages, receiver) = channel();
    let out = Out { messages, waker };
    std::thread::spawn(move || {
        if let Err(e) = keep_open(&session, &thread, &url, &options, &painter, &out) {
            out.send(Msg::Failed(e.to_string()));
        }
        painter.close();
    });
    receiver
}

fn keep_open(
    session: &Session,
    thread: &str,
    url: &str,
    options: &Options,
    painter: &Painter,
    out: &Out,
) -> t3_wire::Result<()> {
    let client = Client::connect(session)?;
    // Las que dejó una corrida anterior: al salir, macOS corta el proceso sin avisar.
    for old in preview::list(&client, thread)?.sessions {
        preview::close(&client, thread, &old.tab_id)?;
    }
    let tab = preview::open(&client, thread, Some(url))?;
    let tab_id = tab.tab_id.clone();
    out.send(Msg::Tab(Box::new(tab.clone())));

    let result = follow(session, &client, &tab, options, painter, out);
    let _ = preview::close(&client, thread, &tab_id);
    result
}

fn follow(
    session: &Session,
    client: &Client,
    tab: &Tab,
    options: &Options,
    painter: &Painter,
    out: &Out,
) -> t3_wire::Result<()> {
    let events = preview::watch(client);
    let (id, events_out) = (tab.tab_id.clone(), out.clone());
    // Termina solo cuando se cierra el cliente.
    std::thread::spawn(move || {
        while let Some(Ok(item)) = events.next() {
            match preview::tab_event(&item) {
                TabEvent::Navigated { snapshot } | TabEvent::Resized { snapshot }
                    if snapshot.tab_id == id =>
                {
                    events_out.send(Msg::Tab(snapshot));
                }
                TabEvent::Failed {
                    tab_id,
                    description,
                    ..
                } if tab_id == id => {
                    events_out.send(Msg::Failed(description));
                }
                _ => {}
            }
        }
    });

    let mut failures = 0;
    loop {
        let (ended, end) = channel();
        let (sink_painter, sink_out) = (painter.clone(), out.clone());
        let opened = Preview::connect(session, tab, options, move |event| match event {
            Event::Transfer { .. } => {}
            Event::Frame(jpeg) => sink_painter.push(jpeg),
            Event::Notice(notice) => {
                sink_out.send(Msg::Notice(notice));
            }
            Event::End(end) => drop(ended.send(end)),
        });
        match opened {
            Ok(preview) => {
                failures = 0;
                if !out.send(Msg::Connected(Arc::new(preview))) {
                    return Ok(());
                }
                let retry = end.recv() == Ok(End::Disconnected);
                if !out.send(Msg::Ended(retry)) || !retry {
                    return Ok(());
                }
            }
            Err(e) if failures >= 5 => return Err(e),
            Err(_) => failures += 1,
        }
        // Como el cliente web: 500 ms y el doble cada vez.
        std::thread::sleep(Duration::from_millis(500 << failures.min(4)));
    }
}
