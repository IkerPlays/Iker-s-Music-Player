//! Cola de reproducción con aleatorio y repetición.

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

impl Repeat {
    pub fn cycle(self) -> Self {
        match self {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        }
    }
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Queue {
    /// Orden real de reproducción (identificadores de canciones).
    items: Vec<String>,
    /// Orden original, para poder quitar el aleatorio.
    original: Vec<String>,
    pos: usize,
    pub shuffle: bool,
    pub repeat: Repeat,
    seed: u64,
}

impl Queue {
    pub fn set(&mut self, ids: Vec<String>, start: usize) {
        self.pos = start.min(ids.len().saturating_sub(1));
        self.original = ids.clone();
        self.items = ids;
        if self.shuffle {
            self.apply_shuffle();
        }
    }

    pub fn items(&self) -> &[String] {
        &self.items
    }

    pub fn pos(&self) -> usize {
        self.pos
    }

    pub fn current(&self) -> Option<&str> {
        self.items.get(self.pos).map(String::as_str)
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Avanza. `auto` indica que la canción terminó sola.
    /// Devuelve `None` cuando la reproducción debe detenerse.
    pub fn next(&mut self, auto: bool) -> Option<&str> {
        if self.items.is_empty() {
            return None;
        }
        if auto && self.repeat == Repeat::One {
            return self.current();
        }
        if self.pos + 1 < self.items.len() {
            self.pos += 1;
        } else if self.repeat == Repeat::Off && auto {
            return None;
        } else {
            self.pos = 0;
        }
        self.current()
    }

    pub fn prev(&mut self) -> Option<&str> {
        if self.items.is_empty() {
            return None;
        }
        self.pos = if self.pos > 0 {
            self.pos - 1
        } else if self.repeat == Repeat::All {
            self.items.len() - 1
        } else {
            0
        };
        self.current()
    }

    pub fn jump(&mut self, index: usize) -> Option<&str> {
        if index >= self.items.len() {
            return None;
        }
        self.pos = index;
        self.current()
    }

    pub fn set_shuffle(&mut self, on: bool) {
        if on == self.shuffle {
            return;
        }
        self.shuffle = on;
        if on {
            self.apply_shuffle();
        } else if let Some(current) = self.current().map(str::to_owned) {
            self.items = self.original.clone();
            self.pos = self.items.iter().position(|i| *i == current).unwrap_or(0);
        }
    }

    fn apply_shuffle(&mut self) {
        if self.items.len() < 2 {
            return;
        }
        let current = self.items.remove(self.pos);
        if self.seed == 0 {
            self.seed = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(1)
                | 1;
        }
        for i in (1..self.items.len()).rev() {
            // xorshift64: suficiente para barajar canciones.
            self.seed ^= self.seed << 13;
            self.seed ^= self.seed >> 7;
            self.seed ^= self.seed << 17;
            self.items.swap(i, (self.seed % (i as u64 + 1)) as usize);
        }
        self.items.insert(0, current);
        self.pos = 0;
    }

    pub fn play_next(&mut self, id: String) {
        let at = if self.items.is_empty() { 0 } else { self.pos + 1 };
        self.items.insert(at, id.clone());
        self.original.push(id);
    }

    pub fn add(&mut self, id: String) {
        self.items.push(id.clone());
        self.original.push(id);
    }

    pub fn remove(&mut self, index: usize) {
        if index >= self.items.len() || index == self.pos {
            return;
        }
        let id = self.items.remove(index);
        if let Some(i) = self.original.iter().position(|x| *x == id) {
            self.original.remove(i);
        }
        if index < self.pos {
            self.pos -= 1;
        }
    }

    /// Quita canciones que ya no existen (p. ej. al sacar el USB).
    pub fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        let before = self.items.iter().take(self.pos).filter(|i| keep(i)).count();
        self.items.retain(|i| keep(i));
        self.original.retain(|i| keep(i));
        self.pos = before.min(self.items.len().saturating_sub(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(n: usize) -> Queue {
        let mut q = Queue::default();
        q.set((0..n).map(|i| i.to_string()).collect(), 0);
        q
    }

    #[test]
    fn vaciar_la_cola_de_atras_hacia_delante_deja_solo_la_que_suena() {
        let mut a = q(6);
        a.set((0..6).map(|i| i.to_string()).collect(), 3);
        for i in (0..6).rev().filter(|&i| i != 3) {
            a.remove(i);
        }
        assert_eq!(a.items(), ["3"]);
        assert_eq!(a.pos(), 0);
    }

    #[test]
    fn stops_at_end_without_repeat_but_manual_next_wraps() {
        let mut a = q(2);
        assert_eq!(a.next(true), Some("1"));
        assert_eq!(a.next(true), None);
        assert_eq!(a.next(false), Some("0"));
    }

    #[test]
    fn repeat_one_only_on_auto() {
        let mut a = q(3);
        a.repeat = Repeat::One;
        assert_eq!(a.next(true), Some("0"));
        assert_eq!(a.next(false), Some("1"));
    }

    #[test]
    fn shuffle_keeps_current_and_can_be_undone() {
        let mut a = q(50);
        a.jump(7);
        a.set_shuffle(true);
        assert_eq!(a.current(), Some("7"));
        assert_eq!(a.items().len(), 50);
        a.set_shuffle(false);
        assert_eq!(a.pos(), 7);
    }

    #[test]
    fn retain_keeps_position() {
        let mut a = q(5);
        a.jump(3);
        a.retain(|i| i != "1");
        assert_eq!(a.current(), Some("3"));
    }

    /// Mezcla operaciones al azar y comprueba que la cola nunca se corrompe.
    #[test]
    fn random_operations_keep_invariants() {
        let mut rng = 0x9E37_79B9_7F4A_7C15u64;
        let mut rand = move |n: usize| {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            (rng % n.max(1) as u64) as usize
        };
        for round in 0..200 {
            let mut q = Queue { shuffle: round % 2 == 0, ..Default::default() };
            q.set((0..rand(12)).map(|i| format!("s{i}")).collect(), rand(14));
            let mut next_id = 100;
            for _ in 0..60 {
                match rand(10) {
                    0 => { q.next(rand(2) == 0); }
                    1 => { q.prev(); }
                    2 => { q.jump(rand(15)); }
                    3 => q.set_shuffle(rand(2) == 0),
                    4 => { q.play_next(format!("n{next_id}")); next_id += 1; }
                    5 => { q.add(format!("n{next_id}")); next_id += 1; }
                    6 => q.remove(rand(15)),
                    7 => { let m = rand(3) + 2; q.retain(|i| i.len() % m != 0); }
                    8 => q.repeat = q.repeat.cycle(),
                    _ => { let n = rand(8); q.set((0..n).map(|i| format!("t{i}")).collect(), rand(9)); }
                }
                if q.is_empty() {
                    assert_eq!(q.current(), None);
                } else {
                    assert!(q.pos() < q.items().len(), "pos fuera de rango");
                    assert!(q.current().is_some());
                }
                let mut a: Vec<_> = q.items().to_vec();
                let mut b: Vec<_> = q.original.clone();
                a.sort();
                b.sort();
                assert_eq!(a, b, "items y orden original deben tener las mismas canciones");
            }
        }
    }
}
