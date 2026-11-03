CREATE TABLE printer_profiles (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    printer_id       INTEGER NOT NULL,
    file_name        TEXT    NOT NULL,
    ini              BLOB    NOT NULL,
    layer_height     REAL    NOT NULL,
    nozzle_diameter  REAL    NOT NULL,
    temperature      INTEGER NOT NULL,
    created_at       TEXT    NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX printer_profiles_by_printer
ON printer_profiles (printer_id);