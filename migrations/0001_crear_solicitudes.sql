CREATE TABLE solicitudes (
    id          BIGSERIAL   PRIMARY KEY,
    nombre      TEXT        NOT NULL,
    email       TEXT        NOT NULL,
    descripcion TEXT        NOT NULL,
    creada_en   TIMESTAMPTZ NOT NULL DEFAULT now()
);
