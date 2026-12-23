//! La puerta de entrada de Android. Todo lo demás es `apps/t4`, igual que en la Mac.

#[cfg(target_os = "android")]
mod claves;
#[cfg(any(target_os = "android", test))]
mod escaner;
#[cfg(target_os = "android")]
mod ventana;

#[cfg(target_os = "android")]
rune::android_main!(t4::celular);
