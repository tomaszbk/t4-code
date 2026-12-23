//! La pantalla, el puntero y las fotos, con Core Graphics y ScreenCaptureKit.

use std::ptr::NonNull;
use std::sync::mpsc::channel;
use std::time::Duration;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{AnyThread, Message, msg_send};
use objc2_core_foundation::{
    CFData, CFDictionary, CFMutableData, CFNumber, CFRetained, CFString, CFType, CGPoint, CGRect,
    CGSize,
};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBitmapContextCreateImage, CGColorSpace, CGContext, CGDirectDisplayID,
    CGDisplayBounds, CGDisplayCopyDisplayMode, CGDisplayMode, CGError, CGEvent,
    CGGetDisplaysWithPoint, CGImage, CGImageAlphaInfo, CGMainDisplayID,
    CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess, CGWindowListCopyWindowInfo,
    CGWindowListOption, kCGColorSpaceSRGB,
};
use objc2_foundation::{NSArray, NSBundle, NSDictionary, NSError, NSNumber, NSString};
use objc2_image_io::{CGImageDestination, kCGImageDestinationLossyCompressionQuality};
use objc2_screen_capture_kit::{
    SCContentFilter, SCDisplay, SCScreenshotManager, SCShareableContent, SCStreamConfiguration,
    SCWindow,
};

use crate::{Encuadre, Pantalla, Rect, Ventana};

/// El lado más largo de una foto, en píxeles: más que esto los modelos la achican.
const LADO: f64 = 2_048.0;
const ESPERA: Duration = Duration::from_secs(5);
/// El aro que marca dónde estaba el puntero, en puntos.
const ARO: f64 = 22.0;

/// Si se puede fotografiar la pantalla. No pregunta.
pub fn permiso() -> bool {
    CGPreflightScreenCaptureAccess()
}

/// Muestra el cartel de macOS la primera vez. Lo que se conteste vale desde que la app se abre de nuevo.
pub fn pedir_permiso() -> bool {
    CGRequestScreenCaptureAccess()
}

/// El permiso queda atado a la firma con la que se dio: con otra, macOS lo muestra encendido y no vale.
/// Olvidarlo hace que vuelva a preguntar. Solo toca lo de esta app.
pub fn olvidar_permiso() {
    let Some(id) = NSBundle::mainBundle().bundleIdentifier() else {
        return; // Sin empaquetar no hay nada anotado a su nombre.
    };
    let mut c = std::process::Command::new("/usr/bin/tccutil");
    let hecho = c.args(["reset", "ScreenCapture", &id.to_string()]).output();
    if let Err(e) = hecho {
        eprintln!("t4: could not reset the screen permission: {e}");
    }
}

/// Pasa esta app al frente aunque se esté usando otra. macOS no deja que una app se ponga sola adelante;
/// abrirla de nuevo, como desde el Dock, sí. Tarda: va fuera del hilo de la ventana.
pub fn al_frente() {
    std::thread::sleep(Duration::from_millis(200));
    let adelante = || {
        let clase = AnyClass::get(c"NSRunningApplication")?;
        // SAFETY: `+currentApplication` devuelve un `NSRunningApplication`, que se puede leer desde
        // cualquier hilo; `isActive` devuelve un `BOOL`.
        unsafe {
            let esta: Option<Retained<AnyObject>> = msg_send![clase, currentApplication];
            Some(msg_send![&*esta?, isActive])
        }
    };
    if adelante() == Some(true) {
        return;
    }
    let ruta = NSBundle::mainBundle().bundlePath().to_string();
    // Sin empaquetar, la carpeta del programa no es una app.
    if ruta.ends_with(".app") {
        let hecho = std::process::Command::new("/usr/bin/open")
            .arg(ruta)
            .output();
        if let Err(e) = hecho {
            eprintln!("t4: could not come to the front: {e}");
        }
    }
}

fn de_cg(r: CGRect) -> Rect {
    Rect {
        x: r.origin.x,
        y: r.origin.y,
        w: r.size.width,
        h: r.size.height,
    }
}

fn a_cg(r: Rect) -> CGRect {
    CGRect::new(CGPoint::new(r.x, r.y), CGSize::new(r.w, r.h))
}

pub fn puntero() -> [f64; 2] {
    let e = CGEvent::new(None);
    let p = CGEvent::location(e.as_deref());
    [p.x, p.y]
}

pub fn pantalla_de([x, y]: [f64; 2]) -> Pantalla {
    let mut id: CGDirectDisplayID = 0;
    let mut hay = 0;
    // SAFETY: room for the one display asked for.
    let r = unsafe { CGGetDisplaysWithPoint(CGPoint::new(x, y), 1, &raw mut id, &raw mut hay) };
    if r != CGError::Success || hay == 0 {
        id = CGMainDisplayID();
    }
    Pantalla {
        id,
        rect: de_cg(CGDisplayBounds(id)),
    }
}

/// Las ventanas a la vista, la de adelante primero.
fn ventanas() -> Vec<Ventana> {
    let que = CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
    let Some(lista) = CGWindowListCopyWindowInfo(que, 0) else {
        return Vec::new();
    };
    // SAFETY: documented as an array of dictionaries with string keys; toll-free bridged.
    let lista: &NSArray<NSDictionary<NSString>> =
        unsafe { &*std::ptr::from_ref(&*lista).cast::<NSArray<NSDictionary<NSString>>>() };
    let numero = |d: &NSDictionary<NSString>, clave: &str| {
        let v = d.objectForKey(&NSString::from_str(clave))?;
        Some(v.downcast::<NSNumber>().ok()?.as_f64())
    };
    let una = |d: Retained<NSDictionary<NSString>>| {
        // Las comunes: ni la barra de menús ni lo que flota.
        if numero(&d, "kCGWindowLayer")? != 0.0 || numero(&d, "kCGWindowAlpha")? == 0.0 {
            return None;
        }
        let r = d.objectForKey(&NSString::from_str("kCGWindowBounds"))?;
        // SAFETY: `kCGWindowBounds` is a dictionary with string keys.
        let r: Retained<NSDictionary<NSString>> = unsafe { Retained::cast_unchecked(r) };
        let rect = Rect {
            x: numero(&r, "X")?,
            y: numero(&r, "Y")?,
            w: numero(&r, "Width")?,
            h: numero(&r, "Height")?,
        };
        Some(Ventana {
            id: numero(&d, "kCGWindowNumber")? as u32,
            rect,
        })
    };
    lista.iter().filter_map(una).collect()
}

/// La de más adelante en ese punto.
pub fn ventana_en(punto: [f64; 2]) -> Option<Ventana> {
    ventanas().into_iter().find(|v| v.rect.tiene(punto))
}

/// Dónde está ahora. `None` si se cerró o no se ve.
pub fn rect_de(id: u32) -> Option<Rect> {
    let v = ventanas().into_iter().find(|v| v.id == id);
    v.map(|v| v.rect)
}

/// Un objeto de ScreenCaptureKit que viene de otro hilo.
struct Pasa<T>(Retained<T>);
// SAFETY: these are immutable snapshots, handed over once and never shared.
unsafe impl<T> Send for Pasa<T> {}

struct Imagen(CFRetained<CGImage>);
// SAFETY: a CGImage is immutable.
unsafe impl Send for Imagen {}

fn por(e: *mut NSError) -> String {
    // SAFETY: null or a valid error for the duration of the callback.
    match unsafe { e.as_ref() } {
        Some(e) => e.localizedDescription().to_string(),
        None => "macOS did not say why".into(),
    }
}

fn lo_que_hay() -> Result<Retained<SCShareableContent>, String> {
    let (tx, rx) = channel();
    let listo = RcBlock::new(move |c: *mut SCShareableContent, e: *mut NSError| {
        // SAFETY: null or a valid object for the duration of the callback.
        let c = unsafe { c.as_ref() }.map(|c| Pasa(c.retain()));
        let _ = tx.send(c.ok_or_else(|| por(e)));
    });
    // SAFETY: the block takes the documented arguments.
    unsafe {
        SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(
            false, true, &listo,
        );
    }
    let c = rx
        .recv_timeout(ESPERA)
        .map_err(|_| "macOS did not answer")?;
    c.map(|c| c.0)
}

/// Saca fotos de la pantalla sin las ventanas que se le digan.
#[derive(Default)]
pub struct Camara {
    /// Los números de las ventanas que no salen: la barra y el marco.
    pub sin: Vec<u32>,
}

impl Camara {
    /// Un JPEG. Con `marca`, un aro donde estaba el puntero.
    pub fn sacar(&self, que: Encuadre, marca: Option<[f64; 2]>) -> Result<Vec<u8>, String> {
        if AnyClass::get(c"SCScreenshotManager").is_none() {
            return Err("Capturing the screen needs macOS 14 or later".into());
        }
        let donde = match que {
            Encuadre::Pantalla => None,
            Encuadre::Area(r) => Some(r),
            Encuadre::Ventana(id) => Some(rect_de(id).ok_or("That window is not on screen")?),
        };
        let punto = match donde {
            Some(r) => [r.x + r.w / 2.0, r.y + r.h / 2.0],
            None => marca.unwrap_or_else(puntero),
        };
        let pantalla = pantalla_de(punto);
        let rect = donde.map_or(pantalla.rect, |r| r.comun(pantalla.rect));
        if rect.w < 1.0 || rect.h < 1.0 {
            return Err("There is nothing to capture there".into());
        }
        let imagen = self.pedir(pantalla, rect)?;
        let marca = marca.filter(|m| rect.tiene(*m));
        let marcada = marca.and_then(|[x, y]| {
            marcar(
                &imagen.0,
                [(x - rect.x) / rect.w, (y - rect.y) / rect.h],
                rect.w,
            )
        });
        jpeg(marcada.as_deref().unwrap_or(&imagen.0)).ok_or("The picture could not be saved".into())
    }

    fn pedir(&self, pantalla: Pantalla, rect: Rect) -> Result<Imagen, String> {
        let hay = lo_que_hay()?;
        let modo = CGDisplayCopyDisplayMode(pantalla.id);
        let densidad = match CGDisplayMode::pixel_width(modo.as_deref()) {
            0 => 1.0,
            ancho => ancho as f64 / pantalla.rect.w,
        };
        let escala = densidad.min(LADO / rect.w.max(rect.h));
        // SAFETY: plain getters and setters of ScreenCaptureKit objects.
        let (filtro, config) = unsafe {
            let pantallas = hay.displays();
            let esta: Retained<SCDisplay> = pantallas
                .iter()
                .find(|d| d.displayID() == pantalla.id)
                .ok_or("That screen is not available")?;
            let mias = hay.windows();
            let sin: Vec<Retained<SCWindow>> = mias
                .iter()
                .filter(|w| self.sin.contains(&w.windowID()))
                .collect();
            let filtro = SCContentFilter::initWithDisplay_excludingWindows(
                SCContentFilter::alloc(),
                &esta,
                &NSArray::from_retained_slice(&sin),
            );
            let config = SCStreamConfiguration::new();
            config.setSourceRect(a_cg(Rect {
                x: rect.x - pantalla.rect.x,
                y: rect.y - pantalla.rect.y,
                ..rect
            }));
            config.setWidth((rect.w * escala).round() as usize);
            config.setHeight((rect.h * escala).round() as usize);
            config.setShowsCursor(false);
            // Sin esto salen en los colores de cada pantalla, y se ven lavadas en otro lado.
            config.setColorSpaceName(kCGColorSpaceSRGB);
            (filtro, config)
        };
        let (tx, rx) = channel();
        let listo = RcBlock::new(move |i: *mut CGImage, e: *mut NSError| {
            // SAFETY: null or a valid image for the duration of the callback.
            let i = NonNull::new(i).map(|i| Imagen(unsafe { CFRetained::retain(i) }));
            let _ = tx.send(i.ok_or_else(|| por(e)));
        });
        // SAFETY: the block takes the documented arguments.
        unsafe {
            SCScreenshotManager::captureImageWithFilter_configuration_completionHandler(
                &filtro,
                &config,
                Some(&listo),
            );
        }
        rx.recv_timeout(ESPERA)
            .map_err(|_| "macOS did not answer")?
    }
}

/// La misma imagen con un aro en ese lugar, de 0 a 1. `puntos` es cuánto mide de ancho en la pantalla.
fn marcar(i: &CGImage, [x, y]: [f64; 2], puntos: f64) -> Option<CFRetained<CGImage>> {
    let (ancho, alto) = (CGImage::width(Some(i)), CGImage::height(Some(i)));
    // SAFETY: a constant name, and a null buffer that Core Graphics allocates by itself.
    let c = unsafe {
        let color = CGColorSpace::with_name(Some(kCGColorSpaceSRGB))?;
        let alfa = CGImageAlphaInfo::PremultipliedLast.0;
        CGBitmapContextCreate(std::ptr::null_mut(), ancho, alto, 8, 0, Some(&color), alfa)?
    };
    let c = Some(&*c);
    let (w, h) = (ancho as f64, alto as f64);
    CGContext::draw_image(c, CGRect::new(CGPoint::ZERO, CGSize::new(w, h)), Some(i));
    let punto = w / puntos;
    let radio = ARO * punto;
    // Core Graphics cuenta desde abajo.
    let (x, y) = (x * w, (1.0 - y) * h);
    let aro = CGRect::new(
        CGPoint::new(x - radio, y - radio),
        CGSize::new(radio * 2.0, radio * 2.0),
    );
    // Blanco por fuera, para que se vea sobre cualquier fondo.
    for (grosor, [r, g, b]) in [(6.0, [1.0, 1.0, 1.0]), (3.0, [0.95, 0.15, 0.2])] {
        CGContext::set_rgb_stroke_color(c, r, g, b, 1.0);
        CGContext::set_line_width(c, grosor * punto);
        CGContext::stroke_ellipse_in_rect(c, aro);
    }
    CGBitmapContextCreateImage(c)
}

fn jpeg(i: &CGImage) -> Option<Vec<u8>> {
    let datos = CFMutableData::new(None, 0)?;
    // SAFETY: a valid type name, and the documented property with a number.
    unsafe {
        let d = CGImageDestination::with_data(
            &datos,
            &CFString::from_static_str("public.jpeg"),
            1,
            None,
        )?;
        let calidad: &CFType = &CFNumber::new_f64(0.9);
        let como =
            CFDictionary::from_slices(&[kCGImageDestinationLossyCompressionQuality], &[calidad]);
        d.add_image(i, Some(como.as_opaque()));
        if !d.finalize() {
            return None;
        }
    }
    let datos: &CFData = &datos;
    Some(datos.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_aro_queda_donde_estaba_el_puntero() {
        const LARGO: usize = 200;
        let pixeles = |i: &CGImage| {
            let mut p = vec![0u8; LARGO * LARGO * 4];
            // SAFETY: the buffer outlives the context and has the size that is declared.
            unsafe {
                let color = CGColorSpace::with_name(Some(kCGColorSpaceSRGB)).unwrap();
                let alfa = CGImageAlphaInfo::PremultipliedLast.0;
                let donde = p.as_mut_ptr().cast();
                let fila = LARGO * 4;
                let c = CGBitmapContextCreate(donde, LARGO, LARGO, 8, fila, Some(&color), alfa);
                let todo = CGRect::new(CGPoint::ZERO, CGSize::new(200.0, 200.0));
                CGContext::draw_image(c.as_deref(), todo, Some(i));
            }
            p
        };
        // SAFETY: a null buffer, that Core Graphics allocates by itself.
        let gris = unsafe {
            let color = CGColorSpace::with_name(Some(kCGColorSpaceSRGB)).unwrap();
            let alfa = CGImageAlphaInfo::PremultipliedLast.0;
            CGBitmapContextCreate(std::ptr::null_mut(), LARGO, LARGO, 8, 0, Some(&color), alfa)
        };
        let gris = CGBitmapContextCreateImage(gris.as_deref()).unwrap();
        let con = marcar(&gris, [0.25, 0.75], 200.0).unwrap();
        let p = pixeles(&con);
        let rojo =
            |x: usize, y: usize| p[(y * LARGO + x) * 4] > 200 && p[(y * LARGO + x) * 4 + 1] < 90;
        // El centro está en 50, 150 contando desde arriba.
        assert!(rojo(50 + 22, 150) && rojo(50, 150 - 22), "falta el aro");
        assert!(!rojo(50, 150) && !rojo(150, 50));
        assert!(jpeg(&con).unwrap().starts_with(&[0xff, 0xd8, 0xff]));
    }

    #[test]
    fn hay_una_pantalla_donde_esta_el_puntero() {
        let p = pantalla_de(puntero());
        assert!(p.rect.w > 0.0 && p.rect.h > 0.0);
    }

    /// Solo pregunta si está permitido: no muestra ningún cartel.
    #[test]
    #[ignore = "depende de los permisos de esta Mac"]
    fn dice_si_se_puede() {
        println!("permiso: {}", permiso());
    }
}
