use chrono::{Datelike, DateTime, Duration, NaiveTime, Timelike, Utc, Weekday};

pub fn esta_en_horario_atencion(fecha_hora: &DateTime<Utc>) -> bool {
    let hora = fecha_hora.time();

    let inicio_l_m_j = NaiveTime::from_hms_opt(13, 0, 0).unwrap();
    let fin_l_m_j = NaiveTime::from_hms_opt(22, 0, 0).unwrap();

    let inicio_m_v = NaiveTime::from_hms_opt(14, 0, 0).unwrap();
    let fin_m_v = NaiveTime::from_hms_opt(20, 0, 0).unwrap();

    match fecha_hora.weekday() {
        Weekday::Mon | Weekday::Wed | Weekday::Thu => hora >= inicio_l_m_j && hora <= fin_l_m_j,
        Weekday::Tue | Weekday::Fri => hora >= inicio_m_v && hora <= fin_m_v,
        Weekday::Sat | Weekday::Sun => false,
    }
}

pub fn proximo_horario_atencion(fecha_hora: &DateTime<Utc>) -> DateTime<Utc> {
    let mut actual = *fecha_hora;

    loop {
        let hora = actual.time();
        let dia = actual.weekday();

        match dia {
            Weekday::Mon | Weekday::Wed | Weekday::Thu => {
                let inicio = NaiveTime::from_hms_opt(13, 0, 0).unwrap();
                let fin = NaiveTime::from_hms_opt(22, 0, 0).unwrap();
                if hora < inicio {
                    return actual.with_hour(13).unwrap().with_minute(0).unwrap().with_second(0).unwrap();
                } else if hora <= fin {
                    return actual;
                }
            }
            Weekday::Tue | Weekday::Fri => {
                let inicio = NaiveTime::from_hms_opt(14, 0, 0).unwrap();
                let fin = NaiveTime::from_hms_opt(20, 0, 0).unwrap();
                if hora < inicio {
                    return actual.with_hour(14).unwrap().with_minute(0).unwrap().with_second(0).unwrap();
                } else if hora <= fin {
                    return actual;
                }
            }
            Weekday::Sat | Weekday::Sun => {}
        }

        actual = (actual + Duration::days(1))
            .date_naive()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc();
    }
}

pub fn excede_corte_sabado(_inicio: &DateTime<Utc>, fin: &DateTime<Utc>) -> bool {
    let limite_sabado = NaiveTime::from_hms_opt(12, 0, 0).unwrap();
    
    // Si el fin cae un sábado después de las 12:00 PM o cae en domingo
    match fin.weekday() {
        Weekday::Sat => fin.time() > limite_sabado,
        Weekday::Sun => true,
        _ => false,
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn test_lunes_apertura() {
        let fecha = Utc.with_ymd_and_hms(2026, 10, 26, 13, 0, 0).unwrap();
        assert!(esta_en_horario_atencion(&fecha));
    }

    #[test]
    fn test_lunes_antes_de_apertura() {
        let fecha = Utc.with_ymd_and_hms(2026, 10, 26, 12, 59, 59).unwrap();
        assert!(!esta_en_horario_atencion(&fecha));
    }

    #[test]
    fn test_domingo_cerrado() {
        let fecha = Utc.with_ymd_and_hms(2026, 10, 25, 15, 0, 0).unwrap();
        assert!(!esta_en_horario_atencion(&fecha));
    }
}