//! Vidnamic: reproductor de vídeo minimalista y ultrarrápido.
//!
//! Principios (los mismos que hacen rápido a RustyFiles):
//! - Binario nativo pequeño, sin runtime.
//! - La ventana se muestra antes de tocar el disco; el archivo se abre en los
//!   hilos de libmpv y el hilo de la UI nunca se bloquea.
//! - Decodificación y presentación en la GPU (D3D11 + hwdec).
//! - Instancia única: un segundo doble clic reutiliza la ventana abierta.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod mpv;
#[cfg_attr(not(windows), allow(dead_code))]
mod defaults;
#[cfg_attr(not(windows), allow(dead_code))]
mod folder;
#[cfg_attr(not(windows), allow(dead_code))]
mod keys;
#[cfg(windows)]
mod menu;
#[cfg(windows)]
mod overlay;
#[cfg(windows)]
mod preview;
#[cfg(windows)]
mod settings;
#[cfg_attr(not(windows), allow(dead_code))]
mod settings_ui;
#[cfg_attr(not(windows), allow(dead_code))]
mod theme;
#[cfg(windows)]
mod toast;
#[cfg_attr(not(windows), allow(dead_code))]
mod ui;
#[cfg_attr(not(windows), allow(dead_code))]
mod update;
#[cfg(windows)]
mod win;

#[cfg(windows)]
fn main() {
    win::run();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Vidnamic solo soporta Windows por ahora.");
    std::process::exit(1);
}
