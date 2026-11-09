//! Datos que los slicers dejan escritos en comentarios dentro del G-code.

/// La duración estimada de la impresión, en minutos, si el G-code la trae.
///
/// Reconoce los formatos más comunes:
/// - PrusaSlicer / OrcaSlicer: `; estimated printing time (normal mode) = 1d 2h 3m 4s`
/// - Cura: `;TIME:5025` (en segundos)
pub fn estimated_minutes(gcode: &str) -> Option<f64> {
    gcode.lines().find_map(|line| {
        let comment = line.trim().strip_prefix(';')?.trim();
        if let Some(seconds) = comment.strip_prefix("TIME:") {
            return seconds.trim().parse::<f64>().ok().map(|seconds| seconds / 60.0);
        }
        let (key, value) = comment.split_once('=')?;
        if key.trim().starts_with("estimated printing time") {
            parse_duration(value)
        } else {
            None
        }
    })
}

/// Lee duraciones como "1d 2h 3m 4s" o "45m 10s" y las pasa a minutos.
fn parse_duration(text: &str) -> Option<f64> {
    let mut minutes = 0.0;
    let mut found = false;
    for part in text.split_whitespace() {
        let unit = part.chars().last()?;
        let number: f64 = part[..part.len() - unit.len_utf8()].parse().ok()?;
        minutes += match unit {
            'd' => number * 24.0 * 60.0,
            'h' => number * 60.0,
            'm' => number,
            's' => number / 60.0,
            _ => return None,
        };
        found = true;
    }
    found.then_some(minutes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_prusaslicer_estimate() {
        let gcode = "G1 X10\n; filament used [mm] = 1200\n\
                     ; estimated printing time (normal mode) = 1h 23m 30s\n\
                     ; estimated printing time (silent mode) = 1h 30m 0s\n";
        assert_eq!(estimated_minutes(gcode), Some(83.5));
        assert_eq!(
            estimated_minutes("; estimated printing time (normal mode) = 1d 0h 0m 0s"),
            Some(1440.0)
        );
    }

    #[test]
    fn test_cura_estimate() {
        assert_eq!(estimated_minutes(";FLAVOR:Marlin\n;TIME:5400\nG28\n"), Some(90.0));
    }

    #[test]
    fn test_without_estimate() {
        assert_eq!(estimated_minutes("G28\nG1 X10 ; TIME:no es un comentario de tiempo\n"), None);
        assert_eq!(estimated_minutes("; estimated printing time (normal mode) = pronto"), None);
        assert_eq!(estimated_minutes(""), None);
    }
}
