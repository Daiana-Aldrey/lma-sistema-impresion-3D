CREATE TABLE solicitudes (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    nombre      TEXT    NOT NULL,
    email       TEXT    NOT NULL,
    descripcion TEXT    NOT NULL,
    creada_en   TEXT    NOT NULL DEFAULT (datetime('now'))
);
