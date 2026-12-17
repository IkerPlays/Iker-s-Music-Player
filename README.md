# Iker's Music Player 🎵

Reproductor de música para **Windows, Linux y Android** (móvil y tablet), al estilo Samsung Music, con letras sincronizadas automáticas.

**Descargar:** [última release](https://github.com/IkerPlays/Iker-s-Music-Player/releases/latest)

## Qué hace
- Canciones, álbumes, artistas, carpetas, favoritas, listas, recientes y más reproducidas, búsqueda y cola.
- **Letras sincronizadas**: se buscan solas en segundo plano ([LRCLIB](https://lrclib.net)), con modo karaoke, ajuste de desfase, búsqueda manual, edición y soporte de `.lrc`.
- **USB**: en PC se detecta al conectarlo. En Android, pulsa «Permitir acceso» la primera vez (OTG).
- **Android**: suena en segundo plano, con notificación, pantalla de bloqueo y botones de los auriculares.
- Ecualizador, temporizador para dormir, temas, color según la carátula, visualizador, modo vinilo y animaciones.
- **Autoactualizador** desde las releases de GitHub.

En Android, un `.lrc` junto a la canción se lee en las carpetas o USB que añadas con «+», no en «Este dispositivo» (límite del sistema).

## Releases automáticas
Cada push a `main` compila todo y publica la versión `MAYOR.MENOR.N` (MAYOR.MENOR salen de `package.json`).

## Firma de Android (una sola vez)
Android solo deja actualizar una app si la versión nueva lleva **la misma firma**.
En GitHub: *Settings → Secrets and variables → Actions → New repository secret*, y crea:

| Secreto | Valor |
|---|---|
| `ANDROID_KEYSTORE_BASE64` | tu keystore `.jks` en base64 |
| `ANDROID_KEYSTORE_PASSWORD` | su contraseña |

(alias de la clave: `iker`). Después: *Actions → Compilar y publicar → Run workflow*.
Guarda una copia de la clave y **no la subas al repo**.

## Desarrollo
```bash
npm install
npm start          # app de escritorio
npm test
npm run android:apk   # necesita Android SDK y Java 21
```

| Carpeta | Contenido |
|---|---|
| `app/` | interfaz compartida (HTML, CSS, JS) |
| `desktop/` | Electron: escaneo, USB, actualizador |
| `android/` | Capacitor + reproducción nativa con Media3 |
| `.github/workflows/` | compilación y releases |

© Iker's Studio
