// Dónde buscar la librería de enlace de libmpv (mpv.lib o libmpv.dll.a).
// Ejemplo: set LIBMPV_DIR=C:\libs\mpv-dev
fn main() {
    println!("cargo:rerun-if-env-changed=LIBMPV_DIR");
    if let Ok(dir) = std::env::var("LIBMPV_DIR") {
        println!("cargo:rustc-link-search=native={dir}");
    }
}
