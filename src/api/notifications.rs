use crate::db::Database;
use crate::server::http::{Request, json_response};
use super::session::authorize;
use crate::service::auth_service::STAFF;
use crate::service::email_service::{self, EmailNotifier};
use crate::utils::error::ApplicationError;

pub(super) fn list_notifications(
    request: &Request,
    database: &Database,
    email_notifier: &EmailNotifier,
) -> Result<String, ApplicationError> {
    authorize(request, database, STAFF)?;
    let items: Vec<String> = email_service::list_notifications(database)?
        .iter()
        .map(|item| item.to_json(email_notifier.global_from()))
        .collect();
    Ok(json_response(200, &format!("[{}]", items.join(","))))
}

#[cfg(test)]
mod tests {
    use super::super::router::test_support::{body_text, send, session_for, status};
    use crate::db::test_support::{test_database, unknown_parameters};
    use crate::models::print_request::{NewPrintFile, NewPrintRequest};
    use crate::models::user::Role;

    #[test]
    fn test_list_notifications_requires_staff_and_returns_records() {
        let database = test_database();
        assert_eq!(
            status(&send(&database, "GET", "/api/v1/notifications", None, "")),
            401
        );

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
        database.mark_notification_sent(pending[0].id).unwrap();

        let operator_token = session_for(&database, Role::Operador, "jperez");
        let response = send(
            &database,
            "GET",
            "/api/v1/notifications",
            Some(&operator_token),
            "",
        );
        assert_eq!(status(&response), 200);
        let body = body_text(&response);
        assert!(body.contains(&format!("\"ticket\":\"{}\"", request.ticket())));
        assert!(body.contains("\"requester\":\"Ana\""));
        assert!(body.contains("\"kind\":\"recibida\""));
        assert!(body.contains("\"from\":\"lma@fi.uba.ar\""));
        assert!(body.contains("\"is_operator_sender\":false"));
        assert!(body.contains("\"to\":\"ana@fi.uba.ar\""));
        assert!(!body.contains("\"sent_at\":null"));
    }
}
