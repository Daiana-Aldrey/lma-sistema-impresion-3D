//! Funciones para mostrar datos en pantalla. No dependen del navegador,
//! así que se pueden testear con `cargo test`.

/// Un MB acá son 1024 × 1024 bytes, igual que el límite de 50 MB del backend.
const BYTES_PER_MB: f64 = 1024.0 * 1024.0;

/// El tamaño en MB con un decimal, por ejemplo "23.8 MB".
pub fn megabytes(size_bytes: i64) -> String {
    format!("{:.1} MB", size_bytes as f64 / BYTES_PER_MB)
}

/// Recorta un texto largo a `max_chars` caracteres y le agrega "…".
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
}
