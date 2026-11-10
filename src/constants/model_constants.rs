// Model constants used throughout the project
#![allow(dead_code)]
/// Horario de atención del laboratorio por día, de lunes (0) a domingo (6), como
/// (hora de apertura, hora de cierre). `None` = cerrado. Una impresión tiene que
/// arrancar dentro de este horario (alguien la pone a imprimir a mano), pero puede
/// seguir imprimiendo después del cierre.
pub const LAB_HOURS: [Option<(u32, u32)>; 7] = [
    Some((13, 22)), // lunes
    Some((14, 20)), // martes
    Some((13, 22)), // miércoles
    Some((13, 20)), // jueves
    Some((14, 20)), // viernes
    None,           // sábado
    None,           // domingo
];

/// El planificador sugiere arrancar una impresión como muy tarde estos minutos antes del
/// cierre (con cierre a las 22, a las 21:45), para no demorar a los operadores. A mano se
/// puede arrancar hasta el cierre mismo.
pub const LAST_SUGGESTED_START_MINUTES: i64 = 15;

/// margen de tiempo agregado por el slicer (en minutos)
pub const SLICER_MARGIN_MINUTES: f64 = 30.0;

/// margen adicional de tiempo después de la impresión para enfriado y pos-procesado (en minutos)
pub const POST_PROCESSING_MARGIN_MINUTES: f64 = 30.0;

/// Tiempo total de margen por defecto aplicado a la duración estimada
pub const TOTAL_MARGIN_MINUTES: f64 = SLICER_MARGIN_MINUTES + POST_PROCESSING_MARGIN_MINUTES; // 60.0

/// Duración mínima de un trabajo en minutos (para validaciones)
pub const MIN_JOB_DURATION_MINUTES: f64 = 5.0;

/// Duración máxima de un trabajo en minutos (para validaciones)
pub const MAX_JOB_DURATION_MINUTES: f64 = 1440.0; // 24 horas

/// Día de la semana para el inicio del laboratorio (lunes = 1)
pub const WEEKDAY_START: i32 = 1;

/// Día de la semana de cierre del laboratorio (domingo = 7)
pub const WEEKDAY_END: i32 = 7;

/// Máximo de archivos STL distintos en una solicitud
pub const MAX_FILES_PER_REQUEST: usize = 20;

/// Máximo de copias que se pueden pedir de un mismo archivo
pub const MAX_COPIES_PER_FILE: u32 = 20;
