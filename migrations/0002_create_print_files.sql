CREATE TABLE print_files (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    print_request_id INTEGER NOT NULL REFERENCES print_requests(id),
    file_name        TEXT    NOT NULL,
    stl              BLOB    NOT NULL,
    gcode            BLOB,
    created_at       TEXT    NOT NULL DEFAULT (datetime('now'))
);