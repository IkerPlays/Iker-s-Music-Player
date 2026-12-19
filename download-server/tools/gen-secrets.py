"""Genera las claves del servidor de descargas. Uso: python gen-secrets.py"""
import secrets

for name in ("API_KEYS", "BRIDGE_SECRET", "REGISTER_KEY"):
    print(f"{name}={secrets.token_urlsafe(32)}")
