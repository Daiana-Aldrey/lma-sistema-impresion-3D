-- Resultado de cada impresión. scheduled_start/scheduled_end copian el turno de la agenda,
-- si lo hubo; una reimpresión apunta (reprint_of) a la impresión que falló.
CREATE TABLE print_results (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    print_request_id INTEGER NOT NULL REFERENCES print_requests(id),
    printer_id       INTEGER NOT NULL REFERENCES printers(id),
    started_at       TEXT    NOT NULL,
    finished_at      TEXT    NOT NULL,
    scheduled_start  TEXT,
    scheduled_end    TEXT,
    outcome          TEXT    NOT NULL CHECK (outcome IN ('success', 'failure')),
    failure_cause    TEXT,
    notes            TEXT,
    reprint_of       INTEGER REFERENCES print_results(id),
    created_at       TEXT    NOT NULL DEFAULT (datetime('now')),
    CHECK (finished_at > started_at),
    CHECK ((scheduled_start IS NULL AND scheduled_end IS NULL)
           OR (scheduled_start IS NOT NULL AND scheduled_end IS NOT NULL
               AND scheduled_end > scheduled_start)),
    CHECK ((outcome = 'failure') = (failure_cause IS NOT NULL))
);

CREATE INDEX print_results_by_request ON print_results (print_request_id);
CREATE INDEX print_results_by_printer ON print_results (printer_id);
