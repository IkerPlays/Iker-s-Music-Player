//! Prueba real del instalador del paquete de importación: descarga, verifica y ejecuta `--version`.
use ikers_music::importer::Tools;
use std::process::Command;

fn main() {
    let dir = std::env::temp_dir().join("ikers-probe-import");
    let _ = std::fs::remove_dir_all(&dir);
    let tools = Tools::new(&dir);
    let mut last = -1;
    let r = tools.install(&mut |p| {
        let pct = (p * 10.0) as i32;
        if pct != last {
            last = pct;
            eprintln!("descargado {}%", pct * 10);
        }
    });
    println!("install: {r:?} listo={}", tools.ready());
    if r.is_ok() {
        for (t, arg) in [("spotdl", "--version"), ("yubal", "version"), ("ffmpeg", "-version"), ("deno", "--version"), ("cloudflared", "--version"), ("ikers-bridge", "--help"), ("spotsearch", "")] {
            let out = Command::new(tools.exe(t)).arg(arg).output().expect("ejecutar");
            println!("{t}: {}", String::from_utf8_lossy(&out.stdout).lines().next().unwrap_or("?"));
        }
    }
    tools.remove();
}
