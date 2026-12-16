//! Actualizaciones desde GitHub Releases.
//!
//! - Comprobar: una petición a la API de GitHub en un hilo aparte, unos
//!   segundos después de abrir, para no competir con el primer fotograma.
//! - Aplicar: descargar el .zip de la release, extraerlo, renombrar los
//!   archivos en uso a `*.old` (Windows permite renombrar un .exe o .dll
//!   cargado, aunque no borrarlo), copiar los nuevos y reabrir.
//!
//! Si Vidnamic está instalado (hay desinstalador junto al .exe), en lugar
//! del .zip se descarga y ejecuta el instalador en modo silencioso, que
//! conserva el registro como reproductor y vuelve a abrir el vídeo.
//!
//! Sin dependencias: usa `curl.exe` y `tar.exe`, que vienen con Windows 10/11.

/// Repositorio del que se leen las releases.
pub const REPO: &str = "ramplin7/vidnamic";
/// Versión portable que publica el workflow en cada release.
pub const ASSET: &str = "Vidnamic-windows-x64.zip";
/// Instalador que publica el workflow en cada release.
pub const SETUP_ASSET: &str = "Vidnamic-setup.exe";
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

/// "v1.2.3" -> [1, 2, 3]. Ignora sufijos como "-beta".
pub fn parse_version(s: &str) -> Vec<u64> {
    s.trim()
        .trim_start_matches(['v', 'V'])
        .split(['.', '-', '+'])
        .map_while(|p| p.parse().ok())
        .collect()
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    let (mut a, mut b) = (parse_version(candidate), parse_version(current));
    if a.is_empty() {
        return false;
    }
    let n = a.len().max(b.len());
    a.resize(n, 0);
    b.resize(n, 0);
    a > b
}

/// Saca `"tag_name": "..."` de la respuesta JSON sin parser completo.
pub fn extract_tag(json: &str) -> Option<String> {
    let key = "\"tag_name\"";
    let rest = &json[json.find(key)? + key.len()..];
    let rest = rest.trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    Some(rest[..rest.find('"')?].to_string())
}

#[cfg(windows)]
pub use imp::*;

#[cfg(windows)]
mod imp {
    use super::*;
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    /// Herramientas del sistema por ruta absoluta (no por PATH).
    fn system_tool(name: &str) -> PathBuf {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        PathBuf::from(root).join("System32").join(name)
    }

    fn run(cmd: &mut Command) -> Result<Vec<u8>, String> {
        let out = cmd
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(out.stdout)
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
        }
    }

    /// Devuelve la etiqueta de la última release si es más nueva que esta.
    pub fn check() -> Option<String> {
        let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
        let body = run(Command::new(system_tool("curl.exe")).args([
            "-fsSL",
            "--max-time",
            "10",
            "-H",
            "Accept: application/vnd.github+json",
            "-H",
            &format!("User-Agent: Vidnamic/{CURRENT}"),
            &url,
        ]))
        .ok()?;
        let tag = extract_tag(&String::from_utf8_lossy(&body))?;
        is_newer(&tag, CURRENT).then_some(tag)
    }

    fn install_dir() -> Result<PathBuf, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        Ok(exe.parent().ok_or("ruta del ejecutable sin carpeta")?.to_path_buf())
    }

    fn old_name(p: &Path) -> PathBuf {
        let mut s = p.as_os_str().to_owned();
        s.push(".old");
        PathBuf::from(s)
    }

    /// Qué hacer tras preparar la actualización.
    pub enum Ready {
        /// Versión portable ya sustituida: abrir este .exe.
        Relaunch(PathBuf),
        /// Versión instalada: ejecutar este instalador en modo silencioso.
        RunInstaller(PathBuf),
    }

    fn is_installed() -> bool {
        install_dir().is_ok_and(|d| d.join("unins000.exe").is_file())
    }

    fn download(tag: &str, asset: &str, to: &Path) -> Result<(), String> {
        let url = format!("https://github.com/{REPO}/releases/download/{tag}/{asset}");
        run(Command::new(system_tool("curl.exe"))
            .args(["-fsSL", "--max-time", "600", "-o"])
            .arg(to)
            .arg(&url))
        .map(|_| ())
        .map_err(|e| format!("descarga: {e}"))
    }

    /// Descarga la versión `tag` y la deja lista para usarse.
    pub fn apply(tag: &str) -> Result<Ready, String> {
        let work = std::env::temp_dir().join("vidnamic-update");
        let _ = std::fs::remove_dir_all(&work);
        std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;

        if is_installed() {
            let setup = work.join(SETUP_ASSET);
            download(tag, SETUP_ASSET, &setup)?;
            return Ok(Ready::RunInstaller(setup));
        }
        apply_portable(tag, &work).map(Ready::Relaunch)
    }

    /// Versión portable: sustituye los archivos junto al .exe.
    fn apply_portable(tag: &str, work: &Path) -> Result<PathBuf, String> {
        let dir = install_dir()?;
        let extracted = work.join("files");
        std::fs::create_dir_all(&extracted).map_err(|e| e.to_string())?;
        let zip = work.join(ASSET);
        download(tag, ASSET, &zip)?;

        run(Command::new(system_tool("tar.exe")).arg("-xf").arg(&zip).arg("-C").arg(&extracted))
            .map_err(|e| format!("extracción: {e}"))?;
        if !extracted.join("vidnamic.exe").is_file() {
            return Err("el paquete no contiene vidnamic.exe".into());
        }

        // Sustituir archivo a archivo; si algo falla, deshacer.
        let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut result = Ok(());
        for entry in std::fs::read_dir(&extracted).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            if !entry.path().is_file() {
                continue;
            }
            let target = dir.join(entry.file_name());
            if target.exists() {
                let old = old_name(&target);
                let _ = std::fs::remove_file(&old);
                if let Err(e) = std::fs::rename(&target, &old) {
                    result = Err(format!("no se pudo apartar {}: {e}", target.display()));
                    break;
                }
                moved.push((old, target.clone()));
            }
            if let Err(e) = std::fs::copy(entry.path(), &target) {
                result = Err(format!("no se pudo copiar {}: {e}", target.display()));
                break;
            }
        }
        if let Err(e) = result {
            for (old, target) in moved.iter().rev() {
                let _ = std::fs::remove_file(target);
                let _ = std::fs::rename(old, target);
            }
            return Err(e);
        }
        let _ = std::fs::remove_dir_all(work);
        Ok(dir.join("vidnamic.exe"))
    }

    /// Borra los `*.old` que dejó una actualización anterior.
    pub fn cleanup_old() {
        let Ok(dir) = install_dir() else { return };
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for e in entries.flatten() {
            if e.path().extension().is_some_and(|x| x == "old") {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compara_versiones() {
        assert!(is_newer("v0.2.0", "0.1.0"));
        assert!(is_newer("v0.1.1", "0.1.0"));
        assert!(is_newer("v1.0", "0.9.9"));
        assert!(!is_newer("v0.1.0", "0.1.0"));
        assert!(!is_newer("v0.1", "0.1.0"));
        assert!(!is_newer("v0.0.9", "0.1.0"));
        assert!(!is_newer("basura", "0.1.0"));
        assert!(is_newer("v0.2.0-beta", "0.1.0"));
    }

    #[test]
    fn extrae_etiqueta() {
        let json = r#"{"url":"x","tag_name" : "v0.3.1","name":"Vidnamic v0.3.1"}"#;
        assert_eq!(extract_tag(json).as_deref(), Some("v0.3.1"));
        assert_eq!(extract_tag(r#"{"message":"Not Found"}"#), None);
    }
}
