-- Una solicitud queda cancelada cuando se cancelan todas sus piezas, y al solicitante le
-- llega un mail de "cancelada". El motivo se guarda en cada pieza y no en su turno, porque
-- una pieza puede no tener turno.

-- Igual que en la 0015: se reemplaza solo la columna status para cambiar su CHECK.
ALTER TABLE print_requests RENAME COLUMN status TO old_status;
ALTER TABLE print_requests
    ADD COLUMN status TEXT NOT NULL DEFAULT 'pendiente'
    CHECK (status IN ('pendiente', 'aprobada', 'en_ejecucion', 'finalizada', 'rechazada', 'cancelada'));
UPDATE print_requests SET status = old_status;
ALTER TABLE print_requests DROP COLUMN old_status;

ALTER TABLE pieces ADD COLUMN cancellation_reason TEXT;

CREATE TABLE notifications_new (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    print_request_id INTEGER NOT NULL REFERENCES print_requests(id),
    kind             TEXT    NOT NULL
                     CHECK (kind IN ('recibida', 'aprobada', 'rechazada', 'inicio', 'listo', 'cancelada')),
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
