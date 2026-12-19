//! Máquina de estados del servidor: APAGADO → ARRANCANDO → ENCENDIDO → APAGÁNDOSE → APAGADO.

use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Offline,
    Starting,
    Online,
    Stopping,
}

impl Phase {
    /// Número para la interfaz: 0 apagado (rojo), 1 arrancando (amarillo), 2 encendido (verde), 3 apagándose (amarillo).
    pub fn code(self) -> i32 {
        match self {
            Phase::Offline => 0,
            Phase::Starting => 1,
            Phase::Online => 2,
            Phase::Stopping => 3,
        }
    }
}

#[derive(Debug)]
pub struct Machine {
    phase: Phase,
    online_since: Option<Instant>,
}

impl Default for Machine {
    fn default() -> Self {
        Machine { phase: Phase::Offline, online_since: None }
    }
}

impl Machine {
    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn begin_start(&mut self) -> Result<(), &'static str> {
        match self.phase {
            Phase::Offline => {
                self.phase = Phase::Starting;
                Ok(())
            }
            Phase::Stopping => Err("El servidor se está apagando; espera a que termine."),
            _ => Err("El servidor ya está en marcha."),
        }
    }

    pub fn mark_online(&mut self) -> bool {
        if self.phase == Phase::Starting {
            self.phase = Phase::Online;
            self.online_since = Some(Instant::now());
            true
        } else {
            false
        }
    }

    /// `false` si ya estaba apagado o apagándose (parar dos veces no hace nada).
    pub fn begin_stop(&mut self) -> bool {
        match self.phase {
            Phase::Offline | Phase::Stopping => false,
            _ => {
                self.phase = Phase::Stopping;
                true
            }
        }
    }

    pub fn mark_offline(&mut self) {
        self.phase = Phase::Offline;
        self.online_since = None;
    }

    pub fn uptime(&self) -> Option<Duration> {
        self.online_since.map(|t| t.elapsed())
    }

    /// Cada cuánto consultar el estado. Apagado, arrancando o apagándose: nunca (no hay sondeo).
    pub fn poll_interval(&self, busy: bool) -> Option<Duration> {
        (self.phase == Phase::Online).then(|| Duration::from_secs(if busy { 3 } else { 15 }))
    }
}

pub fn format_uptime(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 {
        format!("{} h {} min", s / 3600, s % 3600 / 60)
    } else if s >= 60 {
        format!("{} min {} s", s / 60, s % 60)
    } else {
        format!("{s} s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn happy_path_and_double_stop() {
        let mut m = Machine::default();
        assert_eq!(m.phase(), Phase::Offline);
        assert!(!m.begin_stop(), "apagado no se apaga");
        assert!(m.begin_start().is_ok());
        assert!(m.begin_start().is_err(), "no se arranca dos veces");
        assert!(m.mark_online());
        assert!(!m.mark_online());
        assert!(m.uptime().is_some());
        assert!(m.begin_stop());
        assert!(!m.begin_stop());
        assert!(m.begin_start().is_err(), "no se arranca mientras se apaga");
        m.mark_offline();
        assert_eq!((m.phase(), m.uptime()), (Phase::Offline, None));
    }

    #[test]
    fn no_polling_unless_online() {
        let mut m = Machine::default();
        assert_eq!(m.poll_interval(true), None);
        m.begin_start().unwrap();
        assert_eq!(m.poll_interval(true), None);
        m.mark_online();
        assert_eq!(m.poll_interval(true), Some(Duration::from_secs(3)));
        assert_eq!(m.poll_interval(false), Some(Duration::from_secs(15)));
        m.begin_stop();
        assert_eq!(m.poll_interval(true), None);
        m.mark_offline();
        assert_eq!(m.poll_interval(true), None);
    }

    #[test]
    fn uptime_text() {
        assert_eq!(format_uptime(Duration::from_secs(5)), "5 s");
        assert_eq!(format_uptime(Duration::from_secs(125)), "2 min 5 s");
        assert_eq!(format_uptime(Duration::from_secs(7500)), "2 h 5 min");
    }
}
