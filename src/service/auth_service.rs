use std::collections::HashMap;
use std::fs::File;
use std::io::Read;

use argon2::Argon2;
use argon2::password_hash::rand_core::OsRng;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};

use crate::config::AuthConfig;
use crate::db::Database;
use crate::models::user::{NewOperator, Role, User, check_password};
use crate::server::http::Request;
use crate::utils::error::ApplicationError;
use crate::utils::{LogLevel, Logger, log_info};

const TOKEN_BYTES: usize = 32;

pub const STAFF: &[Role] = &[Role::Operador, Role::Superadmin];
pub const SUPERADMIN: &[Role] = &[Role::Superadmin];

const SESSION_COOKIE: &str = "lma_session";

/// El header que le pide al navegador guardar el token. Desde ahí lo manda solo en cada
/// pedido a este servidor (también en los enlaces de descarga). Cada atributo:
/// - HttpOnly: el JavaScript de la página no puede leerla, así no se puede robar con un script.
/// - SameSite=Strict: no viaja en pedidos que salen de otro sitio (evita CSRF).
/// - Path=/: vale para todo el sitio.
/// - Max-Age: el navegador la descarta cuando vence la sesión.
pub fn session_cookie_header(token: &str, hours: i64) -> String {
    format!(
        "Set-Cookie: {}={}; HttpOnly; SameSite=Strict; Path=/; Max-Age={}",
        SESSION_COOKIE,
        token,
        hours * 3600
    )
}

pub fn clear_session_cookie_header() -> String {
    format!(
        "Set-Cookie: {}=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0",
        SESSION_COOKIE
    )
}

pub fn session_token(request: &Request) -> Option<&str> {
    request.cookie(SESSION_COOKIE)
}

fn random_bytes<const N: usize>() -> Result<[u8; N], ApplicationError> {
    let mut bytes = [0u8; N];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes)
}

pub fn generate_token() -> Result<String, ApplicationError> {
    let bytes = random_bytes::<TOKEN_BYTES>()?;
    Ok(bytes.iter().map(|byte| format!("{:02x}", byte)).collect())
}

/// La sal (un valor aleatorio que hace que dos contraseñas iguales den hashes distintos) la
/// genera argon2 y queda guardada dentro del mismo texto del hash.
pub fn hash_password(password: &str) -> Result<String, ApplicationError> {
    let salt = SaltString::generate(&mut OsRng);
    let hash = Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map_err(|err| ApplicationError::InternalServerError(err.to_string()))?;
    Ok(hash.to_string())
}

pub fn verify_password(password: &str, stored_hash: &str) -> bool {
    match PasswordHash::new(stored_hash) {
        Ok(hash) => Argon2::default()
            .verify_password(password.as_bytes(), &hash)
            .is_ok(),
        Err(_) => false,
    }
}

pub fn login(
    database: &Database,
    login: &str,
    password: &str,
    session_hours: i64,
) -> Result<(String, User), ApplicationError> {
    database.delete_expired_sessions()?;

    let login = login.trim().to_lowercase();
    let (user, stored_hash) = database
        .find_user_for_login(&login)?
        .ok_or_else(|| ApplicationError::Unauthorized("usuario inexistente o desabilitado".to_string()))?;

    if !verify_password(password, &stored_hash) {
        return Err(ApplicationError::Unauthorized(
            "contraseña incorrecta".to_string(),
        ));
    }

    let token = generate_token()?;
    database.create_session(&token, user.id, session_hours)?;
    Ok((token, user))
}

pub fn logout(database: &Database, request: &Request) -> Result<(), ApplicationError> {
    if let Some(token) = session_token(request) {
        database.delete_session(token)?;
    }
    Ok(())
}

pub fn authenticate(request: &Request, database: &Database) -> Result<User, ApplicationError> {
    let token = session_token(request)
        .ok_or_else(|| ApplicationError::Unauthorized("falta iniciar sesión".to_string()))?;

    database.find_session_user(token)?.ok_or_else(|| {
        ApplicationError::Unauthorized("la sesión venció o no es válida".to_string())
    })
}

pub fn require_role(user: &User, allowed: &[Role]) -> Result<(), ApplicationError> {
    if allowed.contains(&user.role) {
        Ok(())
    } else {
        Err(ApplicationError::Forbidden(
            "no tenés permiso para esta operación".to_string(),
        ))
    }
}

pub fn authorize(
    request: &Request,
    database: &Database,
    allowed: &[Role],
) -> Result<User, ApplicationError> {
    let user = authenticate(request, database)?;
    require_role(&user, allowed)?;
    Ok(user)
}

pub fn change_password(
    database: &Database,
    user: &User,
    current_token: &str,
    current: &str,
    new: &str,
) -> Result<(), ApplicationError> {
    let stored_hash = database
        .password_hash_of(user.id)?
        .ok_or_else(|| ApplicationError::NotFound("el usuario".to_string()))?;

    if !verify_password(current, &stored_hash) {
        return Err(ApplicationError::BadRequest(
            "la contraseña actual es incorrecta".to_string(),
        ));
    }
    check_password(new)?;

    database.update_own_password(user.id, &hash_password(new)?, current_token)
}

pub fn ensure_superadmin(database: &Database, config: &AuthConfig) -> Result<(), ApplicationError> {
    if database.superadmin_exists()? {
        return Ok(());
    }

    let form: HashMap<String, String> = [
        ("username", config.admin_username.as_str()),
        ("email", config.admin_email.as_str()),
        ("first_name", "Superadmin"),
        ("last_name", "LMA"),
        ("password", config.admin_password.as_str()),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_string(), value.to_string()))
    .collect();

    let superadmin = NewOperator::from_form(&form).map_err(|err| {
        ApplicationError::InternalServerError(format!("superadmin inicial inválido: {}", err))
    })?;
    let password_hash = hash_password(&superadmin.password)?;
    database.create_user(&superadmin, Role::Superadmin, &password_hash)?;

    log_info(&format!("Superadmin '{}' created", superadmin.username));
    if config.uses_default_password() {
        Logger::log(
            LogLevel::Warn,
            "The superadmin uses the default password: change it",
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_support::{create_test_user, test_database};

    fn request_with_token(token: &str) -> Request {
        let raw = format!("GET / HTTP/1.1\r\nCookie: lma_session={}\r\n\r\n", token);
        Request::parse(raw.as_bytes()).unwrap()
    }

    fn auth_config(email: &str) -> AuthConfig {
        AuthConfig {
            admin_username: "LMAFIUBA".to_string(),
            admin_email: email.to_string(),
            admin_password: "12345678".to_string(),
            session_hours: 8,
        }
    }

    fn database_with_superadmin() -> Database {
        let database = test_database();
        ensure_superadmin(&database, &auth_config("lma@fi.uba.ar")).unwrap();
        database
    }

    fn unauthorized_reason(result: Result<(String, User), ApplicationError>) -> String {
        match result {
            Err(ApplicationError::Unauthorized(reason)) => reason,
            other => panic!("se esperaba Unauthorized, llegó {:?}", other),
        }
    }

    #[test]
    fn test_session_cookie_headers() {
        assert_eq!(
            session_cookie_header("abc", 8),
            "Set-Cookie: lma_session=abc; HttpOnly; SameSite=Strict; Path=/; Max-Age=28800"
        );
        assert!(clear_session_cookie_header().starts_with("Set-Cookie: lma_session=;"));
        assert!(clear_session_cookie_header().ends_with("Max-Age=0"));
    }

    #[test]
    fn test_session_token_comes_from_cookie() {
        assert_eq!(session_token(&request_with_token("abc")), Some("abc"));
        let with_header =
            Request::parse(b"GET / HTTP/1.1\r\nAuthorization: Bearer abc\r\n\r\n").unwrap();
        assert_eq!(session_token(&with_header), None);
    }

    #[test]
    fn test_generate_token() {
        let token = generate_token().unwrap();
        assert_eq!(token.len(), TOKEN_BYTES * 2);
        assert!(token.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(token, generate_token().unwrap());
    }

    #[test]
    fn test_hash_and_verify_password() {
        let hash = hash_password("secreto123").unwrap();
        assert!(hash.starts_with("$argon2id$"));
        assert!(verify_password("secreto123", &hash));
        assert!(!verify_password("secreto124", &hash));
        assert!(!verify_password("secreto123", "no es un hash"));
        assert_ne!(hash, hash_password("secreto123").unwrap());
    }

    #[test]
    fn test_login_by_username_email_and_uppercase() {
        let database = database_with_superadmin();
        for login_text in ["lmafiuba", "LMAFIUBA", " lma@fi.uba.ar "] {
            let (token, user) = login(&database, login_text, "12345678", 8).unwrap();
            assert_eq!(user.role, Role::Superadmin);
            assert_eq!(token.len(), TOKEN_BYTES * 2);
        }
    }

    #[test]
    fn test_login_errors() {
        let database = database_with_superadmin();
        assert_eq!(
            unauthorized_reason(login(&database, "nadie", "12345678", 8)),
            "usuario inexistente o desabilitado"
        );
        assert_eq!(
            unauthorized_reason(login(&database, "lmafiuba", "otra-clave", 8)),
            "contraseña incorrecta"
        );
    }

    #[test]
    fn test_disabled_operator_cannot_log_in() {
        let database = test_database();
        let operator = create_test_user(&database, Role::Operador, "jperez");
        database
            .update_password(operator.id, &hash_password("secreto123").unwrap())
            .unwrap();
        assert!(login(&database, "jperez", "secreto123", 8).is_ok());

        database.set_operator_active(operator.id, false).unwrap();
        assert_eq!(
            unauthorized_reason(login(&database, "jperez", "secreto123", 8)),
            "usuario inexistente o desabilitado"
        );
    }

    #[test]
    fn test_login_deletes_expired_sessions() {
        let database = database_with_superadmin();
        let (_, user) = login(&database, "lmafiuba", "12345678", 8).unwrap();
        database.create_session("vencida", user.id, -1).unwrap();

        login(&database, "lmafiuba", "12345678", 8).unwrap();
        assert!(database.find_session_user("vencida").unwrap().is_none());
    }

    #[test]
    fn test_authenticate_and_logout() {
        let database = database_with_superadmin();
        let (token, user) = login(&database, "lmafiuba", "12345678", 8).unwrap();

        let request = request_with_token(&token);
        assert_eq!(authenticate(&request, &database).unwrap(), user);

        let without_token = Request::parse(b"GET / HTTP/1.1\r\n\r\n").unwrap();
        assert!(matches!(
            authenticate(&without_token, &database),
            Err(ApplicationError::Unauthorized(_))
        ));
        assert!(matches!(
            authenticate(&request_with_token("inventado"), &database),
            Err(ApplicationError::Unauthorized(_))
        ));

        logout(&database, &request).unwrap();
        assert!(matches!(
            authenticate(&request, &database),
            Err(ApplicationError::Unauthorized(_))
        ));
    }

    #[test]
    fn test_require_role() {
        let database = test_database();
        let operator = create_test_user(&database, Role::Operador, "jperez");
        let superadmin = create_test_user(&database, Role::Superadmin, "lmafiuba");

        assert!(require_role(&operator, STAFF).is_ok());
        assert!(matches!(
            require_role(&operator, SUPERADMIN),
            Err(ApplicationError::Forbidden(_))
        ));
        assert!(require_role(&superadmin, STAFF).is_ok());
        assert!(require_role(&superadmin, SUPERADMIN).is_ok());
    }

    #[test]
    fn test_ensure_superadmin_only_once() {
        let database = database_with_superadmin();
        ensure_superadmin(&database, &auth_config("lma@fi.uba.ar")).unwrap();

        let (user, _) = database.find_user_for_login("lmafiuba").unwrap().unwrap();
        assert_eq!(user.email, "lma@fi.uba.ar");
        assert_eq!(user.role, Role::Superadmin);
    }

    #[test]
    fn test_ensure_superadmin_with_invalid_config() {
        let database = test_database();
        assert!(ensure_superadmin(&database, &auth_config("no-es-email")).is_err());
        assert!(!database.superadmin_exists().unwrap());
    }

    #[test]
    fn test_change_password() {
        let database = database_with_superadmin();
        let (token, user) = login(&database, "lmafiuba", "12345678", 8).unwrap();
        let (other_token, _) = login(&database, "lmafiuba", "12345678", 8).unwrap();

        assert!(matches!(
            change_password(&database, &user, &token, "incorrecta", "nueva-clave"),
            Err(ApplicationError::BadRequest(_))
        ));
        assert!(matches!(
            change_password(&database, &user, &token, "12345678", "corta"),
            Err(ApplicationError::BadRequest(_))
        ));
        assert!(database.find_session_user(&other_token).unwrap().is_some());

        change_password(&database, &user, &token, "12345678", "nueva-clave").unwrap();
        assert!(login(&database, "lmafiuba", "12345678", 8).is_err());
        assert!(login(&database, "lmafiuba", "nueva-clave", 8).is_ok());

        assert!(database.find_session_user(&token).unwrap().is_some());
        assert!(database.find_session_user(&other_token).unwrap().is_none());
    }
}
