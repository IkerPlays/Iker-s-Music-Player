#!/data/data/com.termux/files/usr/bin/sh
# Instala el servidor de descargas de Iker's Music Player en Termux (Android).
# Uso (una sola vez):  curl -fsSL https://raw.githubusercontent.com/IkerPlays/Iker-s-Music-Player/main/download-server/termux/instalar.sh | sh
set -e
RAW="https://raw.githubusercontent.com/IkerPlays/Iker-s-Music-Player/main/download-server"
DIR="$HOME/.ikers-server"

echo "==> Paquetes de Termux (python, ffmpeg, cloudflared, nodejs)"
pkg update -y
pkg install -y python ffmpeg cloudflared nodejs curl
# Repositorio de la comunidad con ruedas ya compiladas (si falla, spotDL se compilará más despacio)
pkg install -y tur-repo || echo "(no se pudo añadir tur-repo; se seguirá sin él)"

echo "==> spotDL (con ruedas ya compiladas para no compilar Rust)"
pip install --extra-index-url https://termux-user-repository.github.io/pypi/ --prefer-binary spotdl yt-dlp

echo "==> Puente del servidor"
mkdir -p "$DIR"
curl -fsSL "$RAW/local/server.py" -o "$DIR/server.py"
curl -fsSL "$RAW/termux/iniciar.sh" -o "$DIR/iniciar.sh"
curl -fsSL "$RAW/termux/parar.sh" -o "$DIR/parar.sh"
chmod +x "$DIR/iniciar.sh" "$DIR/parar.sh"

if [ ! -f "$DIR/config.env" ]; then
  cat > "$DIR/config.env" <<'CFG'
# Rellena estos tres valores (los mismos que en Netlify). No subas este archivo a ningún sitio.
NETLIFY_URL=https://TU-SITIO.netlify.app
BRIDGE_SECRET=
REGISTER_KEY=
# Dónde se guardan las canciones descargadas (opcional)
# DOWNLOAD_DIR=/data/data/com.termux/files/home/storage/shared/Music/Importadas
# Cookies de YouTube en formato Netscape, si YouTube bloquea (opcional)
# COOKIES_FILE=/data/data/com.termux/files/home/cookies.txt
CFG
  chmod 600 "$DIR/config.env"
fi

# Accesos directos para Termux:Widget (opcional)
mkdir -p "$HOME/.shortcuts"
ln -sf "$DIR/iniciar.sh" "$HOME/.shortcuts/INICIAR-servidor"
ln -sf "$DIR/parar.sh" "$HOME/.shortcuts/PARAR-servidor"

echo
echo "Listo. Ahora:"
echo "  1) nano $DIR/config.env   (pon NETLIFY_URL, BRIDGE_SECRET y REGISTER_KEY)"
echo "  2) sh $DIR/iniciar.sh     (INICIAR)   y   sh $DIR/parar.sh  (PARAR)"
echo "Lee download-server/termux/LEEME.md para los ajustes de Android (procesos hijos y batería)."
