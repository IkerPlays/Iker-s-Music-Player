#!/data/data/com.termux/files/usr/bin/sh
# PARAR: apaga el puente, el túnel y las descargas en curso. Después no queda nada abierto.
DIR="$HOME/.ikers-server"
pkill -TERM -f "$DIR/server.py" 2>/dev/null
for i in 1 2 3 4 5 6; do
  pgrep -f "$DIR/server.py" >/dev/null 2>&1 || break
  sleep 1
done
pkill -KILL -f "$DIR/server.py" 2>/dev/null
pkill -KILL -f "cloudflared tunnel .*--url http://127.0.0.1" 2>/dev/null
command -v termux-wake-unlock >/dev/null 2>&1 && termux-wake-unlock
echo "Servidor parado."
