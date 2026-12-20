//! Lanza y apaga el puente local (un proceso hijo). Sin shell: programa y argumentos van separados.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const EXE: &str = if cfg!(windows) { ".exe" } else { "" };

#[derive(Clone, Debug)]
pub struct Launch {
    pub program: PathBuf,
    pub args: Vec<OsString>,
}

/// Dónde está el puente: `ikers-bridge` dentro del paquete de herramientas. Con `IKERS_BRIDGE_SCRIPT`
/// (para desarrollar) se lanza ese `server.py` con Python.
pub fn find_launch(tools_dir: &Path) -> Result<Launch, String> {
    if let Some(script) = std::env::var_os("IKERS_BRIDGE_SCRIPT") {
        let python = std::env::var_os("IKERS_PYTHON").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(if cfg!(windows) { "python" } else { "python3" }));
        return Ok(Launch { program: python, args: vec!["-u".into(), script] });
    }
    let exe = tools_dir.join(format!("ikers-bridge{EXE}"));
    if exe.is_file() {
        Ok(Launch { program: exe, args: Vec::new() })
    } else {
        Err("Falta el puente del servidor de descargas. Abre «Importar playlist» y pulsa «Actualizar herramientas».".into())
    }
}

pub struct Bridge {
    child: Child,
    pub port: u16,
    tail: Arc<Mutex<VecDeque<String>>>,
}

fn command(launch: &Launch, env: &[(String, String)]) -> Command {
    let mut c = Command::new(&launch.program);
    c.args(&launch.args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    // El entorno de la app puede traer variables del empaquetado (AppImage) que rompen a los hijos.
    for k in ["LD_PRELOAD", "PYTHONHOME", "PYTHONPATH"] {
        c.env_remove(k);
    }
    match std::env::var_os("LD_LIBRARY_PATH_ORIG") {
        Some(v) => c.env("LD_LIBRARY_PATH", v),
        None => c.env_remove("LD_LIBRARY_PATH"),
    };
    for (k, v) in env {
        c.env(k, v);
    }
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000);
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut c, 0);
    c
}

/// Arranca el puente y espera a que diga en qué puerto escucha (`PORT=n` en su salida).
pub fn spawn(launch: &Launch, env: &[(String, String)], timeout: Duration) -> Result<Bridge, String> {
    let mut cmd = command(launch, env);
    cmd.arg("--parent-pid").arg(std::process::id().to_string());
    let mut child = cmd.spawn().map_err(|e| format!("No se pudo iniciar el puente: {e}"))?;
    let tail = Arc::new(Mutex::new(VecDeque::new()));
    let (tx, rx) = channel::<u16>();
    if let Some(out) = child.stdout.take() {
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if let Some(p) = line.strip_prefix("PORT=").and_then(|p| p.trim().parse().ok()) {
                    let _ = tx.send(p);
                }
            }
        });
    }
    if let Some(err) = child.stderr.take() {
        let tail = tail.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(err).lines().map_while(Result::ok) {
                let mut t = tail.lock().unwrap_or_else(|e| e.into_inner());
                if t.len() >= 20 {
                    t.pop_front();
                }
                t.push_back(line.chars().take(300).collect());
            }
        });
    }
    let mut bridge = Bridge { child, port: 0, tail };
    let end = Instant::now() + timeout;
    loop {
        match rx.recv_timeout(Duration::from_millis(250)) {
            Ok(port) => {
                bridge.port = port;
                return Ok(bridge);
            }
            Err(RecvTimeoutError::Disconnected) => {
                std::thread::sleep(Duration::from_millis(200)); // deja leer el final de stderr
                let why = bridge.stderr_tail();
                bridge.kill_tree();
                return Err(if why.is_empty() { "El puente se cerró nada más arrancar.".into() } else { format!("El puente no arrancó: {why}") });
            }
            Err(RecvTimeoutError::Timeout) => {
                if bridge.exited() || Instant::now() > end {
                    let why = bridge.stderr_tail();
                    bridge.kill_tree();
                    return Err(format!("El puente no respondió a tiempo. {why}").trim().to_string());
                }
            }
        }
    }
}

impl Bridge {
    /// Un puente «vacío» (proceso ya terminado) para poder mover el verdadero fuera de una referencia.
    pub fn detached() -> Bridge {
        #[cfg(windows)]
        let mut c = Command::new("cmd");
        #[cfg(windows)]
        c.args(["/C", "exit"]);
        #[cfg(not(windows))]
        let mut c = Command::new("true");
        let mut child = c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().expect("lanzar un proceso trivial");
        let _ = child.wait();
        Bridge { child, port: 0, tail: Arc::default() }
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    pub fn exited(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }

    /// Espera a que el proceso termine solo. `true` si ya no existe.
    pub fn wait(&mut self, timeout: Duration) -> bool {
        let end = Instant::now() + timeout;
        while !self.exited() {
            if Instant::now() > end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        true
    }

    pub fn stderr_tail(&self) -> String {
        self.tail.lock().unwrap_or_else(|e| e.into_inner()).iter().rev().take(3).rev().cloned().collect::<Vec<_>>().join(" | ")
    }

    /// Mata al puente y a todo lo que lanzó (túnel y herramientas). Devuelve `true` si ya no queda nada.
    pub fn kill_tree(&mut self) -> bool {
        let pid = self.child.id();
        #[cfg(windows)]
        {
            let mut c = Command::new("taskkill");
            c.args(["/PID", &pid.to_string(), "/T", "/F"]).stdout(Stdio::null()).stderr(Stdio::null());
            std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000);
            let _ = c.status();
        }
        #[cfg(unix)]
        {
            let _ = Command::new("kill").args(["-KILL", "--", &format!("-{pid}")]).stdout(Stdio::null()).stderr(Stdio::null()).status();
        }
        let _ = self.child.kill();
        self.wait(Duration::from_secs(5))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn sh(body: &str) -> Launch {
        Launch { program: "sh".into(), args: vec!["-c".into(), body.into(), "x".into()] }
    }

    #[cfg(unix)]
    #[test]
    fn reads_port_and_kills_whole_tree() {
        let dir = std::env::temp_dir().join(format!("pm-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let pidfile = dir.join("child.pid");
        // El hijo (sleep) lo lanza el «puente»: al matar el árbol tiene que desaparecer también.
        let body = format!("sleep 300 & echo $! > {}; echo PORT=4321; wait", pidfile.display());
        let mut b = spawn(&sh(&body), &[], Duration::from_secs(10)).unwrap();
        assert_eq!(b.port, 4321);
        assert!(!b.exited());
        std::thread::sleep(Duration::from_millis(300));
        let child: u32 = std::fs::read_to_string(&pidfile).unwrap().trim().parse().unwrap();
        assert!(Path::new(&format!("/proc/{child}")).exists());
        assert!(b.kill_tree());
        std::thread::sleep(Duration::from_millis(300));
        // Un proceso muerto que nadie ha recogido aún (zombi) cuenta como desaparecido.
        let alive = std::fs::read_to_string(format!("/proc/{child}/stat")).map(|s| !s.rsplit(") ").next().unwrap_or("").starts_with('Z')).unwrap_or(false);
        assert!(!alive, "el hijo del puente sigue vivo");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn reports_early_exit_with_stderr() {
        let e = spawn(&sh("echo 'falta la clave' >&2; exit 2"), &[], Duration::from_secs(10)).err().unwrap();
        assert!(e.contains("falta la clave"), "{e}");
    }

    #[cfg(unix)]
    #[test]
    fn times_out_when_no_port() {
        let t = Instant::now();
        let e = spawn(&sh("sleep 60"), &[], Duration::from_millis(800)).err().unwrap();
        assert!(e.contains("a tiempo"));
        assert!(t.elapsed() < Duration::from_secs(8));
    }

    #[test]
    fn missing_bridge_is_explained() {
        std::env::remove_var("IKERS_BRIDGE_SCRIPT");
        let e = find_launch(Path::new("/no/existe")).unwrap_err();
        assert!(e.contains("puente"));
    }
}
