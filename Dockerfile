# compilación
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
COPY slicer ./slicer

RUN mkdir -p /app/data

EXPOSE 8080

CMD ["./proyecto-lma"]