# Iker's Music Player

Reproductor de música nativo, escrito en Rust, para Windows, Linux y Android (Iker's Studio).

- Música del dispositivo, carpetas y memorias USB.
- Letras sincronizadas que se buscan solas (LRCLIB, iTunes, NetEase y, opcionalmente, tu servidor [Lyrica](https://github.com/Wilooper/Lyrica)).
- Sigue sonando en segundo plano.
- Ecualizador, temporizador, favoritas, cola.
- Actualizaciones: canal estable automático y devbuilds opcionales.

## Publicar una versión

Cambia `VERSION` en `main` (`1.1.0` = estable, `1.2.0-dev.1` = devbuild) y escribe las novedades en `CHANGELOG.md`.
La compilación crea la release sola.

Para que el APK se pueda actualizar, el repositorio necesita los secretos `ANDROID_KEYSTORE_BASE64` y `ANDROID_KEYSTORE_PASSWORD`.

## Compilar

```sh
cargo run --release      # PC
cargo test --lib
```

En Linux hacen falta `libasound2-dev libdbus-1-dev libfontconfig-dev libxkbcommon-dev cmake`.
Android: `cargo ndk -t arm64-v8a -P 26 -o android/app/src/main/jniLibs build --release --lib` y luego `cd android && ./gradlew assembleRelease`.

## Licencia

MIT. La interfaz usa [Slint](https://slint.dev) (licencia sin regalías, con atribución).
