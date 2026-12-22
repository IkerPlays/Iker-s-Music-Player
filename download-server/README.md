# Servidor de descargas de Iker's Music Player

Tres piezas:

| Pieza | Dónde vive | Qué hace |
|---|---|---|
| Reproductor (Rust) | tu PC | Botones INICIAR / DETENER, crea trabajos, importa las canciones |
| API pública (`netlify/`) | Netlify Functions | Intermediario con API key. **Nunca** ejecuta spotDL ni Yubal |
| Puente (`local/server.py`) | tu PC con Windows 11 | Ejecuta spotDL, Yubal y FFmpeg; se abre al mundo por Cloudflare Tunnel |

Regla de oro: tu PC solo ofrece el servicio mientras pulsas INICIAR. Al pulsar DETENER (o cerrar la app) el puente, el túnel y todas las herramientas se cierran y no existe ninguna reconexión automática. No arranca con Windows.

## Paso a paso

### 1. Crear el repositorio (una vez)
La carpeta `download-server/` es autosuficiente. Para tenerla en su propio repo:
```
git subtree split -P download-server -b solo-servidor
git push https://github.com/TU_USUARIO/ikers-download-server.git solo-servidor:main
```
(o copia la carpeta a un repo nuevo).

### 2. Generar las 3 claves
```
python download-server/tools/gen-secrets.py
```
Te da `API_KEYS`, `BRIDGE_SECRET` y `REGISTER_KEY`. Guárdalas; **no las subas a GitHub**.

### 3. Publicar la API en Netlify
1. Netlify → *Add new site → Import from Git* → elige tu repo.
2. *Base directory*: `download-server/netlify` (si es un repo solo del servidor, `netlify`). Build command vacío; publish `public`.
3. *Site configuration → Environment variables*, crea: `API_KEYS`, `BRIDGE_SECRET`, `REGISTER_KEY` (los valores del paso 2).
4. Despliega. Tu dirección será `https://TU-SITIO.netlify.app`. Prueba: `https://TU-SITIO.netlify.app/api/health` debe responder 401 (pide clave) y con la clave `{"ok":true,"server":"offline"}`.

### 4. En tu PC con Windows 11
No instales Python, spotDL ni FFmpeg a mano: la app descarga un paquete verificado (spotDL, Yubal, FFmpeg, deno, el puente y cloudflared).
1. Abre el reproductor → **Playlists → Importar → Instalar herramientas** (una sola vez).
2. **Ajustes → Servidor de descargas → Conexión**: pega la dirección de Netlify, la API key, el `BRIDGE_SECRET` y el `REGISTER_KEY`.
3. Pulsa **INICIAR SERVIDOR**. Pasa por: puente → túnel → comprobación → registro en Netlify → ENCENDIDO (punto verde).
4. Pega la dirección de una playlist de Spotify o YouTube Music (pública unos minutos) y pulsa *Descargar y añadir a la biblioteca*. Al terminar se crea la playlist en la app.
5. Cuando acabes: **DETENER SERVIDOR** (punto rojo). Netlify pasa a OFFLINE y responde 503.

Si YouTube pide iniciar sesión: exporta un `cookies.txt` y pon su ruta en Ajustes → «Servidor de descargas» (campo de cookies) o en *Importar playlist → cookies*.

### 5. Usar la API desde otros sitios
Cabecera `Authorization: Bearer TU_API_KEY`.

| Método | Ruta | |
|---|---|---|
| POST | `/api/download/spotify` `{"url":"…"}` | crea trabajo |
| POST | `/api/download/youtube-music` | idem |
| GET | `/api/jobs/:id` | estado, progreso, archivos |
| DELETE | `/api/jobs/:id` | cancelar |
| GET | `/api/jobs/:id/file?index=N` | una canción (máx. 20 MB por límite de Netlify) |
| GET | `/api/search/spotify?q=texto` | busca canciones en Spotify (hasta 15 resultados con id, título, artista, duración y enlace) |
| GET | `/api/health`, `/api/server/status` | estado |

Con el PC apagado: `503 {"status":"offline","error":"Download server is currently offline"}`.

## Seguridad
- API key en cada petición; secretos solo en variables de entorno de Netlify y en los ajustes locales de tu PC.
- Netlify ↔ PC: peticiones firmadas con HMAC-SHA256 (marca de tiempo + nonce, no se pueden repetir).
- Ningún puerto abierto en Windows: el puente escucha solo en 127.0.0.1 y sale por Cloudflare Tunnel.
- Solo se aceptan direcciones de Spotify / YouTube Music validadas; no se ejecuta ningún comando arbitrario.
- Máximo 2 descargas a la vez y cola limitada; los MP3 se sirven por trozos de 64 KB.

## Pruebas
```
cd download-server/local   && python -m unittest -v
cd download-server/netlify && npm test
```

## Límites honestos
- La URL del túnel gratuito cambia en cada INICIAR (por eso el puente la registra en Netlify).
- YouTube puede bloquear descargas sin cookies, incluso en casa.
- Probado en Linux y con herramientas simuladas; en Windows real falta tu primera prueba.


## Usarlo desde la 3DS

En la 3DS abre la pestaña **Bajar**:

1. Pon la dirección de Netlify y la API key (se guardan en `sdmc:/3ds/IkersMusic/download.cfg`; también puedes copiar ese archivo a mano con `url=https://TU-SITIO.netlify.app` y `key=TU_CLAVE`).
2. Enciende el servidor en el PC (botón INICIAR) y pulsa «Comprobar el servidor».
3. «Buscar canción en Spotify» muestra hasta 15 resultados; tocar una la mete en la cola y se baja de una en una a `Descargas/` dentro de tu carpeta de música.
4. «Bajar playlist o álbum (enlace)» baja canción a canción y crea una playlist con ellas.
5. En la pestaña **Listas** creas y borras playlists; el botón **+** de cada canción la añade a una, y dentro de una playlist **−** la quita.

Si el PC está apagado la 3DS lo dice («servidor apagado») y no reintenta sola.

## Usarlo desde Android o desde otro PC

No hace falta instalar nada más: en Ajustes aparece «Descargas desde tu servidor» (en PC, dentro de «Servidor de descargas»). Pon la dirección de Netlify y la API key, busca una canción o pega un enlace y pulsa «Bajar». Las canciones se bajan de una en una desde tu PC (que tiene que estar en INICIAR) y en Android quedan en Música/Iker's Music Player. Si quieres que una amiga lo use, dale una API key propia (`API_KEYS` admite varias separadas por comas) y así puedes quitársela sin afectarte.

## Android (Termux)
También puede alojarse en una tablet o móvil Android con Termux: ver `termux/LEEME.md` (experimental).
