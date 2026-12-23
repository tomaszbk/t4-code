//! Leer con la cámara el QR de una invitación. La pantalla es `kotlin/Escaner.kt`.

/// El enlace de emparejamiento que haya en una foto en grises. Otro QR no cuenta.
pub fn invitacion(gris: &[u8], renglon: usize, ancho: usize, alto: usize) -> Option<String> {
    // La última fila puede venir sin el relleno del final.
    if renglon < ancho || alto == 0 || gris.len() < renglon * (alto - 1) + ancho {
        return None;
    }
    let mut foto =
        rqrr::PreparedImage::prepare_from_greyscale(ancho, alto, |x, y| gris[y * renglon + x]);
    let dicen = foto
        .detect_grids()
        .into_iter()
        .filter_map(|g| g.decode().ok());
    let sirve = |dice: &String| t3_actions::devices::read_invitation(dice).is_some();
    dicen.map(|(_, dice)| dice).find(sirve)
}

#[cfg(target_os = "android")]
mod android {
    use rune_core::android_ffi::{JNIEnv, jbyteArray, jobject};

    #[unsafe(no_mangle)]
    unsafe extern "C" fn Java_local_t4_Escaner_leer(
        env: *mut JNIEnv,
        _: jobject,
        gris: jbyteArray,
        renglon: i32,
        ancho: i32,
        alto: i32,
        salida: jbyteArray,
    ) -> i32 {
        // SAFETY: los dos arreglos son de quien llama, y lo que se copia entra en ellos.
        unsafe {
            let f = &**env;
            let (Some(mide), Some(traer), Some(dejar)) =
                (f.GetArrayLength, f.GetByteArrayRegion, f.SetByteArrayRegion)
            else {
                return 0;
            };
            let n = mide(env, gris);
            let mut bytes = vec![0_u8; n as usize];
            traer(env, gris, 0, n, bytes.as_mut_ptr().cast());
            let hay = super::invitacion(&bytes, renglon as usize, ancho as usize, alto as usize);
            match hay.filter(|dice| dice.len() as i32 <= mide(env, salida)) {
                Some(dice) => {
                    dejar(env, salida, 0, dice.len() as i32, dice.as_ptr().cast());
                    dice.len() as i32
                }
                None => 0,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use qrcodegen::{QrCode, QrCodeEcc};

    use super::invitacion;

    /// Una foto apaisada con el QR girado, como la da la cámara de un teléfono parado.
    fn foto(dice: &str, renglon: usize) -> Vec<u8> {
        let qr = QrCode::encode_text(dice, QrCodeEcc::Medium).unwrap();
        let (lado, punto) = (qr.size(), 6);
        let mut gris = vec![180_u8; renglon * 720];
        for y in 0..(lado + 8) * punto {
            for x in 0..(lado + 8) * punto {
                let negro = qr.get_module(y / punto - 4, lado - 1 - (x / punto - 4));
                let en = (y as usize + 90) * renglon + x as usize + 300;
                gris[en] = if negro { 40 } else { 230 };
            }
        }
        gris
    }

    #[test]
    fn lee_la_invitacion_y_nada_mas() {
        for enlace in [
            "http://192.168.1.20:3773/pair#token=K7PWQ2MXA9BR",
            "t3code://pair?pairingUrl=http%3A%2F%2F100.64.0.2%3A3773%2Fpair%23token%3DK7PWQ2MXA9BR",
        ] {
            assert_eq!(
                invitacion(&foto(enlace, 1280), 1280, 1280, 720).as_deref(),
                Some(enlace)
            );
            // Con relleno al final de cada fila.
            assert!(invitacion(&foto(enlace, 1344), 1344, 1280, 720).is_some());
        }
        assert_eq!(
            invitacion(&foto("https://example.com", 1280), 1280, 1280, 720),
            None
        );
        assert_eq!(invitacion(&[180; 1280 * 720], 1280, 1280, 720), None);
        assert_eq!(invitacion(&[0; 10], 1280, 1280, 720), None);
    }
}
