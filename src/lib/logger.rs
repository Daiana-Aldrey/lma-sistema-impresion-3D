use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;


// con derive le pido que cree traits:
/// con clone y copy el compilador ahorra espacio y evito pasar ownership
/// con partialeq y eq puedo comparar los niveles de log
/// partialord y ord hace que el orden haga que sean mayores. 
/// Error > Warn > Info > Debug > Trace
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LogLevel {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

/// convierto el LogLevel en un string para controlar el formato 

impl LogLevel {
    fn as_str(&self) -> &'static str {
        match self {
            LogLevel::Trace => "TRACE",
            LogLevel::Debug => "DEBUG",
            LogLevel::Info  => "INFO",
            LogLevel::Warn  => "WARN",
            LogLevel::Error => "ERROR",
        }
    }
}

/// SINGLETON THREAD SAFE
/// elegí oncelock porque puedo crearlo ni bien arranca el programa.
/// capaz mas adelante cambie a lazylock porque vamos a tener los parametros de entrada
static LOGGER_INSTANCE: OnceLock<Logger> = OnceLock::new();

pub struct Logger {
    level: LogLevel,
}

impl Logger {
    // inicializacion del logger --- se llama una sola vez al inicio
    pub fn init(level: LogLevel, file_path: Option<&str>) {

        let logger = Logger { level, file_output };
        let _ = LOGGER_INSTANCE.set(logger);
    }

    pub fn log(level: LogLevel, message: &str) {
        if let Some(logger) = LOGGER_INSTANCE.get() {
            // Filtrar mensajes por debajo del nivel configurado
            if level < logger.level {
                return;
            }

            let timestamp = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);

            // formato e impresion por consola

            let formatted = format!("[{}] [{}] {}\n", timestamp, level.as_str(), message);

            print!("{}", formatted);

        }
    }
}
