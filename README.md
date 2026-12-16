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

Se instala una sola vez; los parches llegan desde la propia app. Unos segundos después de abrir (y cada 4 horas si sigue abierto) Vidnamic consulta en segundo plano la última release de GitHub; también se puede forzar con clic derecho → *Buscar actualizaciones*. Si hay una versión nueva aparece un aviso en la esquina del vídeo con **Actualizar** y **Más tarde**. Al actualizar descarga la versión nueva (el instalador si está instalado, el .zip si es portable), la aplica y se reabre en el mismo punto del vídeo.

- Para publicar una versión: sube `version` en `Cargo.toml`, haz push a `main` y pulsa **Run workflow** en [Actions → build](https://github.com/ramplin7/vidnamic/actions/workflows/build.yml). El workflow compila, crea el instalador y publica la release `vX.Y.Z`.
- Para desactivar la comprobación: variable de entorno `VIDNAMIC_NO_UPDATE=1`.

## Uso

- Al abrirlo sin vídeo: arrastra uno a la ventana, haz clic o pulsa `Ctrl+O`.
- **Barra de controles propia** (play/pausa, progreso con vista previa del tiempo, tiempo, volumen, subtítulos, menú, pantalla completa). Aparece al mover el ratón y se oculta sola con una animación suave; se queda visible en pausa.
- Clic en el vídeo pausa, doble clic pantalla completa, rueda del ratón volumen, **clic derecho abre el menú** (estilo, color, velocidad, pistas, ajustes).
- Atajos de mpv: `Espacio` pausa, `←/→` 5 s, `↑/↓` 1 min, `F` pantalla completa, `Esc` salir de pantalla completa, `9/0` volumen, `[ ]` velocidad, `J` subtítulos, `#` pista de audio, `Q` salir guardando la posición.
- Recuerda dónde te quedaste en cada vídeo.

## Personalización

![Temas de la barra](docs/temas.png)

Desde el menú del clic derecho: **Estilo** (Fluent, Minimal, Cine, OLED, Neón), **Color** de acento, tiempo restante y fluidez alta. Para todo lo demás, *Editar configuración…* abre `%APPDATA%\Vidnamic\config.ini`; al guardarlo se aplica al momento:

```ini
tema = fluent            ; fluent, minimal, cine, oled, neon
estilo = flotante        ; flotante, barra, minimal
acento = #60CDFF
fondo = #202020
texto = #FFFFFF
opacidad_fondo = 0.86
radio = 14               ; esquinas
grosor_progreso = 4
animacion_ms = 180       ; 0 = sin animaciones
ocultar_tras_ms = 1500
visible_en_pausa = si
tiempo_restante = no
fluidez = normal         ; normal o alta (interpola fotogramas)
```

## Rendimiento

- El vídeo va por la vía más rápida (decodificación por hardware y D3D11 en su propia ventana). La barra es una ventana aparte que Windows compone encima, así que dibujarla nunca frena el vídeo.
- La barra solo se redibuja cuando cambia algo visible (un segundo del contador, un píxel de la barra de progreso, el ratón encima de un botón), no en cada fotograma.
- Aparecer y ocultar solo cambian la opacidad y la posición de la ventana, sin volver a pintar.
- La fuente se carga en segundo plano; la ventana aparece antes de tocar el disco.
- `video-sync=display-resample` sincroniza el vídeo con el refresco de la pantalla para que no dé tirones.

## Compilar

1. Descarga un paquete `mpv-dev-x86_64-*.7z` (por ejemplo de [zhongfly/mpv-winbuild](https://github.com/zhongfly/mpv-winbuild/releases)) y descomprímelo en `mpv-dev\`.
2. Copia `mpv-dev\libmpv.dll.a` como `mpv-dev\mpv.lib`.
3. `set LIBMPV_DIR=%CD%\mpv-dev` y `cargo build --release`.
4. Pon `libmpv-2.dll` junto a `target\release\vidnamic.exe`.

El workflow de GitHub Actions (`.github/workflows/build.yml`) hace estos pasos y publica el ejecutable como artefacto.

## Hoja de ruta

1. ✅ Esqueleto: ventana Win32 + libmpv, aceleración por hardware, instancia única, arrastrar y soltar, pantalla completa, recordar posición.
2. ✅ Releases en GitHub y aviso de actualización dentro del reproductor.
3. ✅ Instalador por usuario (sin admin) y registro como reproductor predeterminado.
4. ✅ Barra de controles propia, temas y personalización.
5. Benchmarks automáticos frente a VLC, mpv, MPC-HC y el reproductor de Windows.
6. Modo residente opcional en la bandeja para apertura en frío ≈ 0.
7. Lista de la carpeta, miniaturas en la barra (en proceso aparte), capturas.
