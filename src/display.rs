use std::collections::BTreeMap;
use std::io::{self, Write};
use std::sync::Mutex;

const WIDTH: usize = 78;

/// Une ligne de progression réécrite sur place, partagée par toutes les tâches.
pub struct Display {
    total: usize,
    live: bool,
    active: Mutex<BTreeMap<usize, String>>,
}

impl Display {
    pub fn new(total: usize, live: bool) -> Self {
        Display {
            total,
            live,
            active: Mutex::new(BTreeMap::new()),
        }
    }

    pub fn update(&self, index: usize, status: String) {
        let mut active = self.active.lock().unwrap();
        if active.get(&index) != Some(&status) {
            active.insert(index, status);
            self.draw(&active);
        }
    }

    pub fn finish(&self, index: usize) {
        let mut active = self.active.lock().unwrap();
        active.remove(&index);
        self.draw(&active);
    }

    /// Affiche une ligne définitive au-dessus de la progression.
    pub fn line(&self, text: &str) {
        let active = self.active.lock().unwrap();
        self.clear();
        println!("{text}");
        self.draw(&active);
    }

    fn clear(&self) {
        if self.live {
            print!("\r{:WIDTH$}\r", "");
        }
    }

    fn draw(&self, active: &BTreeMap<usize, String>) {
        if !self.live {
            return;
        }
        self.clear();
        print!("{}", render(active, self.total));
        let _ = io::stdout().flush();
    }
}

fn render(active: &BTreeMap<usize, String>, total: usize) -> String {
    active
        .iter()
        .map(|(i, s)| format!("[{}/{total}] {s}", i + 1))
        .collect::<Vec<_>>()
        .join("  ")
        .chars()
        .take(WIDTH)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_fits_one_line() {
        let active = (0..20).map(|i| (i, "téléchargement 50 %".into())).collect();
        let text = render(&active, 20);
        assert!(text.starts_with("[1/20] téléchargement 50 %  [2/20]"));
        assert_eq!(text.chars().count(), WIDTH);
    }
}
