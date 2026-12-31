# Iker's Music Player

Reproductor de música nativo, escrito en Rust, para Windows, Linux, Android y Nintendo 3DS homebrew (Iker's Studio).

- Música del dispositivo, carpetas y memorias USB.
- Letras sincronizadas que se buscan solas (LRCLIB, iTunes, NetEase y, opcionalmente, tu servidor [Lyrica](https://github.com/Wilooper/Lyrica)). Entienden nombres de descargas de YouTube (ID `[xxxx]`, sello, película, `_` como separador), versiones recortadas y títulos genéricos (decide la duración y, si hay varias canciones con el mismo título, el audio).
- Reconocimiento por el sonido con [AcoustID](https://acoustid.org): viene activado con la clave de la app; si el nombre del archivo no da con la canción, se identifica por su huella de audio y se busca con el nombre verdadero. Puedes poner tu propia clave en Ajustes.
- Sigue sonando en segundo plano.
- Carátulas: si la canción no trae la suya, se busca en Internet (iTunes) y se guarda; se puede desactivar en Ajustes.
- Velocidad de reproducción (0.75×, 1.25×, 1.5× y 2×) con un toque en el reproductor.
- Letras: LRCLIB, Newgrounds (descripción de la canción), NetEase y más. Si una letra no tiene tiempos puedes sincronizarla tú («Sincronizar letra») y subirla a LRCLIB; en PC también puedes guardarla como `.lrc` junto a la canción.
- Repetir un tramo (A–B) y velocidad de reproducción. Tamaño de la letra ajustable, tarjeta «Tu música» con tus más escuchadas y, en Android, saltar silencios.
- Ecualizador, temporizador (15, 30, 60 min o al acabar la canción), favoritas, cola, playlists (crear, renombrar, borrar) y orden de las listas (original, título, artista, recientes, más escuchadas).
- Playlists en M3U: en PC se exportan a `.m3u8` y se abren `.m3u`/`.m3u8` de otros reproductores. La búsqueda de la biblioteca no depende del orden de las palabras.
- Descargas desde tu propio servidor (PC, Android y 3DS): busca en Spotify o pega un enlace. Ver «Servidor de descargas».
- La biblioteca se recuerda entre sesiones: abre al instante y solo relee los archivos que cambian.
- Actualizaciones: canal estable automático y devbuilds opcionales.

## Atajos de teclado (PC)

| Tecla | Acción |
|---|---|
| Espacio | Reproducir / pausar |
| ← / → | Retroceder / avanzar 5 s |
| Ctrl + ← / → | Canción anterior / siguiente |
| ↑ / ↓ | Volumen |
| M | Silenciar |
| S / R | Aleatorio / repetir |
| F | Favorita |
| V | Cambiar la velocidad de reproducción |
| L | Abrir la letra |
| Espacio / Intro / Retroceso | Al sincronizar una letra a mano: marcar la línea / deshacer |
| Ctrl + F | Buscar |
| Esc | Cerrar el panel |

## Importar playlists de Spotify y YouTube Music (PC)

En **Playlists → Importar** pegas la dirección de una playlist, álbum o canción pública. En Spotify se usa
[spotDL](https://github.com/spotdl/spotify-downloader) y en YouTube Music [Yubal](https://github.com/guillevc/yubal),
con ffmpeg y deno. La primera vez la app descarga el «paquete de importación» (release `importer-N`, que compila
`.github/workflows/importer.yml` desde los repositorios oficiales con versiones fijadas en `importer/pins.env`) y
comprueba su SHA-256. Las canciones quedan en `Importadas/` dentro de tu carpeta de música, en MP3.
Para actualizar el paquete: sube el número de `importer/VERSION` y el de `PACK_TAG` en `src/importer.rs`.
Úsalo solo con música a la que tengas derecho y respetando los términos de cada plataforma.

## Servidor de descargas

Un servidor que enciendes tú, a mano, en tu PC (START/STOP en Ajustes) y al que se conectan la app de PC, Android y 3DS a través de una API en Netlify con API key. Guía completa paso a paso en [`download-server/README.md`](download-server/README.md). Con el servidor apagado tu PC no ofrece nada y nada se reconecta solo.

## Nintendo 3DS

Versión aparte escrita en C (carpeta `3ds/`), en `.3dsx` y `.cia`.

- Pon la música en `sd:/Music` (MP3, OGG, Opus, FLAC o WAV; M4A/AAC no).
- Necesita `sd:/3ds/dspfirm.cdc` para el sonido.
- Sigue sonando con la tapa cerrada. No suena en el menú HOME.
- Las actualizaciones estables se descargan solas y se instalan al salir con START.

| Botón | Acción |
|---|---|
| A / B | Reproducir / pausa |
| L / R | Anterior / siguiente |
| ← → | Saltar 10 s |
| X | Buscar (en Canciones) o cambiar de pestaña |
| Y | Favorita / buscar letra otra vez |
| START | Salir |

## Publicar una versión

Cambia `VERSION` en `main` (`1.1.0` = estable, `1.2.0-dev.1` = devbuild) y escribe las novedades en `CHANGELOG.md`.
La compilación crea la release sola.

Para que el APK se pueda actualizar, el repositorio necesita los secretos `ANDROID_KEYSTORE_BASE64` y `ANDROID_KEYSTORE_PASSWORD`.

## Compilar

```sh
cargo run --release      # PC
cargo test --lib
```

En Linux hacen falta `libasound2-dev libdbus-1-dev libfontconfig-dev libxkbcommon-dev cmake`.
Android: `cargo ndk -t arm64-v8a -P 26 -o android/app/src/main/jniLibs build --release --lib` y luego `cd android && ./gradlew assembleRelease`.

## Licencia

MIT. La interfaz usa [Slint](https://slint.dev) (licencia sin regalías, con atribución).
