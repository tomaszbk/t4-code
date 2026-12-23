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
    use std::cell::Cell;
    use std::ptr;

    use rune_core::android_ffi::{JNIEnv, jbyteArray, jobject};

    thread_local! {
        /// La ventana, para pedirle la cámara. Solo se usa en el hilo de la pantalla.
        static VENTANA: Cell<(*mut JNIEnv, jobject)> = const { Cell::new((ptr::null_mut(), ptr::null_mut())) };
    }

    /// # Safety
    /// `env` es el del hilo de la pantalla y `ventana` una `Principal`, o nula al cerrarse.
    pub unsafe fn conectar(env: *mut JNIEnv, ventana: jobject) {
        // SAFETY: lo de arriba; las funciones de la tabla existen en JNI 1.6.
        unsafe {
            let f = &**env;
            let (_, vieja) = VENTANA.get();
            let nueva = match ventana.is_null() {
                true => ptr::null_mut(),
                false => f.NewGlobalRef.map_or(ptr::null_mut(), |n| n(env, ventana)),
            };
            VENTANA.set((env, nueva));
            if let Some(soltar) = f.DeleteGlobalRef.filter(|_| !vieja.is_null()) {
                soltar(env, vieja);
            }
        }
        let _ = t4::ESCANEAR.set(abrir);
    }

    fn abrir() {
        let (env, ventana) = VENTANA.get();
        if ventana.is_null() {
            return;
        }
        // SAFETY: `VENTANA` se llenó en este mismo hilo con una referencia que sigue viva.
        unsafe {
            let f = &**env;
            let (Some(clase), Some(metodo), Some(llamar)) =
                (f.GetObjectClass, f.GetMethodID, f.CallVoidMethodA)
            else {
                return;
            };
            let m = metodo(
                env,
                clase(env, ventana),
                c"escanear".as_ptr(),
                c"()V".as_ptr(),
            );
            if !m.is_null() {
                llamar(env, ventana, m, ptr::null());
            }
        }
    }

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

#[cfg(target_os = "android")]
pub use android::conectar;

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
