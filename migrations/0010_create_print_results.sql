-- Resultado de cada impresión: cuándo empezó, cuándo terminó y cómo salió.
-- Si falló, guarda la causa; una reimpresión apunta (reprint_of) a la impresión que falló.
--
-- printer_id es el id de la impresora tal como lo maneja la agenda. No tiene clave foránea
-- porque las impresoras todavía no están guardadas en la base.
CREATE TABLE print_results (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    print_request_id INTEGER NOT NULL REFERENCES print_requests(id),
    printer_id       INTEGER NOT NULL,
    started_at       TEXT    NOT NULL,
    finished_at      TEXT    NOT NULL,
    outcome          TEXT    NOT NULL CHECK (outcome IN ('success', 'failure')),
    failure_cause    TEXT,
    notes            TEXT,
    reprint_of       INTEGER REFERENCES print_results(id),
    created_at       TEXT    NOT NULL DEFAULT (datetime('now')),
    CHECK (finished_at > started_at),
    CHECK ((outcome = 'failure') = (failure_cause IS NOT NULL))
);

CREATE INDEX print_results_by_request ON print_results (print_request_id);
CREATE INDEX print_results_by_printer ON print_results (printer_id);
