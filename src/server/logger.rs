use std::sync::OnceLock;
use chrono::Utc;


// con derive le pido que cree traits:
/// con clone y copy el compilador ahorra espacio y evito pasar ownership
/// con partialeq y eq puedo comparar los niveles de log
/// partialord y ord hace que el orden haga que sean mayores. 
/// Error > Warn > Info > Debug > Trace
#[allow(dead_code)]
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
    pub fn init(level: LogLevel) {

        let logger = Logger {level};
        let _ = LOGGER_INSTANCE.set(logger);
    }

    pub fn log(level: LogLevel, message: &str) {
        if let Some(logger) = LOGGER_INSTANCE.get() {
            // Filtrar mensajes por debajo del nivel configurado
            if level < logger.level {
                return;
            }

            let timestamp = Utc::now().format("%Y-%m-%d %H:%M:%S UTC");
               
            // formato e impresion por consola

            let formatted = format!("[{}] [{}] {}\n", timestamp, level.as_str(), message);

            if level >= LogLevel::Error {
                eprint!("{}", formatted);
            } else {
                print!("{}", formatted);
            }
        } else {
            // En caso de que no se llame init()
            println!("[{}] {}", level.as_str(), message);
        }
    }
}

pub fn log_info(message: & str) {
    Logger::log(LogLevel::Info, message);
}

pub fn log_error(message: & str) {
    Logger::log(LogLevel::Error, message);
}