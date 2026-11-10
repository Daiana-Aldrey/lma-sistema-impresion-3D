use std::collections::HashMap;

use crate::config::AuthConfig;
use crate::db::Database;
use crate::models::user::{NewOperator, OperatorChanges, Role};
use crate::server::http::{Request, json_response, parse_form, with_header};
use crate::service::auth_service::{
    SUPERADMIN, authenticate, authorize, change_password, clear_session_cookie_header,
    hash_password, login, logout, session_cookie_header, session_token,
};
use crate::utils::error::ApplicationError;

pub(super) const OPERATORS_PREFIX: &str = "/api/v1/operators/";

fn body_form(request: &Request) -> HashMap<String, String> {
    parse_form(&String::from_utf8_lossy(&request.body))
}

fn form_value<'a>(
    form: &'a HashMap<String, String>,
    name: &str,
) -> Result<&'a str, ApplicationError> {
    form.get(name)
        .map(String::as_str)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| ApplicationError::BadRequest(format!("falta el campo '{}'", name)))
}

pub(super) fn handle_login(
    request: &Request,
    database: &Database,
    auth_config: &AuthConfig,
) -> Result<String, ApplicationError> {
    let form = body_form(request);
    let (token, user) = login(
        database,
        form_value(&form, "login")?,
        form_value(&form, "password")?,
        auth_config.session_hours,
    )?;
    // El token viaja solo en la cookie: el JavaScript de la página nunca lo ve.
    Ok(with_header(
        json_response(200, &format!("{{\"user\":{}}}", user.to_json())),
        &session_cookie_header(&token, auth_config.session_hours),
    ))
}

/// Borra la sesión de la base y le pide al navegador que tire la cookie.
pub(super) fn handle_logout(
    request: &Request,
    database: &Database,
) -> Result<String, ApplicationError> {
    logout(database, request)?;
    Ok(with_header(
        json_response(200, "{\"message\":\"sesión cerrada\"}"),
        &clear_session_cookie_header(),
    ))
}

pub(super) fn current_user(
    request: &Request,
    database: &Database,
) -> Result<String, ApplicationError> {
    let user = authenticate(request, database)?;
    Ok(json_response(200, &user.to_json()))
}

pub(super) fn update_own_password(
    request: &Request,
    database: &Database,
) -> Result<String, ApplicationError> {
    let user = authenticate(request, database)?;
    let form = body_form(request);
    change_password(
        database,
        &user,
        session_token(request).unwrap_or_default(),
        form_value(&form, "current_password")?,
        form.get("new_password").map(String::as_str).unwrap_or(""),
    )?;
    Ok(json_response(
        200,
        "{\"message\":\"contraseña actualizada\"}",
    ))
}

pub(super) fn list_operators(
    request: &Request,
    database: &Database,
) -> Result<String, ApplicationError> {
    authorize(request, database, SUPERADMIN)?;
    let operators: Vec<String> = database
        .list_operators()?
        .iter()
        .map(|operator| operator.to_json())
        .collect();
    Ok(json_response(200, &format!("[{}]", operators.join(","))))
}

pub(super) fn create_operator(
    request: &Request,
    database: &Database,
) -> Result<String, ApplicationError> {
    authorize(request, database, SUPERADMIN)?;
    let operator = NewOperator::from_form(&body_form(request))?;
    let password_hash = hash_password(&operator.password)?;
    let created = database.create_user(&operator, Role::Operador, &password_hash)?;
    Ok(json_response(201, &created.to_json()))
}

pub(super) fn update_operator(
    request: &Request,
    database: &Database,
) -> Result<String, ApplicationError> {
    authorize(request, database, SUPERADMIN)?;
    let id = operator_id_from_path(&request.path, "")?;
    let changes = OperatorChanges::from_form(&body_form(request))?;
    let password_hash = changes.password.as_deref().map(hash_password).transpose()?;

    let updated = database
        .update_operator(id, &changes, password_hash.as_deref())?
        .ok_or_else(|| ApplicationError::NotFound(format!("el operador {}", id)))?;
    Ok(json_response(200, &updated.to_json()))
}

pub(super) fn set_operator_active(
    request: &Request,
    database: &Database,
) -> Result<String, ApplicationError> {
    authorize(request, database, SUPERADMIN)?;
    let id = operator_id_from_path(&request.path, "/active")?;
    let active = match form_value(&body_form(request), "active")? {
        "true" => true,
        "false" => false,
        _ => {
            return Err(ApplicationError::BadRequest(
                "'active' tiene que ser true o false".to_string(),
            ));
        }
    };

    let updated = database
        .set_operator_active(id, active)?
        .ok_or_else(|| ApplicationError::NotFound(format!("el operador {}", id)))?;
    Ok(json_response(200, &updated.to_json()))
}

fn operator_id_from_path(path: &str, suffix: &str) -> Result<i64, ApplicationError> {
    let id_text = path
        .strip_prefix(OPERATORS_PREFIX)
        .and_then(|rest| rest.strip_suffix(suffix))
        .unwrap_or("");
    id_text
        .parse()
        .map_err(|_| ApplicationError::BadRequest(format!("'{}' no es un id válido", id_text)))
}

#[cfg(test)]
mod tests {
    use super::super::router::test_support::{body_text, send, session_for, status};
    use crate::db::test_support::test_database;
    use crate::models::user::Role;
    use crate::service::auth_service::{ensure_superadmin, hash_password};

    const OPERATOR_FORM: &str = "username=jperez&email=jperez%40fi.uba.ar&first_name=Juan&last_name=P%C3%A9rez&password=secreto123";

    fn superadmin_token(database: &crate::db::Database) -> String {
        session_for(database, Role::Superadmin, "lmafiuba")
    }

    fn create_operator(database: &crate::db::Database, token: &str) -> i64 {
        let response = send(
            database,
            "POST",
            "/api/v1/operators",
            Some(token),
            OPERATOR_FORM,
        );
        assert_eq!(status(&response), 201);
        let body = body_text(&response);
        let id_text = body
            .strip_prefix("{\"id\":")
            .and_then(|rest| rest.split(',').next())
            .unwrap();
        id_text.parse().unwrap()
    }

    fn login_body(login: &str, password: &str) -> String {
        format!("login={}&password={}", login, password)
    }

    #[test]
    fn test_login_and_me() {
        let database = test_database();
        ensure_superadmin(&database, &crate::api::router::test_support::auth_config()).unwrap();

        let response = send(
            &database,
            "POST",
            "/api/v1/auth/login",
            None,
            &login_body("LMAFIUBA", "12345678"),
        );
        assert_eq!(status(&response), 200);
        let body = body_text(&response);
        assert!(body.contains("\"role\":\"superadmin\""));
        assert!(!body.contains("token"));

        let token = session_cookie_token(&response);
        let me = send(&database, "GET", "/api/v1/auth/me", Some(&token), "");
        assert_eq!(status(&me), 200);
        assert!(body_text(&me).contains("\"username\":\"lmafiuba\""));
    }

    fn session_cookie_token(response: &[u8]) -> String {
        let text = String::from_utf8_lossy(response);
        let header = text
            .lines()
            .find_map(|line| line.strip_prefix("Set-Cookie: lma_session="))
            .expect("la respuesta no pone la cookie de sesión");
        assert!(header.contains("HttpOnly"));
        assert!(header.contains("SameSite=Strict"));
        assert!(header.contains("Max-Age=28800"));
        header.split(';').next().unwrap().to_string()
    }

    #[test]
    fn test_logout_clears_cookie() {
        let database = test_database();
        let token = superadmin_token(&database);
        let response = send(&database, "POST", "/api/v1/auth/logout", Some(&token), "");
        assert!(
            String::from_utf8_lossy(&response)
                .contains("\r\nSet-Cookie: lma_session=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0\r\n")
        );
    }

    #[test]
    fn test_login_unknown_user() {
        let database = test_database();
        let response = send(
            &database,
            "POST",
            "/api/v1/auth/login",
            None,
            &login_body("nadie", "12345678"),
        );
        assert_eq!(status(&response), 401);
        assert!(body_text(&response).contains("usuario inexistente"));

        let missing = send(&database, "POST", "/api/v1/auth/login", None, "login=nadie");
        assert_eq!(status(&missing), 400);
    }

    #[test]
    fn test_logout_invalidates_token() {
        let database = test_database();
        let token = superadmin_token(&database);
        assert_eq!(
            status(&send(
                &database,
                "POST",
                "/api/v1/auth/logout",
                Some(&token),
                ""
            )),
            200
        );
        assert_eq!(
            status(&send(&database, "GET", "/api/v1/auth/me", Some(&token), "")),
            401
        );
    }

    #[test]
    fn test_operator_cannot_manage_operators() {
        let database = test_database();
        let token = session_for(&database, Role::Operador, "jperez");
        assert_eq!(
            status(&send(
                &database,
                "GET",
                "/api/v1/operators",
                Some(&token),
                ""
            )),
            403
        );
        assert_eq!(
            status(&send(
                &database,
                "POST",
                "/api/v1/operators",
                Some(&token),
                OPERATOR_FORM
            )),
            403
        );
        assert_eq!(
            status(&send(&database, "GET", "/api/v1/operators", None, "")),
            401
        );
    }

    #[test]
    fn test_superadmin_creates_operator_who_can_log_in() {
        let database = test_database();
        let token = superadmin_token(&database);
        create_operator(&database, &token);

        let list = send(&database, "GET", "/api/v1/operators", Some(&token), "");
        assert_eq!(status(&list), 200);
        assert!(body_text(&list).contains("\"username\":\"jperez\""));

        let login = send(
            &database,
            "POST",
            "/api/v1/auth/login",
            None,
            &login_body("jperez%40fi.uba.ar", "secreto123"),
        );
        assert_eq!(status(&login), 200);

        let repeated = send(
            &database,
            "POST",
            "/api/v1/operators",
            Some(&token),
            OPERATOR_FORM,
        );
        assert_eq!(status(&repeated), 409);
    }

    #[test]
    fn test_update_operator() {
        let database = test_database();
        let token = superadmin_token(&database);
        let id = create_operator(&database, &token);

        let response = send(
            &database,
            "PATCH",
            &format!("/api/v1/operators/{}", id),
            Some(&token),
            "first_name=Juana&password=",
        );
        assert_eq!(status(&response), 200);
        assert!(body_text(&response).contains("\"first_name\":\"Juana\""));

        let (superadmin, _) = database.find_user_for_login("lmafiuba").unwrap().unwrap();
        let response = send(
            &database,
            "PATCH",
            &format!("/api/v1/operators/{}", superadmin.id),
            Some(&token),
            "first_name=Otro",
        );
        assert_eq!(status(&response), 404);
    }

    #[test]
    fn test_new_password_from_superadmin_closes_operator_sessions() {
        let database = test_database();
        let token = superadmin_token(&database);
        let operator_token = session_for(&database, Role::Operador, "mgomez");
        let (operator, _) = database.find_user_for_login("mgomez").unwrap().unwrap();
        let me = |token: &str| status(&send(&database, "GET", "/api/v1/auth/me", Some(token), ""));

        let rename = send(
            &database,
            "PATCH",
            &format!("/api/v1/operators/{}", operator.id),
            Some(&token),
            "first_name=Maria",
        );
        assert_eq!(status(&rename), 200);
        assert_eq!(me(&operator_token), 200);

        let new_password = send(
            &database,
            "PATCH",
            &format!("/api/v1/operators/{}", operator.id),
            Some(&token),
            "password=otra-clave-segura",
        );
        assert_eq!(status(&new_password), 200);
        assert_eq!(me(&operator_token), 401);
        assert_eq!(me(&token), 200);
    }

    #[test]
    fn test_disabled_operator_loses_session() {
        let database = test_database();
        let token = superadmin_token(&database);
        let operator_token = session_for(&database, Role::Operador, "mgomez");
        let (operator, _) = database.find_user_for_login("mgomez").unwrap().unwrap();

        assert_eq!(
            status(&send(
                &database,
                "GET",
                "/api/v1/auth/me",
                Some(&operator_token),
                ""
            )),
            200
        );

        let response = send(
            &database,
            "PATCH",
            &format!("/api/v1/operators/{}/active", operator.id),
            Some(&token),
            "active=false",
        );
        assert_eq!(status(&response), 200);
        assert!(body_text(&response).contains("\"active\":false"));
        assert_eq!(
            status(&send(
                &database,
                "GET",
                "/api/v1/auth/me",
                Some(&operator_token),
                ""
            )),
            401
        );

        let invalid = send(
            &database,
            "PATCH",
            &format!("/api/v1/operators/{}/active", operator.id),
            Some(&token),
            "active=quizas",
        );
        assert_eq!(status(&invalid), 400);
    }

    #[test]
    fn test_change_own_password() {
        let database = test_database();
        let token = superadmin_token(&database);
        let (superadmin, _) = database.find_user_for_login("lmafiuba").unwrap().unwrap();
        database
            .update_password(superadmin.id, &hash_password("12345678").unwrap())
            .unwrap();

        let wrong = send(
            &database,
            "PATCH",
            "/api/v1/auth/password",
            Some(&token),
            "current_password=otra&new_password=nueva-clave",
        );
        assert_eq!(status(&wrong), 400);

        let ok = send(
            &database,
            "PATCH",
            "/api/v1/auth/password",
            Some(&token),
            "current_password=12345678&new_password=nueva-clave",
        );
        assert_eq!(status(&ok), 200);
    }
}
