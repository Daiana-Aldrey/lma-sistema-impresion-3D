-- Cuentas del sistema. Los tres roles comparten tabla:
--   'solicitante' → se registra solo (más adelante); no tiene username
--   'operador'    → lo da de alta el superadmin
--   'superadmin'  → uno solo, creado al desplegar
-- Los operadores y el superadmin pueden entrar con username o con email.
CREATE TABLE users (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    username      TEXT    UNIQUE,
    email         TEXT    NOT NULL UNIQUE,
    first_name    TEXT    NOT NULL,
    last_name     TEXT    NOT NULL,
    password_hash TEXT    NOT NULL,
    role          TEXT    NOT NULL CHECK (role IN ('solicitante', 'operador', 'superadmin')),
    active        INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at    TEXT    NOT NULL DEFAULT (datetime('now')),
    CHECK (role = 'solicitante' OR username IS NOT NULL)
);

CREATE UNIQUE INDEX one_superadmin ON users (role) WHERE role = 'superadmin';

CREATE TABLE sessions (
    token      TEXT PRIMARY KEY,
    user_id    INTEGER NOT NULL REFERENCES users(id),
    expires_at TEXT    NOT NULL
);

CREATE INDEX sessions_by_user ON sessions (user_id);
