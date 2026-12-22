//! De JPEG a píxeles, para los cuadros del navegador.
//!
//! Es un crate aparte porque `zune-jpeg` es código genérico, que se compila donde se usa. Sin
//! optimizar tarda 65 ms por cuadro en vez de 4, y así `Cargo.toml` optimiza solo esto.

use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};

/// Ancho, alto y píxeles BGRA. `None` si no es un JPEG entero.
#[inline(never)]
pub fn bgra(jpeg: &[u8]) -> Option<(usize, usize, Vec<u8>)> {
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::BGRA);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(jpeg), options);
    let pixels = decoder.decode().ok()?;
    let (width, height) = decoder.dimensions()?;
    Some((width, height, pixels))
}
