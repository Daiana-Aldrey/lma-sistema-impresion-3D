# compilación del frontend
FROM rust:1-slim-bookworm AS frontend

RUN rustup target add wasm32-unknown-unknown

RUN cargo install trunk --version 0.21.14 --locked

# Trunk descarga wasm-bindgen de GitHub en cada build, y a veces esa descarga falla (504).
# Si ya está instalado con la misma versión que usa el frontend (frontend/Cargo.lock),
# Trunk usa ese y no descarga nada. Al actualizar wasm-bindgen, cambiar también esta versión.
RUN cargo install wasm-bindgen-cli --version 0.2.129 --locked

WORKDIR /frontend
COPY frontend/ ./
RUN trunk build --release

# compilación del backend
FROM rust:1-slim-bookworm AS builder

WORKDIR /app

COPY Cargo.toml Cargo.lock build.rs ./
COPY src ./src
COPY migrations ./migrations

RUN cargo build --release

# ejecución
FROM debian:bookworm-slim

# prusa-slicer:
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates prusa-slicer \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app

COPY --from=builder /app/target/release/proyecto-lma .
COPY --from=frontend /frontend/dist ./static
COPY slicer ./slicer


ENV STATIC_DIR=/app/static

RUN mkdir -p /app/data

EXPOSE 8080

CMD ["./proyecto-lma"]
