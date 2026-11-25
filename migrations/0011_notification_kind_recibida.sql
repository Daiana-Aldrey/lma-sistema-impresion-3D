-- Agrega el tipo 'recibida' (mail al cargar la solicitud) a notifications.kind.
-- SQLite no permite modificar un CHECK, así que se reconstruye la tabla.
CREATE TABLE notifications_new (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    print_request_id INTEGER NOT NULL REFERENCES print_requests(id),
    kind             TEXT    NOT NULL CHECK (kind IN ('recibida', 'inicio', 'listo')),
    email            TEXT    NOT NULL,
    subject          TEXT    NOT NULL,
    body             TEXT    NOT NULL,
    created_at       TEXT    NOT NULL DEFAULT (datetime('now')),
    sent_at          TEXT,
    sender_email     TEXT,
    UNIQUE (print_request_id, kind)
);

INSERT INTO notifications_new
    (id, print_request_id, kind, email, subject, body, created_at, sent_at, sender_email)
SELECT id, print_request_id, kind, email, subject, body, created_at, sent_at, sender_email
FROM notifications;

DROP TABLE notifications;
ALTER TABLE notifications_new RENAME TO notifications;
