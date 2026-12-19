"""Busca canciones en Spotify con el mismo cliente que usa spotDL (sin credenciales de usuario).

Uso: spotsearch "texto a buscar"  ->  imprime una lista JSON: id, title, artist, album, duration_ms.
"""
import json
import sys


def main() -> int:
    if sys.argv[1:] == ["--selftest"]:
        # Solo comprueba que todo lo necesario quedó dentro del binario (sin red).
        from spotdl.utils.config import DEFAULT_CONFIG
        from spotdl.utils.spotify import SpotifyClient  # noqa: F401

        print("ok" if DEFAULT_CONFIG.get("client_id") else "sin client_id")
        return 0
    query = " ".join(sys.argv[1:]).strip()
    if not query or len(query) > 100:
        print("[]")
        return 2
    from spotdl.utils.config import DEFAULT_CONFIG
    from spotdl.utils.spotify import SpotifyClient

    SpotifyClient.init(
        client_id=DEFAULT_CONFIG["client_id"],
        client_secret=DEFAULT_CONFIG["client_secret"],
        user_auth=False,
        no_cache=True,
        headless=True,
    )
    raw = SpotifyClient().search(query)
    out = []
    for t in (raw or {}).get("tracks", {}).get("items", []):
        album = t.get("album") or {}
        out.append({
            "id": t.get("id") or t.get("track_id") or "",
            "title": t.get("name", ""),
            "artist": ", ".join(a.get("name", "") for a in t.get("artists", []) if a.get("name")),
            "album": album.get("name", "") if isinstance(album, dict) else "",
            "duration_ms": t.get("duration_ms", 0),
        })
    sys.stdout.reconfigure(encoding="utf-8")
    print(json.dumps(out, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    sys.exit(main())
