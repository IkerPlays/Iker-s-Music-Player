# Servidor de descargas en una tablet o móvil Android (Termux)

Es **experimental**: probado solo con herramientas simuladas en Linux. Pensado para tabletas como la Galaxy Tab S10 FE.
El servidor funciona igual que en el PC: solo existe mientras tú lo inicias, y al pararlo no queda nada abierto ni se reconecta solo.

## Qué necesitas
- Termux instalado desde **F-Droid** o desde las **releases de GitHub** (no de Google Play: es un fork distinto). Si quieres accesos directos, también Termux:Widget del mismo origen.
- La API de Netlify ya desplegada y tus tres claves (`NETLIFY_URL`, `BRIDGE_SECRET`, `REGISTER_KEY`), igual que para el PC.

## Instalar (una vez)
En Termux:
```
curl -fsSL https://raw.githubusercontent.com/IkerPlays/Iker-s-Music-Player/main/download-server/termux/instalar.sh | sh
nano ~/.ikers-server/config.env      # pon NETLIFY_URL, BRIDGE_SECRET y REGISTER_KEY
termux-setup-storage                 # permite guardar en la carpeta Música del móvil
```

## Usar
- **INICIAR**: `sh ~/.ikers-server/iniciar.sh` (o el acceso directo «INICIAR-servidor» de Termux:Widget). Espera a ver `ENCENDIDO`.
- **PARAR**: `Ctrl+C` en esa sesión, o `sh ~/.ikers-server/parar.sh`.
- Si algo falla, mira el registro: `tail -n 40 ~/.ikers-server/servidor.log` (solo contiene estados y errores, nunca claves).
- Las canciones se guardan en `DOWNLOAD_DIR` (por defecto `~/Music/Importadas`).

## Ajustes de Android imprescindibles
1. **Procesos hijos** (si no, Android mata spotDL a media descarga con `signal 9`): en Android 14 o superior, Ajustes → Opciones de desarrollador → «Disable child process restrictions» (en Samsung busca «child process» o «procesos secundarios»). En Android 12 y 13 hace falta un comando por ADB (`settings put global settings_enable_monitor_phantom_procs false`).
2. **Batería**: Ajustes → Aplicaciones → Termux → Batería → «Sin restricciones».
3. Con la tablet siempre enchufada, limita la carga al 80-85 % (Ajustes → Batería → Protección de batería) para cuidar la batería.
4. `iniciar.sh` ya pide el *wake lock* de Termux para que la CPU no se duerma con la pantalla apagada. Aun así, algunas versiones de Android siguen matando procesos largos; si pasa, mantén Termux abierto en una ventana.

## Limitaciones conocidas
- **Yubal no se instala**: las listas de YouTube Music se rechazan con un mensaje claro. Spotify sí funciona (spotDL).
- yt-dlp necesita un motor JavaScript para YouTube: se usa **Node** (`--js-runtimes node`, ya configurado en `SPOTDL_EXTRA`; la opción `--yt-dlp-args` existe en spotDL 4.6.0 y la acepta yt-dlp 2026.12). Deno no corre en Termux.
- Si YouTube bloquea, hace falta un `cookies.txt` (`COOKIES_FILE` en `config.env`).
- La dirección del túnel cambia cada vez que inicias el servidor (es normal).
- Si `pip` tarda mucho o falla compilando Rust/pydantic, instala de nuevo con `pip install --prefer-binary` o usa el instalador comunitario de spotDL para Termux.
