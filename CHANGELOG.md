Devbuild 1.3.2-dev.21 (prueba, no se instala sola salvo que actives las devbuilds).
- Más pruebas automáticas del formato de letras sincronizadas que se sube a LRCLIB (500 casos aleatorios).
- Reproductor: toca el nombre del artista para ir a sus canciones en la biblioteca.
- Reproductor: toca el tiempo total para ver lo que falta de canción («-1:23»); otro toque vuelve al total.
- Android: Ajustes → Sonido → «Saltar silencios» (salta los silencios largos dentro de las canciones).
- Repetir un tramo (A–B): toca «A–B» bajo la barra de progreso para marcar el inicio, otra vez para el final, y la canción repite ese tramo; un toque más lo quita.
- Pegar la letra: se ignoran los títulos de sección como «[Coro]».
- Ajustes: nueva tarjeta «Tu música» con el total de canciones y horas, cuántas has escuchado y las 5 más escuchadas.
- Ajustes → Letras: «Tamaño de la letra» (Normal, Grande, Enorme).
- Pegar la letra: si lo que pegas ya lleva tiempos (formato LRC, [mm:ss.xx]), se guarda directamente como letra sincronizada.
- Dependencias actualizadas a sus últimas versiones compatibles (35 paquetes); sin vulnerabilidades conocidas.
- Letras: si Newgrounds rechaza a la app (tiene una comprobación anti-bots), la búsqueda automática deja de insistir con él; la búsqueda a mano sí lo vuelve a intentar.
- Temporizador de apagado (PC): Ajustes muestra cuánto falta («Se pausará en 12 min»).
- PC: al sincronizar una letra a mano, Espacio o Intro marcan la línea y Retroceso deshace.
- Sincronizar letra: «Deshacer» vuelve la canción un poco antes de la línea anterior para poder marcar la línea otra vez sin perder el hilo.
- PC: «Guardar .lrc» en la pestaña de letra guarda la letra sincronizada junto a la canción (sin pisar un .lrc que ya exista); otros reproductores la leen y esta app la usa primero.
- Más pruebas del lector de letras de Newgrounds (miles de páginas aleatorias, sin fallos).
- Las listas de canciones ahora muestran también cuánto dura todo («124 canciones · 7 h 32 min»).
- Temporizador de apagado (PC): el volumen baja poco a poco los últimos 15 segundos antes de pausar, y se devuelve al volumen elegido.
- Cola: botón «Vaciar» que deja solo la canción que suena.
- «Buscar» letra: el cuadro de pegar la letra es más bajo y la letra de debajo ya no se sale por encima del reproductor en pantallas pequeñas.
- Letras en descripciones: si la descripción tiene un título «Lyrics», se acepta la letra aunque sean pocas líneas (probado con la descripción real de «Violet Blue»).
- Pegar la letra a mano: en «Buscar» hay un cuadro para pegar la letra (por ejemplo la de la descripción de Newgrounds, que bloquea a las apps con una comprobación anti-bots). Después se puede sincronizar y subir a LRCLIB.
- Buscar letra a mano («Buscar»): ahora también salen los resultados de Newgrounds, todos los que se llamen igual, para que elijas el tuyo (antes se descartaban los que tenían el mismo título pero otro artista).
- Letras de Newgrounds: si LRCLIB no tiene la canción, se mira la descripción de la canción en Newgrounds y, si lleva la letra, se usa (sin tiempos).
- Sincronizar letra: en una letra sin tiempos, «Sincronizar letra» reproduce la canción desde el principio y tú pulsas «Marcar» al empezar cada línea; al acabar queda como letra sincronizada.
- Subir a LRCLIB: las letras que sincronizas tú se pueden subir a LRCLIB con «Subir a LRCLIB».
- Temporizador de apagado «Al acabar la canción»: pausa justo al terminar la que suena (PC y Android).

- PC: la tecla V cambia la velocidad de reproducción.
- Nuevo orden «Más escuchadas» (el botón de orden de las listas): cuenta una escucha cuando oyes al menos 30 segundos o la mitad de la canción.
- Velocidad de reproducción: toca el «1×» del reproductor para pasar a 1.25×, 1.5×, 2× y 0.75×. En PC cambia también el tono (como un disco); en Android se mantiene el tono. Vuelve a 1× al abrir la app.
- Dependencias actualizadas a sus últimas versiones de parche (tokio, smallvec, rustix, thiserror, etc.); sin vulnerabilidades conocidas.
- Servidor de descargas (Netlify): el estado encendido/apagado se lee con consistencia fuerte, para que al pulsar STOP se vea apagado al instante y no hasta 60 s después.
- Al cambiar de canción o marcar favoritas, la lista se actualiza más rápido en bibliotecas grandes (solo se comprueban las marcas, no se reconstruye cada fila).
- Buscar mientras escribes va mucho más rápido en bibliotecas grandes (el texto de cada canción se prepara una sola vez).
- Los avisos largos (errores de descarga, etc.) ahora se leen enteros en dos líneas en vez de cortarse con «…», y con el reproductor a pantalla completa salen arriba para no taparlo.
- PC: la ventana ya no se puede achicar tanto como para que se corte el menú de abajo ni los botones de Playlists.
- Ajustes: el texto de ayuda del campo de cookies ya no se corta en el móvil.
- Herramienta interna para sacar capturas de la interfaz sin abrir la app y revisar textos cortados.
- Nueva prueba automática que lanza miles de textos raros (unicode, rutas, enlaces) contra los lectores de letras, listas y enlaces para asegurar que nunca se cierra la app.
- Servidor local: una lista .m3u con rutas raras ya no puede apuntar fuera de la carpeta de descargas ni a archivos que no sean canciones.
- Android: las copias de seguridad automáticas de Google quedan desactivadas, porque los ajustes guardan la clave del servidor de descargas.
- 3DS: los errores 404, 502 y 504 del servidor ya no dicen «Spotify no respondió» (podían ser otra cosa) y explican qué pasa.
- Instalador de Termux más tolerante.

- Seguridad: librería zip actualizada (6 avisos de seguridad resueltos) y prueba de que el paquete de herramientas no puede escribir fuera de su carpeta.
- La compilación avisa si aparecen vulnerabilidades nuevas en las dependencias.

- Servidor: registro de estados y errores (sin claves) en stderr y, si se pide, en un archivo; en Termux queda en servidor.log.
- Paquete de herramientas nuevo (importer-12): pulsa «Actualizar herramientas» en Importar playlist.

- Servidor de descargas: mensajes de error más claros (dirección de Netlify mal escrita, sin Internet, Netlify caído o demasiadas peticiones).

- Los ajustes (que guardan las claves del servidor) se escriben con permisos solo para su dueño en Linux y Android.

- Servidor de descargas: el puente ya puede correr en Linux/Android (Termux) usando spotDL, FFmpeg y cloudflared del sistema; Yubal pasa a ser opcional ahí. Guía y scripts en download-server/termux (experimental).
- Servidor: escribe ENCENDIDO o el error en su salida para poder seguirlo desde una terminal.
- Paquete de herramientas nuevo (importer-11): pulsa «Actualizar herramientas» en Importar playlist.

- Servidor (PC): el registro de la salida del puente tolera un hilo caído en vez de tumbar la app.

- Ajustes: los títulos de las tarjetas del servidor de descargas ya no van en mayúsculas, igual que el resto de secciones.

- Servidor: si dos personas piden la misma lista a la vez, comparten el mismo trabajo en vez de descargarla dos veces pisándose los archivos.
- Servidor: rechaza nuevas descargas si al disco le quedan menos de 500 MB (configurable con MIN_FREE_MB) y lo explica.
- Servidor: mensajes claros para fallos típicos (Spotify limitando peticiones, lista privada o dirección mala, falta FFmpeg).
- 3DS: mensaje propio para «poco espacio en el servidor».
- Paquete de herramientas nuevo (importer-10): pulsa «Actualizar herramientas» en Importar playlist.

- 3DS: las descargas del servidor van por trozos de 512 KB con reintentos (antes una petición larga la cortaba Netlify a los 10 s) y una canción que falla ya no corta el resto de la playlist.
- Ajustes ilegibles (archivo dañado): se guarda una copia «ajustes.json.bad» antes de que el siguiente guardado los sustituya por los valores por defecto.

- Descargas desde el servidor: los archivos se bajan en segundo plano; mientras tanto puedes buscar, cancelar o comprobar el servidor, y cerrar la app ya no espera a que termine la playlist.
- 3DS: acepta también enlaces cortos de YouTube (youtu.be/…).

- Servidor, Netlify: una búsqueda lenta ya no cuenta como «fallo del túnel» (antes 4 búsquedas lentas seguidas podían marcar el servidor como apagado); devuelve «tardó demasiado» y listo.
- Servidor, Netlify: el reintento de lecturas respeta el límite de 10 s de las funciones de Netlify.
- Servidor, Netlify: un fallo que terminaba tarde (justo al pulsar DETENER/INICIAR) podía pisar el registro nuevo del PC con datos del anterior; ahora solo se anota si sigue siendo el mismo registro.
- Descargas: trozos de 512 KB (bajan bien incluso con poca subida en el PC del servidor).
- Enlaces cortos de YouTube (youtu.be/…) aceptados en la app, el puente y Netlify.
- Puente: calienta la herramienta de búsqueda al arrancar (la primera búsqueda ya no tarda) y no deja conexiones colgadas tras un cuerpo demasiado grande.
- Paquete de herramientas nuevo (importer-9): pulsa «Actualizar herramientas» en Importar playlist.

- Descargas desde el servidor: los archivos se bajan por trozos de 1 MB (cabecera Range). Cada trozo se reintenta hasta 5 veces y, si la red se corta a mitad, la canción continúa donde iba en vez de fallar («Software caused connection abort», «Peer disconnected»). Los GET de seguimiento se reintentan una vez.
- Si alguna canción de una playlist no baja ni con reintentos, se guardan las demás y la app dice cuántas faltan; antes una sola canción fallida cancelaba toda la playlist.
- Los mensajes de red dicen «Se cortó la conexión con el servidor (…)».
- Paquete de herramientas nuevo (importer-8) y API de Netlify con soporte de Range: pulsa «Actualizar herramientas» en Importar playlist.

- API de Netlify: un fallo suelto del túnel (timeout o 502 puntual) ya no marca el servidor como apagado; hace falta una racha de 4 fallos seguidos, y las lecturas (GET) se reintentan una vez. Antes, un solo fallo dejaba la API en «offline» aunque tu PC siguiera encendido.

- Servidor de descargas: el túnel de Cloudflare usa HTTP/2 (TCP) en vez de QUIC (UDP), que muchas redes bloquean, y el registro en Netlify se reintenta hasta 8 veces si Netlify aún no llega al túnel.
- Paquete de herramientas nuevo (importer-7): pulsa «Actualizar herramientas» en Importar playlist.

- Servidor de descargas: si el DNS de tu PC no resuelve todavía la dirección del túnel (error getaddrinfo 11001), ya no se aborta el arranque; la comprobación la hace Netlify desde fuera y espera hasta 30 s.
- Paquete de herramientas nuevo (importer-6): pulsa «Actualizar herramientas» en Importar playlist.

- Servidor de descargas: mientras arranca, la app dice en qué paso va (comprobando herramientas, abriendo el túnel, registrando en Netlify) y, si falla, indica en cuál. El límite de espera sube de 2 a 5 minutos, porque la primera vez Windows escanea las herramientas y puede tardar.
- Paquete de herramientas nuevo (importer-5): pulsa «Actualizar herramientas» en Importar playlist.

- PC: el panel «Servidor de descargas» tiene ahora el campo de cookies.txt de YouTube (opcional), que antes solo estaba en el diálogo de importar. Sirve cuando YouTube bloquea las descargas.

- Descargas (Android y PC): si cambias la dirección de Netlify o la API key en Ajustes, el cliente usa los datos nuevos enseguida, sin reiniciar la app.

- 3DS: el buscador de canciones también encuentra las palabras en cualquier orden y busca en título, artista y ruta a la vez.

- Arreglo: el buscador de Spotify del servidor de descargas (`spotsearch`) no arrancaba por faltarle dependencias dentro del paquete. Ahora se compila como spotDL y el CI lo comprueba antes de publicar. El paquete de herramientas pasa a la versión 4 (se vuelve a descargar una vez).
- Búsqueda de la biblioteca: ya no importa el orden de las palabras («eilish bad» encuentra «bad guy – Billie Eilish») y también mira el nombre del archivo.

- PC: dentro de una playlist, «Exportar» la guarda como .m3u8 para otros reproductores, y en la lista de playlists «Abrir .m3u» crea una playlist con las canciones del archivo que ya estén en tu biblioteca (avisa de las que faltan).

- PC: en «Servidor de descargas» los campos de conexión van arriba y el buscador debajo, con una explicación de qué claves hacen falta en cada caso.
- 3DS: avisa cuando termina de bajar una o varias canciones.

- 3DS: las descargas ya no pierden canciones puestas en cola mientras se busca u otra baja está en marcha, no se quedan esperando con respuestas raras del servidor, y respetan el formato que manda el servidor.
- Android 8 y 9: ahora la app pide el permiso de escritura que necesita para guardar lo que bajas.

- Android: nueva tarjeta «Descargas desde tu servidor» en Ajustes. Pones la dirección de Netlify y tu API key, buscas canciones en Spotify o pegas el enlace de una canción, álbum o playlist, y se bajan de una en una desde tu PC a la carpeta Música/Iker's Music Player. Hay que tener el servidor encendido en el PC.
- PC: la misma búsqueda de Spotify y el mismo cliente dentro de «Servidor de descargas», también para usar el servidor de otra persona sin encender el tuyo.
- Una canción suelta ya no crea una playlist propia; los álbumes y playlists sí.

- 3DS: nuevas pestañas «Bajar» y «Listas». Busca canciones de Spotify y bájalas una por una, baja playlists o álbumes por enlace desde tu servidor, y crea playlists en la consola (+ / − en cada canción).
- Servidor: nueva búsqueda de Spotify en la API (`/api/search/spotify`) y en el puente local.
- Detección de canciones mejorada: ahora entiende «Track 05 - …», «Pista 3. …» y los separadores y paréntesis de ancho completo; vale en PC y en 3DS.

- Nuevo, solo en PC: «Servidor de descargas» en Ajustes, con los botones INICIAR y DETENER. Al iniciar arranca un puente local (spotDL, Yubal y FFmpeg) y un túnel de Cloudflare, y publica el estado en tu API de Netlify. Al detener, todo se cierra y tu PC queda desconectado; nada se reconecta solo ni arranca con Windows.
- La API de Netlify (carpeta download-server/) protege cada petición con API key, firma las llamadas hacia tu PC y devuelve 503 «offline» cuando el servidor está apagado. Incluye guía paso a paso.
- Las descargas del servidor se importan solas a la biblioteca como playlist.

- Nuevo, solo en PC (Windows y Linux): importar playlists, álbumes y canciones de Spotify y de YouTube Music. En Playlists pulsa «Importar», pega la dirección (la playlist tiene que ser pública o «no listada» mientras se importa) y la app descarga las canciones en MP3 y crea la playlist con su orden.
- Para eso usa spotDL (Spotify) y Yubal (YouTube Music), con ffmpeg y deno. La primera vez la app descarga un paquete con todo (unos 200-250 MB), comprueba su suma de seguridad y ya no hace falta nada más. Se puede borrar desde el mismo panel.
- Si YouTube pide iniciar sesión para bajar el audio, puedes indicar un archivo cookies.txt en el panel (mejor de una cuenta secundaria). La app te avisa con un mensaje claro.
- Las canciones se guardan en la carpeta «Importadas» dentro de tu carpeta de música, y se pueden cancelar a mitad.
