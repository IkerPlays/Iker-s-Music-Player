#!/data/data/com.termux/files/usr/bin/sh
# INICIAR: el servidor solo existe mientras este script está en marcha. Ctrl+C o parar.sh lo apaga todo.
# No hay reconexión automática ni arranque con el sistema.
DIR="$HOME/.ikers-server"
[ -f "$DIR/config.env" ] || { echo "Falta $DIR/config.env (ejecuta instalar.sh primero)"; exit 1; }
if pgrep -f "$DIR/server.py" >/dev/null 2>&1; then
  echo "Ya hay un servidor en marcha. Usa parar.sh antes de iniciarlo de nuevo."; exit 1
fi
set -a
. "$DIR/config.env"
set +a
LOCAL_TOKEN="$(head -c 24 /dev/urandom | od -An -tx1 | tr -d ' \n')"
export LOCAL_TOKEN
export SPOTDL_EXTRA="${SPOTDL_EXTRA:---yt-dlp-args '--js-runtimes node'}"
export TOOLS_DIR="$DIR/herramientas"
export LOG_FILE="$DIR/servidor.log"
mkdir -p "$TOOLS_DIR"
export DOWNLOAD_DIR="${DOWNLOAD_DIR:-$HOME/Music/Importadas}"
command -v termux-wake-lock >/dev/null 2>&1 && termux-wake-lock
trap 'command -v termux-wake-unlock >/dev/null 2>&1 && termux-wake-unlock' EXIT
echo "Arrancando el servidor… espera a ver ENCENDIDO (puede tardar uno o dos minutos)."
python "$DIR/server.py"
echo "Servidor apagado."
