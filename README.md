# Vidnamic

Reproductor de vídeo minimalista para Windows pensado para una sola cosa: abrir y reproducir al instante.

## Por qué es rápido

- **Binario nativo en Rust**, sin Electron ni runtimes. Solo `vidnamic.exe` y `libmpv-2.dll`.
- **La ventana aparece antes de tocar el disco.** Abrir y analizar el archivo ocurre en los hilos de libmpv; el hilo de la interfaz nunca se bloquea.
- **Todo en la GPU:** decodificación por hardware (`hwdec=auto-safe`) y presentación con D3D11 (`vo=gpu-next`).
- **Arranque sin rodeos:** no lee `mpv.conf`, no busca scripts y no sondea `yt-dlp` (lo que más frena el arranque de mpv).
- **Instancia única:** abrir otro vídeo con doble clic lo manda a la ventana ya abierta en vez de lanzar otro proceso.

## Descargar

Última versión: [Releases](https://github.com/ramplin7/vidnamic/releases/latest).

- **`Vidnamic-setup.exe` (recomendado):** instalador sin permisos de administrador. Crea el acceso en el menú Inicio, registra Vidnamic para los formatos de vídeo habituales (mp4, mkv, avi, mov, webm…) y al terminar abre *Aplicaciones predeterminadas* para que lo elijas como reproductor con un clic. Windows no permite que ninguna app (tampoco VLC) se ponga sola como predeterminada.
- **`Vidnamic-windows-x64.zip`:** versión portable, sin instalar.

## Actualizaciones

Unos segundos después de abrir, Vidnamic consulta en segundo plano la última release de GitHub. Si hay una versión nueva aparece un aviso en la esquina del vídeo con **Actualizar** y **Más tarde**. Al actualizar descarga la versión nueva (el instalador si está instalado, el .zip si es portable), la aplica y se reabre en el mismo punto del vídeo.

- Para publicar una versión: sube `version` en `Cargo.toml`, haz commit y en [Actions → build → Run workflow](https://github.com/ramplin7/vidnamic/actions/workflows/build.yml) pulsa **Run workflow** (o sube una etiqueta `vX.Y.Z`). El workflow compila y publica la release.
- Para desactivar la comprobación: variable de entorno `VIDNAMIC_NO_UPDATE=1`.

## Uso

- Doble clic en un vídeo (con Vidnamic asociado), arrastrar a la ventana, o `vidnamic.exe ruta\al\video.mp4`.
- Atajos de mpv: `Espacio` pausa, `←/→` 5 s, `↑/↓` 1 min, `F` o doble clic pantalla completa, `Esc` salir de pantalla completa, `9/0` volumen, `[ ]` velocidad, `J` subtítulos, `#` pista de audio, `Q` salir guardando la posición.
- Recuerda dónde te quedaste en cada vídeo (`%APPDATA%\Vidnamic\watch_later`).

## Compilar

1. Descarga un paquete `mpv-dev-x86_64-*.7z` (por ejemplo de [zhongfly/mpv-winbuild](https://github.com/zhongfly/mpv-winbuild/releases)) y descomprímelo en `mpv-dev\`.
2. Copia `mpv-dev\libmpv.dll.a` como `mpv-dev\mpv.lib`.
3. `set LIBMPV_DIR=%CD%\mpv-dev` y `cargo build --release`.
4. Pon `libmpv-2.dll` junto a `target\release\vidnamic.exe`.

El workflow de GitHub Actions (`.github/workflows/build.yml`) hace estos pasos y publica el ejecutable como artefacto.

## Hoja de ruta

1. ✅ Esqueleto: ventana Win32 + libmpv, aceleración por hardware, instancia única, arrastrar y soltar, pantalla completa, recordar posición.
1. ✅ Releases en GitHub y aviso de actualización dentro del reproductor.
2. ✅ Instalador por usuario (sin admin) y registro como reproductor predeterminado.
3. Benchmarks automáticos frente a VLC, mpv, MPC-HC y el reproductor de Windows.
4. Modo residente opcional en la bandeja para apertura en frío ≈ 0.
5. Lista de la carpeta, miniaturas en la barra (en proceso aparte), capturas.
