//! Funciones para mostrar datos en pantalla. No dependen del navegador,
//! así que se pueden testear con `cargo test`.

use crate::calendar::CalendarDate;

/// Un MB acá son 1024 × 1024 bytes, igual que el límite de 50 MB del backend.
const BYTES_PER_MB: f64 = 1024.0 * 1024.0;

/// Convierte un timestamp UTC de SQLite (`"AAAA-MM-DD HH:MM:SS"`) a hora de Argentina (UTC-3).
pub fn utc_to_utc_minus_3(timestamp: &str) -> String {
    let trimmed = timestamp.trim();
    let Some((date_part, time_part)) = trimmed.split_once(' ').or_else(|| trimmed.split_once('T'))
    else {
        return trimmed.to_string();
    };
    let Some(date) = CalendarDate::parse(date_part) else {
        return trimmed.to_string();
    };
    let mut parts = time_part.splitn(3, ':');
    let (Some(hour), Some(minute), Some(second)) = (
        parts.next().and_then(|s| s.parse::<u32>().ok()),
        parts.next().and_then(|s| s.parse::<u32>().ok()),
        parts.next().and_then(|s| s.parse::<u32>().ok()),
    ) else {
        return trimmed.to_string();
    };
    if hour >= 24 || minute >= 60 || second >= 60 {
        return trimmed.to_string();
    }
    let (local_date, local_hour) = if hour >= 3 {
        (date, hour - 3)
    } else {
        (date.add_days(-1), hour + 21)
    };
    format!(
        "{} {:02}:{:02}:{:02} (UTC-3)",
        local_date.iso(),
        local_hour,
        minute,
        second
    )
}

pub fn megabytes(size_bytes: i64) -> String {
    format!("{:.1} MB", size_bytes as f64 / BYTES_PER_MB)
}

/// Cuenta caracteres y no bytes, para no cortar una letra con tilde por la mitad.
pub fn shorten(text: &str, max_chars: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let cut: String = text.chars().take(max_chars).collect();
    format!("{}…", cut.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_megabytes() {
        assert_eq!(megabytes(24991484), "23.8 MB");
        assert_eq!(megabytes(0), "0.0 MB");
        assert_eq!(megabytes(1024 * 1024), "1.0 MB");
        assert_eq!(megabytes(50 * 1024 * 1024), "50.0 MB");
    }

    #[test]
    fn test_shorten_short_text_stays_the_same() {
        assert_eq!(
            shorten("el modelo no es válido", 200),
            "el modelo no es válido"
        );
        assert_eq!(shorten("  con espacios \n", 200), "con espacios");
    }

    #[test]
    fn test_shorten_long_text() {
        let long = "a".repeat(500);
        let short = shorten(&long, 200);
        assert_eq!(short.chars().count(), 201);
        assert!(short.ends_with('…'));
    }

    #[test]
    fn test_shorten_counts_characters_not_bytes() {
        assert_eq!(shorten("ñandú", 3), "ñan…");
        assert_eq!(shorten("ñandú", 5), "ñandú");
    }

    #[test]
    fn test_utc_to_utc_minus_3() {
        assert_eq!(
            utc_to_utc_minus_3("2026-11-18 12:47:17"),
            "2026-11-18 09:47:17 (UTC-3)"
        );
        assert_eq!(
            utc_to_utc_minus_3("2026-03-01 01:15:00"),
            "2026-02-28 22:15:00 (UTC-3)"
        );
        assert_eq!(utc_to_utc_minus_3("invalido"), "invalido");
    }
}
