//! Desvía a `src/claves.rs` las claves por hilo que pide todo lo que se enlaza acá.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("android") {
        return;
    }
    for que in ["key_create", "key_delete", "getspecific", "setspecific"] {
        println!("cargo:rustc-cdylib-link-arg=-Wl,--wrap=pthread_{que}");
    }
}
