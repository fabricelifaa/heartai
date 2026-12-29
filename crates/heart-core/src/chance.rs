//! Hasard rejouable : la même graine et le même texte donnent le même nombre.

use std::fmt;

use sha2::{Digest, Sha256};

/// Durée d'une période de l'humeur du moment.
const MOOD_PERIOD_MS: i64 = 21_600_000;
/// Plus grand écart entre l'intensité calculée et l'intensité vue.
const MOOD_AMPLITUDE: f64 = 0.15;

/// Graine d'un cœur. Elle permet de prévoir ses choix : elle n'est jamais
/// montrée au modèle, ni écrite dans un export ou un journal technique.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Seed(pub [u8; 32]);

impl fmt::Debug for Seed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Seed(secret)")
    }
}

impl Seed {
    /// Nombre de l'intervalle [0, 1[ attaché à ce texte.
    fn unit(&self, text: &str) -> f64 {
        let digest = Sha256::new()
            .chain_update(self.0)
            .chain_update(text)
            .finalize();
        let mut first = [0; 8];
        first.copy_from_slice(&digest[..8]);
        // 53 bits : la précision exacte d'un `f64`.
        (u64::from_be_bytes(first) >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Tirage de la décision numéro `seq` du journal.
    pub(crate) fn draw(&self, seq: i64) -> f64 {
        self.unit(&format!("decide:{seq}"))
    }

    /// Intensité vue à l'instant `now_ms` : elle ondule autour de l'intensité
    /// calculée, qui reste seule enregistrée.
    pub(crate) fn seen(
        &self,
        emotion_id: &str,
        intensity: f64,
        unpredictability: f64,
        now_ms: i64,
    ) -> f64 {
        if unpredictability == 0.0 {
            return intensity;
        }
        let period = now_ms.div_euclid(MOOD_PERIOD_MS);
        let f = now_ms.rem_euclid(MOOD_PERIOD_MS) as f64 / MOOD_PERIOD_MS as f64;
        let s = f * f * (3.0 - 2.0 * f);
        let height = |i: i64| 2.0 * self.unit(&format!("mood:{emotion_id}:{i}")) - 1.0;
        let start = height(period);
        let wave = start + (height(period + 1) - start) * s;
        (intensity + MOOD_AMPLITUDE * unpredictability * wave).clamp(0.0, 1.0)
    }
}
