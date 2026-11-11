-- Parámetros de impresión que el solicitante puede indicar al crear la solicitud.
-- Todos son opcionales: la persona completa los que conoce y deja en blanco los que no.
-- Si queda algún campo vacío, marca params_unknown = 1 para poder enviar igual; el
-- operador los completa más tarde con el perfil de la impresora.
ALTER TABLE print_requests ADD COLUMN material       TEXT;
ALTER TABLE print_requests ADD COLUMN layer_height   REAL;
ALTER TABLE print_requests ADD COLUMN infill_percent INTEGER;
ALTER TABLE print_requests ADD COLUMN infill_pattern TEXT;
ALTER TABLE print_requests ADD COLUMN supports       INTEGER CHECK (supports IN (0, 1));
ALTER TABLE print_requests ADD COLUMN orientation    TEXT;
ALTER TABLE print_requests ADD COLUMN quality        TEXT;
ALTER TABLE print_requests
    ADD COLUMN params_unknown INTEGER NOT NULL DEFAULT 0 CHECK (params_unknown IN (0, 1));
