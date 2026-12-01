//! Débit et temps restant, calculés uniquement à partir d'octets réellement mesurés.

const WINDOW_MS: u64 = 15_000;

pub struct Stats {
    total: u64,
    best: u64,
    samples: Vec<(u64, u64)>, // (instant en ms, octets)
}

pub struct Measure {
    pub bytes: u64,
    /// Secondes restantes ; None tant que le débit n'est pas connu.
    pub remaining: Option<f64>,
}

impl Stats {
    pub fn new(total: u64) -> Self {
        Self {
            total,
            best: 0,
            samples: Vec::new(),
        }
    }

    pub fn update(&mut self, now: u64, bytes: u64) -> Measure {
        self.best = self.best.max(bytes.min(self.total));
        self.samples.push((now, self.best));
        while self.samples.len() > 2 && self.samples[1].0 + WINDOW_MS <= now {
            self.samples.remove(0);
        }
        let first = self.samples.iter().find(|s| s.1 > 0).copied();
        let speed = match first {
            Some((t, b)) if now >= t + 2000 && self.best > b => {
                Some((self.best - b) as f64 * 1000.0 / (now - t) as f64)
            }
            _ => None,
        };
        Measure {
            bytes: self.best,
            remaining: speed.map(|s| (self.total - self.best) as f64 / s),
        }
    }
}

pub fn format_duration(seconds: f64) -> String {
    let s = seconds.max(0.0).round() as u64;
    if s < 60 {
        format!("{s} s")
    } else if s < 3600 {
        format!("{} min {:02} s", s / 60, s % 60)
    } else {
        format!("{} h {:02}", s / 3600, (s % 3600) / 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durees() {
        assert_eq!(format_duration(42.4), "42 s");
        assert_eq!(format_duration(125.0), "2 min 05 s");
        assert_eq!(format_duration(3720.0), "1 h 02");
    }

    #[test]
    fn temps_restant_apres_deux_secondes() {
        let mut s = Stats::new(1000);
        assert!(s.update(0, 0).remaining.is_none());
        assert!(s.update(1000, 100).remaining.is_none());
        let m = s.update(3100, 300);
        assert_eq!(m.bytes, 300);
        // 200 octets en 2,1 s → 700 restants ≈ 7,35 s
        assert!((m.remaining.unwrap() - 7.35).abs() < 0.01);
    }
}
