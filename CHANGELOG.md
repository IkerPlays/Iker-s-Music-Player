Devbuild 1.1.1-dev.8 (prueba, no se instala sola salvo que actives las devbuilds).

- Arreglado: el aviso de actualización se salía de la pantalla cuando las notas eran largas y no se veían los botones. Ahora las notas tienen su propia zona con scroll.
- Reconocimiento por el sonido (AcoustID) activado para todos con la clave de la app. Si el nombre del archivo no da con la canción, se identifica por su huella de audio. Puedes poner tu propia clave en Ajustes.
- La huella de audio también se usa cuando hay varias canciones distintas con el mismo título (por ejemplo varias «Random») y no se sabe cuál es.
- Nuevo: botón de orden en las listas (original, título, artista, recientes). Se recuerda.
- Nuevo: renombrar playlists (dentro de la playlist, escribe el nombre nuevo y pulsa Renombrar).
- Reconocimiento por el sonido para archivos recortados (niveles de Geometry Dash, trozos de vídeo): si la canción original dura más que tu archivo, se prueban varias duraciones hasta dar con ella.
- La app recuerda tu biblioteca: al abrirla la lista sale al instante y solo se leen las etiquetas de los archivos nuevos o cambiados (menos disco y menos espera en PC y Android).
- Las letras guardadas con la detección anterior se buscan otra vez (así «Random» y otros títulos mal emparejados se corrigen). Lo que ajustaste a mano se conserva.
- «1 canción» y «1 playlist» en singular.
- Letra: nuevo botón «Reconocer por el sonido» (dentro de Buscar). Identifica la canción escuchando el audio y busca su letra; si no lo consigue, hace la búsqueda normal.
- Si el archivo no dice el artista y la letra encontrada es de un artista que no aparece en el nombre, se comprueba por el sonido que sea la canción correcta.
- Orden de las listas con etiquetas más cortas (Original, Por título, Por artista, Recientes).
- Reconocimiento por el sonido: corregido que un resultado de AcoustID sin datos impedía usar el siguiente. La huella del audio coincide con la de referencia de Chromaprint (error de bits 0,7 %).
- Si la app falla, el motivo queda apuntado en errores.log (carpeta de datos de la app) para poder revisarlo.
- Animación: al cambiar de sección (Canciones, Favoritas, Playlists…) o abrir un álbum/artista, el contenido entra con un fundido suave (se respeta el ajuste «Animaciones»).
- Letras, más nombres entendidos: números de pista («05»), álbum en medio («Artista - Álbum - 05 - Título»), créditos como «(Dir. by …)», el sufijo «_v8» de algunas webs de descarga, «Spotify»/«YouTube» como trozo sobrante y el artista repetido al final del título. También en la 3DS.
