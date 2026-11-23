//! Worker de envío de correos por SMTP (cliente síncrono de lettre en un hilo std).
//! Las notificaciones se guardan primero en la tabla notifications y
//! este worker las despacha fuera de las transacciones y sin bloquear el servidor HTTP.

use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

use lettre::message::{Mailbox, header::ContentType};
use lettre::transport::smtp::authentication::Credentials;
use lettre::{Message, SmtpTransport, Transport};

use crate::config::{EmailConfig, SmtpTlsMode};
use crate::db::Database;
use crate::models::agenda::PendingNotification;
use crate::utils::{log_error, log_info};

const RETRY_INTERVAL: Duration = Duration::from_secs(60);
const SMTP_TIMEOUT: Duration = Duration::from_secs(15);


#[derive(Clone)]
pub struct EmailNotifier {
    sender: Option<Sender<()>>,
    global_from: String,
}

impl Default for EmailNotifier {
    fn default() -> Self {
        Self::noop()
    }
}

impl EmailNotifier {
    pub fn noop() -> Self {
        Self {
            sender: None,
            global_from: "examplemail@gmail.com".to_string(),
        }
    }

    pub fn with_global_from(global_from: impl Into<String>) -> Self {
        Self {
            sender: None,
            global_from: global_from.into(),
        }
    }

    pub fn global_from(&self) -> &str {
        &self.global_from
    }

    pub fn wake(&self) {
        if let Some(sender) = &self.sender {
            let _ = sender.send(());
        }
    }
}

/// Inicia el hilo encargado de enviar los correos pendientes. Si `SMTP_HOST` no está
/// configurado, devuelve un notificador inactivo y los correos solo quedan en la base.
pub fn start_worker(config: EmailConfig, database: Arc<Database>) -> EmailNotifier {
    if config.smtp_host.is_none() {
        log_info(&format!(
            "Email worker disabled (SMTP_HOST not set; sender configured as {})",
            config.from_address
        ));
        return EmailNotifier::with_global_from(config.from_address);
    }

    let (transport, from_mailbox) = match build_smtp_client(&config) {
        Ok(client) => client,
        Err(err) => {
            log_error(&format!("Could not configure SMTP client: {}", err));
            return EmailNotifier::with_global_from(config.from_address);
        }
    };

    log_info(&format!(
        "Email worker started (from {}, port {})",
        from_mailbox, config.smtp_port
    ));

    let (sender, receiver) = mpsc::channel::<()>();

    thread::spawn(move || {
        process_pending(&database, |notification| {
            send_with_transport(&transport, &from_mailbox, notification)
        });

        loop {
            match receiver.recv_timeout(RETRY_INTERVAL) {
                Ok(()) => {
                    while receiver.try_recv().is_ok() {}
                    process_pending(&database, |notification| {
                        send_with_transport(&transport, &from_mailbox, notification)
                    });
                }
                Err(RecvTimeoutError::Timeout) => {
                    process_pending(&database, |notification| {
                        send_with_transport(&transport, &from_mailbox, notification)
                    });
                }
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
    });

    EmailNotifier {
        sender: Some(sender),
        global_from: config.from_address,
    }
}

/// Intenta enviar todas las notificaciones pendientes (`sent_at IS NULL`) usando `send_fn`.
/// Las que se envían se marcan con `sent_at`; las que fallan quedan pendientes para reintentar.
pub fn process_pending<F>(database: &Database, mut send_fn: F)
where
    F: FnMut(&PendingNotification) -> Result<(), String>,
{
    let pending = match database.pending_notifications() {
        Ok(list) => list,
        Err(err) => {
            log_error(&format!("Could not read pending notifications: {}", err));
            return;
        }
    };

    for notification in pending {
        match send_fn(&notification) {
            Ok(()) => {
                if let Err(err) = database.mark_notification_sent(notification.id) {
                    log_error(&format!(
                        "Email sent to {}, but could not mark notification {} as sent: {}",
                        notification.email, notification.id, err
                    ));
                } else {
                    log_info(&format!(
                        "Email sent to {}: {}",
                        notification.email, notification.subject
                    ));
                }
            }
            Err(err) => {
                log_error(&format!(
                    "Could not send notification {} to {}: {}",
                    notification.id, notification.email, err
                ));
            }
        }
    }
}

fn build_smtp_client(config: &EmailConfig) -> Result<(SmtpTransport, Mailbox), String> {
    let host = config
        .smtp_host
        .as_deref()
        .ok_or_else(|| "falta SMTP_HOST".to_string())?;
    let from_mailbox: Mailbox = config
        .from_address
        .parse()
        .map_err(|err| format!("SMTP_FROM inválido ('{}'): {}", config.from_address, err))?;

    let mut builder = match config.smtp_tls {
        SmtpTlsMode::StartTls => SmtpTransport::starttls_relay(host)
            .map_err(|err| format!("error preparando STARTTLS para '{}': {}", host, err))?,
        SmtpTlsMode::Tls => SmtpTransport::relay(host)
            .map_err(|err| format!("error preparando TLS para '{}': {}", host, err))?,
        SmtpTlsMode::None => SmtpTransport::builder_dangerous(host),
    };

    builder = builder.port(config.smtp_port).timeout(Some(SMTP_TIMEOUT));

    if let (Some(user), Some(password)) = (&config.smtp_user, &config.smtp_password) {
        builder = builder.credentials(Credentials::new(user.clone(), password.clone()));
    }

    Ok((builder.build(), from_mailbox))
}

fn resolve_sender_mailbox(
    default_from: &Mailbox,
    notification: &PendingNotification,
) -> Result<(Mailbox, bool), String> {
    match notification.sender_email.as_deref() {
        Some(email) => {
            let mailbox: Mailbox = email
                .parse()
                .map_err(|err| format!("email remitente inválido '{}': {}", email, err))?;
            Ok((mailbox, true))
        }
        None => Ok((default_from.clone(), false)),
    }
}

fn build_message(
    default_from: &Mailbox,
    notification: &PendingNotification,
) -> Result<Message, String> {
    let to_mailbox: Mailbox = notification
        .email
        .parse()
        .map_err(|err| format!("email destinatario inválido '{}': {}", notification.email, err))?;
    let (sender_mailbox, is_operator) = resolve_sender_mailbox(default_from, notification)?;

    let mut builder = Message::builder()
        .from(sender_mailbox.clone())
        .to(to_mailbox);
    if is_operator {
        builder = builder.reply_to(sender_mailbox);
    }

    builder
        .subject(&notification.subject)
        .header(ContentType::TEXT_PLAIN)
        .body(notification.body.clone())
        .map_err(|err| format!("no se pudo armar el correo: {}", err))
}

fn send_with_transport(
    transport: &SmtpTransport,
    from: &Mailbox,
    notification: &PendingNotification,
) -> Result<(), String> {
    let message = build_message(from, notification)?;
    transport
        .send(&message)
        .map(|_| ())
        .map_err(|err| format!("error SMTP: {}", err))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_support::{test_database, unknown_parameters};
    use crate::models::print_request::{NewPrintFile, NewPrintRequest};
    use crate::slicer::stl_file::FileKey;

    fn sample_notification(email: &str) -> PendingNotification {
        PendingNotification {
            id: 1,
            print_request_id: 42,
            kind: "recibida".to_string(),
            sender_email: None,
            email: email.to_string(),
            subject: "Recibimos tu solicitud LMA-2026-11-00042".to_string(),
            body: "Hola Ana: recibimos tu solicitud.".to_string(),
        }
    }

    #[test]
    fn test_build_message_with_default_sender() {
        let from: Mailbox = "examplemail@gmail.com".parse().unwrap();
        let notification = sample_notification("ana@fi.uba.ar");

        let message = build_message(&from, &notification).unwrap();
        let raw = String::from_utf8(message.formatted()).unwrap();
        assert!(raw.contains("From: examplemail@gmail.com"));
        assert!(!raw.contains("Reply-To:"));
        assert!(raw.contains("To: ana@fi.uba.ar"));
        assert!(raw.contains("Subject: Recibimos tu solicitud LMA-2026-11-00042"));
        assert!(raw.contains("Hola Ana: recibimos tu solicitud."));
    }

    #[test]
    fn test_build_message_with_operator_sender() {
        let from: Mailbox = "examplemail@gmail.com".parse().unwrap();
        let mut notification = sample_notification("ana@fi.uba.ar");
        notification.kind = "inicio".to_string();
        notification.sender_email = Some("pepe@fi.uba.ar".to_string());

        let message = build_message(&from, &notification).unwrap();
        let raw = String::from_utf8(message.formatted()).unwrap();
        assert!(raw.contains("From: pepe@fi.uba.ar"));
        assert!(raw.contains("Reply-To: pepe@fi.uba.ar"));
        assert!(raw.contains("To: ana@fi.uba.ar"));
    }

    #[test]
    fn test_build_message_rejects_invalid_recipient() {
        let from: Mailbox = "examplemail@gmail.com".parse().unwrap();
        let notification = sample_notification("correo-invalido");
        assert!(build_message(&from, &notification).is_err());
    }

    #[test]
    fn test_process_pending_marks_sent_and_retries_failures() {
        let database = test_database();
        let (request, _, _) = database
            .create_print_request_with_files(
                &NewPrintRequest {
                    name: "Ana".to_string(),
                    email: "ana@fi.uba.ar".to_string(),
                    description: "Engranaje".to_string(),
                    parameters: unknown_parameters(),
                },
                &[NewPrintFile {
                    file_name: "pieza.stl".to_string(),
                    bytes: b"solid a".to_vec(),
                    copies: 1,
                }],
            )
            .unwrap();

        let pending = database.pending_notifications().unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].print_request_id, request.id);
        assert_eq!(pending[0].kind, "recibida");

        // Si falla el SMTP, sigue pendiente para el próximo intento.
        process_pending(&database, |_| Err("timeout SMTP".to_string()));
        assert_eq!(database.pending_notifications().unwrap().len(), 1);

        // Cuando se envía bien, se marca sent_at y deja de aparecer como pendiente.
        let mut sent_kinds = Vec::new();
        process_pending(&database, |item| {
            sent_kinds.push(item.kind.clone());
            Ok(())
        });
        assert_eq!(sent_kinds, vec!["recibida"]);
        assert!(database.pending_notifications().unwrap().is_empty());

        // Avanzamos hasta inicio y finalización para comprobar las tres instancias.
        database.approve_request(request.id, None).unwrap();
        database
            .save_gcode(
                FileKey {
                    print_request_id: request.id,
                    file_number: 1,
                },
                ";TIME:600\nG28\n",
            )
            .unwrap();
        let mut scheduler_now = chrono::Utc::now();
        scheduler_now += chrono::Duration::days(1);
        database
            .plan_suggestions(scheduler_now, &crate::models::scheduler::LabHours::standard())
            .unwrap();
        let entry_id = database
            .list_agenda("2000-01-01T00:00", "2100-01-01T00:00")
            .unwrap()[0]
            .id;
        database.confirm_entry(entry_id).unwrap();
        database.start_entry(entry_id, chrono::Utc::now()).unwrap();
        database.finish_entry(entry_id, true, None, chrono::Utc::now()).unwrap();

        let mut remaining_kinds = Vec::new();
        process_pending(&database, |item| {
            remaining_kinds.push(item.kind.clone());
            Ok(())
        });
        assert_eq!(remaining_kinds, vec!["inicio", "listo"]);
        assert!(database.pending_notifications().unwrap().is_empty());
        assert_eq!(
            database.notification_kinds(request.id).unwrap(),
            vec!["recibida", "inicio", "listo"]
        );
    }

    #[test]
    fn test_start_worker_without_smtp_host_is_noop() {
        let database = Arc::new(test_database());
        let config = EmailConfig {
            smtp_host: None,
            smtp_port: 587,
            smtp_user: None,
            smtp_password: None,
            from_address: "examplemail@gmail.com".to_string(),
            smtp_tls: SmtpTlsMode::StartTls,
        };
        let notifier = start_worker(config, database);
        notifier.wake();
    }

    #[test]
    fn test_worker_sends_pending_email_over_smtp() {
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();

        let smtp_server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut writer = stream.try_clone().unwrap();
            let mut reader = BufReader::new(stream);
            writer.write_all(b"220 localhost ESMTP\r\n").unwrap();

            let mut transcript = String::new();
            let mut in_data = false;
            let mut line = String::new();
            while reader.read_line(&mut line).unwrap_or(0) > 0 {
                transcript.push_str(&line);
                if in_data {
                    if line == ".\r\n" {
                        in_data = false;
                        writer.write_all(b"250 OK\r\n").unwrap();
                    }
                } else {
                    let upper = line.to_ascii_uppercase();
                    if upper.starts_with("EHLO") || upper.starts_with("HELO") {
                        writer.write_all(b"250 localhost\r\n").unwrap();
                    } else if upper.starts_with("MAIL FROM") || upper.starts_with("RCPT TO") {
                        writer.write_all(b"250 OK\r\n").unwrap();
                    } else if upper.starts_with("DATA") {
                        in_data = true;
                        writer.write_all(b"354 End data with <CR><LF>.<CR><LF>\r\n").unwrap();
                    } else if upper.starts_with("QUIT") {
                        writer.write_all(b"221 Bye\r\n").unwrap();
                        break;
                    } else {
                        writer.write_all(b"250 OK\r\n").unwrap();
                    }
                }
                line.clear();
            }
            transcript
        });

        let database = Arc::new(test_database());
        let config = EmailConfig {
            smtp_host: Some("127.0.0.1".to_string()),
            smtp_port: port,
            smtp_user: None,
            smtp_password: None,
            from_address: "examplemail@gmail.com".to_string(),
            smtp_tls: SmtpTlsMode::None,
        };
        let notifier = start_worker(config, Arc::clone(&database));

        database
            .create_print_request_with_files(
                &NewPrintRequest {
                    name: "Ana".to_string(),
                    email: "ana@fi.uba.ar".to_string(),
                    description: "Engranaje".to_string(),
                    parameters: unknown_parameters(),
                },
                &[NewPrintFile {
                    file_name: "pieza.stl".to_string(),
                    bytes: b"solid a".to_vec(),
                    copies: 1,
                }],
            )
            .unwrap();
        notifier.wake();

        let transcript = smtp_server.join().unwrap();
        assert!(transcript.contains("MAIL FROM:<examplemail@gmail.com>"), "{transcript}");
        assert!(transcript.contains("RCPT TO:<ana@fi.uba.ar>"), "{transcript}");
        assert!(transcript.contains("Recibimos tu solicitud LMA-"), "{transcript}");

        // Damos un instante mínimo para que mark_notification_sent termine tras el QUIT.
        for _ in 0..20 {
            if database.pending_notifications().unwrap().is_empty() {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert!(database.pending_notifications().unwrap().is_empty());
    }
}
