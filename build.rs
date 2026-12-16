fn main() {
    // Dónde buscar la librería de enlace de libmpv (mpv.lib o libmpv.dll.a).
    // Ejemplo: set LIBMPV_DIR=C:\libs\mpv-dev
    println!("cargo:rerun-if-env-changed=LIBMPV_DIR");
    if let Ok(dir) = std::env::var("LIBMPV_DIR") {
        println!("cargo:rustc-link-search=native={dir}");
    }

    // Icono del .exe (también lo usan las asociaciones de archivo). Solo con
    // MSVC, que trae rc.exe; en otros entornos se compila sin icono.
    println!("cargo:rerun-if-changed=assets/vidnamic.rc");
    println!("cargo:rerun-if-changed=assets/vidnamic.ico");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        embed_resource::compile("assets/vidnamic.rc", embed_resource::NONE)
            .manifest_optional()
            .unwrap();
    }
}
