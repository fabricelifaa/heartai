//! Confiance : se gagne lentement, se perd d'un coup.

wit_bindgen::generate!({ path: "../../../wit/emotion.wit" });

struct Trust;

impl Guest for Trust {
    fn evaluate(context: Context) -> Result<f64, String> {
        let event = context.appraisal;
        let signal = 0.6 * event.fairness + 0.3 * event.other_gain + 0.1 * event.goal;
        Ok(if signal >= 0.0 {
            0.25 * signal * (0.5 + context.personality.agreeableness)
        } else {
            // Plus la confiance était forte, plus la trahison pèse.
            1.5 * signal * (0.5 + context.intensity)
        })
    }
}

export!(Trust);
