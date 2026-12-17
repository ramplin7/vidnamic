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

- **`Vidnamic-setup.exe` (recomendado):** instalador sin permisos de administrador. Crea el acceso en el menú Inicio, registra Vidnamic para los formatos de vídeo habituales (mp4, mkv, avi, mov, webm…) y abre *Aplicaciones predeterminadas*. Después, **Ajustes → General → Hacer predeterminado** asigna los formatos de una vez; si tu Windows 11 exige confirmarlo, abre su ficha en Configuración, donde basta un clic en *Establecer como predeterminado*.
- **`Vidnamic-windows-x64.zip`:** versión portable, sin instalar.

## Actualizaciones

Se instala una sola vez; los parches llegan desde la propia app. Unos segundos después de abrir (y cada 4 horas si sigue abierto) Vidnamic consulta en segundo plano la última release de GitHub; también se puede forzar con clic derecho → *Buscar actualizaciones*. Si hay una versión nueva aparece un aviso en la esquina del vídeo con **Actualizar** y **Más tarde**. Al actualizar descarga la versión nueva (el instalador si está instalado, el .zip si es portable), la aplica y se reabre en el mismo punto del vídeo.

- Para publicar una versión: sube `version` en `Cargo.toml`, haz push a `main` y pulsa **Run workflow** en [Actions → build](https://github.com/ramplin7/vidnamic/actions/workflows/build.yml). El workflow compila, crea el instalador y publica la release `vX.Y.Z`.
- Para desactivar la comprobación: variable de entorno `VIDNAMIC_NO_UPDATE=1`.

## Uso

- Al abrirlo sin vídeo: arrastra uno a la ventana, haz clic o pulsa `Ctrl+O`.
- **Barra de controles propia**: play/pausa, fotograma anterior/siguiente, progreso con **miniatura del fotograma** al pasar o arrastrar, tiempo, volumen, subtítulos, menú y pantalla completa.
- La vista previa es **fluida**: al abrir un vídeo se prepara en segundo plano una tira de miniaturas (como en YouTube), así que al pasar el ratón la imagen cambia al instante, y al parar se sustituye por el fotograma exacto.
- Arrastrar la barra va al **fotograma exacto** (se puede cambiar a fotogramas clave en Ajustes para equipos lentos).
- Clic en el vídeo pausa, doble clic pantalla completa, rueda volumen, **clic derecho abre el menú**.
- La barra aparece al mover el ratón y se oculta (junto con el cursor) al dejarlo quieto o salir de la ventana; nunca con el ratón encima. Con *Al bajar el ratón* solo aparece en la franja de abajo y se queda mientras el ratón esté ahí.
- Al final del vídeo, *reproducir* vuelve a empezar.
- Flechas ⏮ ⏭ junto a play para pasar al vídeo anterior o siguiente de la misma carpeta, en orden natural como el Explorador ("cap 2" antes que "cap 10").

### Atajos de teclado

Los gestiona Vidnamic (funcionan siempre, sin depender del foco de mpv) y se pueden cambiar en **Ajustes → Atajos de teclado**: clic en una tecla para cambiarla, `+` para añadir otra, `Supr` para quitarla. Los de fábrica:

| Tecla | Acción |
|---|---|
| `Espacio` · `K` | Reproducir / pausar |
| `←` `→` | ∓5 s (exacto) |
| `Mayús` + `←` `→` | ∓1 s |
| `Ctrl` + `←` `→` | ∓1 min |
| `J` · `L` | ∓10 s |
| `,` · `.` | Fotograma anterior / siguiente |
| `↑` `↓` · rueda | Volumen |
| `M` | Silenciar |
| `F` · `Intro` · `F11` · doble clic | Pantalla completa (`Esc` para salir) |
| `0` … `9` | Ir al 0 %…90 % |
| `Inicio` | Volver al principio |
| `R` · `Mayús+R` | Girar el vídeo 90° a la derecha / izquierda (también en el menú) |
| `Re Pág` · `Av Pág` (o `Mayús+P` · `Mayús+N`) | Vídeo anterior / siguiente de la carpeta |
| `[` `]` · `Retroceso` | Velocidad −/+ · normal |
| `C` · `V` | Cambiar / ocultar subtítulos |
| `A` | Cambiar pista de audio |
| `S` | Captura (Imágenes › Vidnamic) |
| `Ctrl+O` · `Ctrl+,` | Abrir vídeo · Ajustes |
| `Q` · `Ctrl+W` | Salir recordando la posición |

## Ajustes

![Ajustes](docs/ajustes.png)

Clic derecho → **Ajustes…** (o `Ctrl+,`). Todo se aplica al momento y se guarda en `%APPDATA%\Vidnamic\config.ini`:

- **Apariencia**: vista previa en vivo de la barra, tema (Vidnamic negro y amarillo, Fluent, Minimal, Cine, OLED, Neón), estilo de barra, color de acento, opacidad, esquinas, grosor de la barra de progreso y duración de las animaciones.
- **Controles**: mostrarlos al mover el ratón o solo al bajarlo, mantenerlos u ocultarlos en pausa, tiempo hasta ocultar, tiempo restante, botones fotograma a fotograma, miniaturas (fotograma exacto) y su tamaño.
- **Atajos de teclado**: todos editables, con *Restablecer*.
- **Reproducción**: búsqueda precisa, fluidez alta (interpolación) y recordar posición.
- **General**: hacer Vidnamic el reproductor predeterminado. El botón asigna todos los formatos y comprueba cuántos acepta Windows. Las versiones recientes de Windows 11 protegen esta asignación (*UserChoiceLatest*) y ninguna app puede completarla en silencio: en ese caso Vidnamic abre su ficha en *Configuración*, donde basta un clic en **Establecer como predeterminado** para todos los formatos a la vez. También versión y actualizaciones.

**Formatos**: todo lo que reproduce FFmpeg, incluidos los vídeos del iPhone (HEVC/H.265 en .mov), con decodificación por hardware y sin necesitar la extensión HEVC de Microsoft. El instalador registra 36 extensiones (mp4, mkv, mov, qt, hevc, h265, webm, avi, ts, m2ts…).

![Temas de la barra](docs/temas.png)

## Rendimiento

- El vídeo va por la vía más rápida (decodificación por hardware y D3D11 en su propia ventana). La barra es una ventana aparte que Windows compone encima, así que dibujarla nunca frena el vídeo.
- La barra solo se redibuja cuando cambia algo visible (un segundo del contador, un píxel de la barra de progreso, el ratón encima de un botón), no en cada fotograma.
- Aparecer y ocultar solo cambian la opacidad y la posición de la ventana, sin volver a pintar.
- La fuente se carga en segundo plano; la ventana aparece antes de tocar el disco.
- `video-sync=display-resample` sincroniza el vídeo con el refresco de la pantalla para que no dé tirones.
- Al arrastrar la barra solo hay un salto en vuelo: el siguiente sale cuando mpv ya ha pintado el fotograma del anterior, así cada posición es exacta y no se acumulan saltos atrasados (ni parpadeos).
- Las miniaturas las genera un segundo libmpv sin ventana ni audio en otro hilo, a 320 px, saltando a fotogramas clave; se arranca la primera vez que pasas por la barra.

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
