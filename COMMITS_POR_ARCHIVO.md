# Plan de Commits — Working Tree completo

> 75 entradas de `git status` agrupadas en **4 commits** (mensajes ≤ 72 caracteres, una línea).
> Objetivo: el menor número de commits posible sin mezclar responsabilidades distintas.

---

## Commit 1 — Dominio, persistencia y lógica transversal (53 archivos)

`refactor: tipar estados, mover JSON y restringir visibilidad`

Qué agrupa: los enums de estado nuevos, la salida de toda serialización JSON de
`src/models/`, la limpieza de `Result` redundantes de Clippy, el renombrado del
módulo de fechas y el paso masivo de `pub` a `pub(crate)`.

**Modelos (`src/models/`)**
- `src/models/status.rs`, `src/models/mod.rs`
- `src/models/user.rs`, `src/models/print_request.rs`, `src/models/print_file.rs`
- `src/models/agenda.rs`, `src/models/print_run.rs`, `src/models/print_stats.rs`, `src/models/stats_report.rs`
- `src/models/lma/mod.rs`, `src/models/lma/printer.rs`, `src/models/lma/ticket.rs`
- `src/models/scheduler/mod.rs`, `src/models/scheduler/agenda_json.rs` (Eliminado), `src/models/scheduler/agenda_time.rs`
- `src/models/scheduler/calendar.rs`, `src/models/scheduler/queue.rs`, `src/models/scheduler/scheduler.rs`, `src/models/scheduler/time_range.rs`

**Base de datos (`src/db/`)**
- `src/db/agenda.rs`, `src/db/database.rs`, `src/db/file_store.rs`, `src/db/mod.rs`
- `src/db/notifications.rs`, `src/db/print_requests.rs`, `src/db/stats.rs`, `src/db/users.rs`

**Servicios (`src/service/`)**
- `src/service/agenda_operations.rs`, `src/service/agenda_service.rs`, `src/service/auth_service.rs`
- `src/service/email_service.rs`, `src/service/health_service.rs`, `src/service/mod.rs`
- `src/service/print_requests_service.rs`, `src/service/slicing_service.rs`
- `src/service/stats_service.rs`, `src/service/transfer_service.rs`

**Protocolo (`src/protocol/`)**
- `src/protocol/file_handler.rs`, `src/protocol/initial_header.rs`, `src/protocol/mod.rs`
- `src/protocol/transfer_registry.rs`, `src/protocol/transfer_session.rs`

**Slicer y utilidades**
- `src/slicer/gcode_info.rs`, `src/slicer/mod.rs`, `src/slicer/slicer.rs`, `src/slicer/stl_validation.rs`
- `src/utils/error.rs`, `src/utils/json.rs`, `src/utils/logger.rs`, `src/utils/mod.rs`
- `src/config.rs`, `src/constants/mod.rs`, `src/constants/model_constants.rs`

Detalle por tipo de cambio (dentro de este commit):
- `status.rs` nuevo con `PrintRequestStatus`, `PieceStatus`, `SlicingStatus`, `GcodeOrigin`.
- `to_json`/`json_fields`/`array<T>` sacados de los modelos y llevados a `src/api/`.
- `agenda_json.rs` eliminado; sus funciones de fecha viven en `agenda_time.rs`.
- `pub` → `pub(crate)` en todos los ítems de estas capas.
- Clippy: `Ok(...?)` redundantes eliminados e imports limpiados en `db/`.

---

## Commit 2 — API, servidor y arranque (16 archivos)

`refactor(server): red no bloqueante con ConnectionState`

Qué agrupa: la serialización movida a la capa API, la refactorización de red
(aceptador + workers con `Condvar`, sin hilo respondedor) y los comentarios de
"por qué" agregados en servidor y arranque.

- `src/api/agenda.rs`, `src/api/mod.rs`, `src/api/router.rs`, `src/api/session.rs`, `src/api/stats.rs`, `src/api/transfers.rs`
- `src/server/connection.rs` (Nuevo), `src/server/server.rs`, `src/server/mod.rs`
- `src/server/client.rs` (Eliminado), `src/server/clients.rs` (Eliminado), `src/server/streams.rs` (Eliminado)
- `src/server/health_check.rs`, `src/server/http.rs`, `src/server/multipart.rs`, `src/server/static_files.rs`
- `src/main.rs`

Detalle por tipo de cambio (dentro de este commit):
- Serialización de `StatsReport`, `AgendaEntry`, `StlFile`, `NotificationRecord` y impresoras movida desde `models/` a `api/`.
- `ConnectionState` con `set_nonblocking`, buffers de lectura/escritura parciales e `idle_timeout` de 45 s.
- Cola `Arc<(Mutex<VecDeque<ConnectionState>>, Condvar)>`; eliminados `WorkTask`/`ResponseTask`/respondedor.
- `listen` simplificado a `Fn(&[u8]) -> Vec<u8>`; comentarios de trade-offs en `server.rs` y `main.rs`.

---

## Commit 3 — Documentación (3 archivos)

`docs: agregar auditoría, arquitectura y notas de chunks`

- `AUDITORIA.md` (Nuevo) — diagnóstico inicial con 5 bloques de problemas.
- `ARQUITECTURA_Y_DECISIONES.md` (Nuevo) — mapa de capas, concurrencia, locks, BD, 8 fichas de decisiones y guía de lectura (ya refleja la red con `ConnectionState`).
- `chunks.md` (Nuevo) — registro de cambios del protocolo de subida por chunks.

---

## Commit 4 — Configuración del repositorio (2 archivos)

`chore: actualizar ignore y plan de commits`

- `.gitignore` — se agregó `ejemplos/`.
- `COMMITS_POR_ARCHIVO.md` — este documento (se incluye a sí mismo en el commit para que quede versionado).

---

## Resumen

| Commit | Mensaje | Archivos |
|---|---|---|
| 1 | `refactor: tipar estados, mover JSON y restringir visibilidad` | 53 |
| 2 | `refactor(server): red no bloqueante con ConnectionState` | 16 |
| 3 | `docs: agregar auditoría, arquitectura y notas de chunks` | 3 |
| 4 | `chore: actualizar ignore y plan de commits` | 2 |
| | **Total** | **74 + este archivo = 75** |

## Comandos sugeridos

```bash
# Commit 1
git add src/models src/db src/service src/protocol src/slicer src/utils src/config.rs src/constants
git commit -m "refactor: tipar estados, mover JSON y restringir visibilidad"

# Commit 2
git add src/api src/server src/main.rs
git commit -m "refactor(server): red no bloqueante con ConnectionState"

# Commit 3
git add AUDITORIA.md ARQUITECTURA_Y_DECISIONES.md chunks.md
git commit -m "docs: agregar auditoría, arquitectura y notas de chunks"

# Commit 4
git add .gitignore COMMITS_POR_ARCHIVO.md
git commit -m "chore: actualizar ignore y plan de commits"
```
