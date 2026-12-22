//! Règles des souvenirs.

/// Saillance à partir de laquelle un événement devient un souvenir.
pub const MEMORY_THRESHOLD: f64 = 0.15;

const RECALL_HALF_LIFE_DAYS: f64 = 30.0;
const DAY_MS: f64 = 86_400_000.0;

/// Ordre de rappel : la saillance, affaiblie par l'âge du souvenir.
pub fn recall_score(salience: f64, age_ms: i64) -> f64 {
    let age_days = age_ms.max(0) as f64 / DAY_MS;
    salience * libm::exp2(-age_days / RECALL_HALF_LIFE_DAYS)
}

/// Date UTC au format RFC 3339, à la seconde près.
pub fn iso_date(at_ms: i64) -> String {
    time::OffsetDateTime::from_unix_timestamp(at_ms.div_euclid(1000))
        .ok()
        .and_then(|date| {
            date.format(&time::format_description::well_known::Rfc3339)
                .ok()
        })
        .unwrap_or_else(|| format!("{at_ms} ms"))
}

#[cfg(test)]
mod tests {
    use super::iso_date;

    #[test]
    fn dates_are_written_in_utc() {
        assert_eq!(iso_date(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso_date(1_798_000_000_999), "2026-12-23T04:26:40Z");
        assert_eq!(iso_date(i64::MAX), format!("{} ms", i64::MAX));
    }
}
