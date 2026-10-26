use chrono::{DateTime, NaiveTime, Utc, Weekday};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TimeRange {
    Absoluto {
        inicio: DateTime<Utc>,
        fin: DateTime<Utc>,
    },
    #[allow(dead_code)]
    SemanalRecurrente {
        dia: Weekday,
        hora_inicio: NaiveTime,
        hora_fin: NaiveTime,
    },
}

impl TimeRange {
    pub fn se_solapa(&self, otro: &Self) -> bool {
        match (self, otro) {
            (
                TimeRange::Absoluto {
                    inicio: i1,
                    fin: f1,
                },
                TimeRange::Absoluto {
                    inicio: i2,
                    fin: f2,
                },
            ) => i1 < f2 && i2 < f1,

            (
                TimeRange::SemanalRecurrente {
                    dia: d1,
                    hora_inicio: i1,
                    hora_fin: f1,
                },
                TimeRange::SemanalRecurrente {
                    dia: d2,
                    hora_inicio: i2,
                    hora_fin: f2,
                },
            ) => d1 == d2 && i1 < f2 && i2 < f1,

            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn test_solapamiento_absoluto_positivo() {
        let i1 = Utc.with_ymd_and_hms(2026, 10, 22, 10, 0, 0).unwrap();
        let f1 = Utc.with_ymd_and_hms(2026, 10, 22, 12, 0, 0).unwrap();
        let r1 = TimeRange::Absoluto {
            inicio: i1,
            fin: f1,
        };

        let i2 = Utc.with_ymd_and_hms(2026, 10, 22, 11, 0, 0).unwrap();
        let f2 = Utc.with_ymd_and_hms(2026, 10, 22, 13, 0, 0).unwrap();
        let r2 = TimeRange::Absoluto {
            inicio: i2,
            fin: f2,
        };

        assert!(r1.se_solapa(&r2));
    }

    #[test]
    fn test_solapamiento_consecutivo_falso() {
        let i1 = Utc.with_ymd_and_hms(2026, 10, 22, 10, 0, 0).unwrap();
        let f1 = Utc.with_ymd_and_hms(2026, 10, 22, 12, 0, 0).unwrap();
        let r1 = TimeRange::Absoluto {
            inicio: i1,
            fin: f1,
        };

        let i3 = Utc.with_ymd_and_hms(2026, 10, 22, 12, 0, 0).unwrap();
        let f3 = Utc.with_ymd_and_hms(2026, 10, 22, 14, 0, 0).unwrap();
        let r3 = TimeRange::Absoluto {
            inicio: i3,
            fin: f3,
        };

        assert!(!r1.se_solapa(&r3));
    }
}
