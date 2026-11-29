# Arquitectura y Decisiones de Diseño — Proyecto LMA

Guía técnica definitiva del backend (`src/`) del servidor de impresión 3D del laboratorio.
Está escrita en español, describe **lo que hay implementado hoy** y explica el *por qué*
de cada decisión. No propone cambios de código: las alternativas se mencionan solo
como contexto para entender los trade-offs asumidos.

---

## 1. Mapa General y Flujo de Datos End-to-End

### 1.1 Arquitectura por capas

El crate es un **binario único** (`src/main.rs`): no hay `src/lib.rs` ni tests de
integración externos. Todo el código es interno y usa visibilidad `pub(crate)`.

```
                       ┌──────────────────────────────────────────┐
                       │              src/main.rs                │
                       │  composición root: config, DB, workers, │
                       │  servidor y hilo de mantenimiento       │
                       └───────────────────┬──────────────────────┘
                                           │
   HTTP ──► ┌───────────┐   ┌──────────┐   ┌───────────┐   ┌──────────────┐
   TCP     │  server/  │──►│   api/   │──►│ service/  │──►│     db/      │
            │ socket +  │   │ rutas +   │   │ reglas +  │   │ sqlx + pool  │
            │ threads   │   │ DTO JSON  │   │ locks     │   │ transacciones│
            └─────┬─────┘   └────┬─────┘   └─────┬─────┘   └──────┬───────┘
                  │              │               │                │
                  │         ┌────▼─────┐    ┌─────▼──────┐   ┌─────▼──────┐
                  │         │  utils/  │    │  models/   │   │ migrations/│
                  │         │ JSON/log │    │ entidades  │   │ 0001..0016 │
                  │         └──────────┘    │ + enums    │   └────────────┘
                  │                         └────────────┘
                  │         ┌────────────┐   ┌────────────┐
                  └────────►│  protocol/ │   │  slicer/   │
                            │ transferencia │ validación  │
                            │ binaria       │ STL/OBJ     │
                            └────────────┘   └────────────┘
```

**Responsabilidades por capa:**

| Capa | Directorio | Hace | No hace |
|---|---|---|---|
| Servidor | `src/server/` | Acepta sockets, parsea HTTP/1.1, keep-alive, timeouts, archivos estáticos | No conoce reglas de negocio |
| API | `src/api/` | Enruta por método+ruta, autoriza, serializa JSON de respuesta | No contiene lógica de dominio ni SQL |
| Servicios | `src/service/` | Reglas de negocio, transacciones, locks, workers (email, slicer) | No arma HTTP ni SQL directo (usa `db/`) |
| Base de datos | `src/db/` | Consultas `sqlx`, pool, transacciones, archivos en disco | No decide reglas de negocio |
| Dominio | `src/models/` | Entidades, enums de estado, cálculos puros (stats, scheduler) | **No contiene JSON ni SQL** |
| Protocolo | `src/protocol/` | Transferencia binaria por chunks de archivos | No usa HTTP |
| Slicer | `src/slicer/` | Valida modelos, ejecuta el slicer externo, lee G-code | No toca la red |
| Utils | `src/utils/` | `json_escape`, logger, `ApplicationError` | — |

### 1.2 Ciclo de vida de una petición HTTP

```
 Cliente / WASM
      │  GET /api/v1/print-requests
      ▼
 Aceptador (1 hilo)                         [server/server.rs::acceptor_loop]
      │  TcpListener::incoming() → set_nonblocking(true) + set_nodelay(true)
      │  ConnectionState::new(stream)  ← NUNCA lee bytes del socket
      ▼
 Arc<ConnectionQueue>   [capacidad 128 solo aquí]
      │  `not_empty` despierta a los workers y `not_full`, al aceptador; reencolar NUNCA bloquea
      ▼
 Worker (×4)                                [server/server.rs::handle_connection]
      │  0. flush_write() si hay respuesta pendiente → WouldBlock ⇒ reencola
      │  1. try_read() → WouldBlock ⇒ reencola | EOF ⇒ cierra
      │  2. frame_request(): headers (\r\n\r\n) + Content-Length, espera el body
      │  3. consume(total_len): conserva bytes excedentes de pipelining
      ▼
 Request::parse()                           [server/http.rs]
      │
      ▼
 api::handle_request()                      [api/router.rs]
      │  match (method, path):
      │    ├── /health        → health_service
      │    ├── /auth/*        → api/users.rs  (cookie HttpOnly)
      │    ├── /print-requests→ api/print_requests.rs
      │    ├── /agenda/*      → api/agenda.rs
      │    ├── /stats         → api/stats.rs
      │    ├── /transfers/*   → api/transfers.rs
      │    └── otro           → serve_static() [frontend/dist]
      ▼
 authorize() [api/session.rs]  →  service/auth_service.rs  →  db/users.rs
      │
      ▼
 service/*  →  db/*  (transacción)  →  SQLite (WAL)
      │
      ▼
 serialización manual en api/*  →  Vec<u8> [utils/json.rs]
      │
      ▼
 state.queue_write(response, close) → state.flush_write()
      │  WouldBlock ⇒ reencola (cursor conserva lo ya enviado)
      ▼
 Mismo worker escribe en el MISMO socket (sin respondedor, sin Mutex<TcpStream>)
 keep-alive: vuelve al paso 1; Connection: close: Done
```

### 1.3 Ciclo de vida de una transferencia binaria

Es un protocolo propio, **no** HTTP multipart para los modelos grandes:

```
 Cliente ── POST /transfers/upload ──► api/transfers.rs::start_upload
                                          │  InitialHeader (name, size, token)
                                          ▼
                                     protocol/initial_header.rs
                                          │  TransferRegistry::start()
                                          ▼
                                     TransferSession { total_size, total_segments, next_sqn }
                                          │  transfer_id (UUID)
                                          ▼
 Cliente ── POST /transfers/upload/chunk (x N) ──► FileHandler { sqn, transfer_id, file }
                                          │  registry.receive_chunk()
                                          ▼
                                     db/append_stl_chunk()  →  FileStore::write_at()
                                          │  escribe en el archivo ya creado con su tamaño final
                                          ▼
                                     al último chunk: db::mark_stl_ready()
                                          │  devuelve FileKey → slicer_queue.send(FileKey)
                                          ▼
                                     slicing_service (worker) → slicer/slicer.rs
                                          │  genera G-code → agenda_operations::save_sliced_gcode
                                          ▼
                                     solicitud lista para aprobar/agendar

 Descarga: /transfers/download + /download/next usa FileHandler para enviar
segmentos de 64 KB desde el mismo archivo en disco (modelo o G-code).
```

### 1.4 Backend ↔ Frontend WASM

- El frontend es un crate Rust/WASM separado en `frontend/` (`lma-frontend`). **No se modifica** desde este bloque.
- El backend sirve sus artefactos desde `frontend/dist` (`src/server/static_files.rs`):
  `index.html` en `/`, archivos con hash en el nombre con `Cache-Control: immutable`.
- El contrato es JSON armado a mano en `src/api/*`, con `json_escape()` de `src/utils/json.rs`.
  Los estados viajan como los mismos strings de siempre (`"pendiente"`, `"aprobada"`,
  `"en_ejecucion"`, ...) gracias a `.as_str()` de los enums; los IDs siguen siendo números `i64`.
- **Consulta del solicitante:** la página `#estado` llama a `POST /api/v1/print-requests/status`
  con el ticket y el email. Es pública, así que tiene su propio JSON, con pocos datos.
  `print_requests_service::request_progress` valida los dos campos y responde el mismo error si
  el ticket no existe o si el email no coincide. Va por `POST` para que el email no quede en la
  URL.
- **Links de los mails:** usan `PUBLIC_URL`, que llega a los servicios con `EmailConfig` →
  `EmailNotifier`. Por defecto es `http://localhost:8080`, así que hay que configurarla al
  instalar el sistema.
- La sesión viaja en una cookie `HttpOnly; SameSite=Strict; Max-Age=<horas>`: el JS del
  frontend nunca ve el token.

---

## 2. Concurrencia, Hilos y Primitivas de Sincronización

### 2.1 Inventario de hilos

| # | Hilo | Dónde se crea | Qué hace | Ciclo de vida |
|---|---|---|---|---|
| 1 | **Principal / aceptador** | `main()` llama a `Server::listen()` | Configura logger/DB, crea los workers y corre `acceptor_loop()`: acepta sockets, los configura no bloqueantes y los encola. **Nunca lee bytes** | Toda la vida del proceso |
| 2 | **Workers HTTP (×4)** | `spawn_workers()` en `server/server.rs` | Toman `ConnectionState` de la cola, leen/parsean/ejecutan el handler y escriben la respuesta en el **mismo socket** | Infinitos (esperan en `Condvar`) |
| 3 | **Mantenimiento (×1)** | `main.rs` | `sleep(30s)` → `agenda_service::start_due()` + `transfers.reap_dead(300s)` | Infinito |
| 4 | **Slicer (×1)** | `slicing_service::start_worker()` | `recv()` de `mpsc::channel<FileKey>`, lamina con `prusa-slicer`, guarda G-code | Hasta que se cierra el canal |
| 5 | **Email (×1)** | `email_service::start_worker()` | `recv_timeout()` / envía pendientes por SMTP | Infinito con reintentos |
| 6 | **SMTP mock (tests)** | tests de `email_service.rs` | Servidor TCP de juguete | Solo en tests |

Ya **no existe hilo respondedor**: la escritura la hace el mismo worker que procesó el
request, sobre el `TcpStream` del que es dueño exclusivo. Tampoco existen `Clients`,
`Client` ni `Streams`: su estado (actividad, buffers, socket) vive ahora dentro de cada
`ConnectionState`.

Además, el **slicer externo** se ejecuta como subproceso (`std::process::Command` en
`slicer/slicer.rs`) por cada archivo.

### 2.2 Primitivas de sincronización

| Primitiva | Dónde | Recurso que protege | Por qué esa primitiva |
|---|---|---|---|
| `Arc<ConnectionQueue>` | `server/server.rs::listen` | Cola de conexiones pendientes | El `Mutex` protege el `VecDeque`; los workers esperan en la `Condvar` `not_empty` cuando está vacía y el aceptador en `not_full` cuando está llena (sin busy-waiting). Cada `pop_front()` avisa por `not_full`: sin ese aviso, el aceptador quedaría dormido aunque la cola se vacíe. Son dos `Condvar` para que `notify_one()` no despierte al hilo equivocado. La capacidad (128) se aplica **solo en el aceptador**: reencolar una conexión existente nunca bloquea |
| `TcpStream` **sin `Mutex`** | `server/connection.rs::ConnectionState` | El socket, sus buffers y `last_activity` | `ConnectionState` se mueve por valor entre hilos; un mismo socket lo toca un solo worker a la vez → orden FIFO garantizado en keep-alive sin cerrojos. `set_nonblocking(true)` evita que un cliente lento bloquee a un worker; `set_nodelay(true)` evita el retardo de Nagle |
| `thread::sleep(2ms)` (`IDLE_BACKOFF`) | `server/server.rs::handle_connection` | — | Backoff breve cuando `WouldBlock` o buffer vacío: evita que los workers quemen CPU al 100 % con conexiones ociosas o clientes lentos |
| `IDLE_TIMEOUT` (45 s) | `server/connection.rs` | Conexiones inactivas | `touch()` se llama **cada vez que llegan datos**: el límite es de 45 s sin recibir nada, no para completar el pedido. Así no se corta una subida lenta que sigue avanzando, como la de un G-code grande, que va entero en un solo pedido. Una conexión keep-alive abandonada o un pedido a medias que deja de avanzar expiran aunque se reencolen periódicamente. La contra es que un cliente que envía de a poco puede ocupar un lugar durante más tiempo |
| `static Mutex<()>` (`AGENDA_LOCK`) | `service/agenda_service.rs` | **Toda** la agenda | Serializa operaciones que liberan/ocupan turnos: dos peticiones concurrentes no pueden proponer el mismo horario. Se usa `unwrap_or_else(|p| p.into_inner())`: si un hilo paniqueó con el lock, la base sigue consistente porque cada operación es una transacción |
| `Arc<Mutex<HashMap<String, TransferSession>>>` | `protocol/transfer_registry.rs` | Sesiones de transferencia | Cada chunk toca una sola sesión; no hay lecturas dominantes, así `RwLock` solo añadiría overhead. El guard se suelta antes de tocar la base |
| `mpsc::channel<FileKey>` | `slicing_service.rs` | Cola de archivos a laminar | Comunicación entre API y worker; `Sender` se clona y se pasa por `Arc` al handler |
| `mpsc::channel<()>` + `recv_timeout` | `email_service.rs` | Señal de "hay correos nuevos" | `wake()` despierta al worker de inmediato; el `Timeout` dispara reintentos periódicos |
| `Arc<Database>` (runtime + pool + FileStore) | `main.rs` | Runtime de tokio, pool de sqlx (5 conexiones), FileStore | `Arc` permite compartir el estado entre todos los hilos sin clonar el pool |
| `AtomicUsize` | tests de `db/database.rs` y `server/static_files.rs` | Contador para nombres temporales únicos | Evita colisiones entre tests paralelos |

### 2.3 Orden de adquisición y garantías contra deadlocks

El diseño evita ciclos **no tomando nunca dos locks a la vez en orden inverso**:

1. El `Mutex<VecDeque<ConnectionState>>` solo se retiene para `pop_front()`/`push_back()`;
   se suelta **antes** de `try_read`, del handler y de `flush_write`. Es por eso que
   reencolar no puede bloquear a otro worker aunque la cola esté llena (el límite solo lo
   aplica el aceptador).
2. Los workers esperan en `not_empty` con `while pending.is_empty()` y el aceptador en
   `not_full` con `while pending.len() >= QUEUE_CAPACITY`. Los bucles toleran
   despertares espurios y envenenamiento del mutex (`into_inner()`).
3. `AGENDA_LOCK` se toma solo dentro de `agenda_service::locked()` y se suelta antes de
   devolver; no toma otros locks del proceso.
4. `TransferRegistry` libera el `Mutex` de sesiones antes de cualquier llamada a `db/`.

No hay `unsafe`, no hay `Mutex` sobre sockets y no hay locks retenidos a través de I/O.

### 2.4 Nota sobre alternativas (solo documentado)

- Un runtime `tokio` completo con `axum` simplificaría el servidor y daría `async` de
  punta a punta (ver ficha 5.1 y la nueva ficha 5.8). Se mantuvo el modelo `Condvar` +
  nonblocking porque el proyecto es académico, quiere cero frameworks web y así se ve
  explícitamente el manejo de buffers parciales.
- Un loop con `epoll`/`mio` escalaría mejor que N hilos con `Condvar`, pero añadiría una
  dependencia y una complejidad fuera del alcance (ver ficha 5.8).
- Los canales `mpsc` siguen usándose para slicer y email; el estado compartido que queda
  son la cola de conexiones, el `AGENDA_LOCK` y el registro de transferencias.

---

## 3. Tipos de Datos, Enums y Modelado del Dominio

### 3.1 Entidades principales

| Tipo | Archivo | Papel |
|---|---|---|
| `User`, `NewOperator`, `OperatorChanges`, `Role` | `models/user.rs` | Cuentas y roles (`Solicitante`, `Operador`, `Superadmin`) |
| `PrintRequest`, `NewPrintRequest`, `PrintParameters`, `UpdatedParameters`, `Piece` | `models/print_request.rs` | Solicitud de impresión, parámetros del solicitante y ajustes del laboratorio |
| `FileKey`, `StlFile`, `Gcode`, `SlicingParameters`, `ModelFormat` | `models/print_file.rs` | Archivos en disco: `FileKey = (print_request_id, file_number)` |
| `AgendaEntry`, `EntryState`, `WaitingPiece`, `RequestSummary`, `NotificationRecord`, `EmailSenderMode` | `models/agenda.rs` | Turnos de impresión y mails pendientes |
| `Printer`, `PrinterStatus`, `Ticket` | `models/lma/` | Impresoras y su estado (`Available`, `Busy`, `Maintenance`, `Offline`) |
| `Scheduler`, `ScheduledJob`, `JobQueue`, `JobRequest`, `Priority`, `LabHours`, `TimeRange` | `models/scheduler/` | Planificador puro de turnos |
| `PrintRun`, `PrintStats`, `PrinterUsage`, `JobCounts`, `Granularity`, `StatsReport` | `models/print_run.rs`, `print_stats.rs`, `stats_report.rs` | Estadísticas calculadas sobre intentos terminados |
| `TransferSession`, `TransferRegistry`, `InitialHeader`, `FileHandler`, `Direction` | `protocol/` | Estado de las transferencias binarias |
| `ApplicationError` | `utils/error.rs` | Enum de error: `NotFound`, `InternalServerError`, `BadRequest`, `Conflict`, `Unauthorized`, `Forbidden` |

### 3.2 Enums de estado tipados

Cuatro enums en `models/status.rs` sustituyen a los antiguos `String`:

| Enum | Variantes | Columna SQLite con `CHECK` |
|---|---|---|
| `PrintRequestStatus` | `Pendiente`, `Aprobada`, `EnEjecucion`, `Finalizada`, `Rechazada`, `Cancelada` | `print_requests.status` |
| `PieceStatus` | `Pendiente`, `Programada`, `EnEjecucion`, `Finalizada`, `Cancelada` | `pieces.status` |
| `SlicingStatus` | `Pending`, `Done`, `Error` | `print_files.slicing_status` |
| `GcodeOrigin` | `Auto`, `Operador` | `print_files.gcode_origin` |

Cancelar es definitivo y pide un motivo, que se guarda en `pieces.cancellation_reason` y no en
el turno, porque una pieza puede no tener turno. Se puede cancelar una pieza desde la agenda o
todas las que falten desde la solicitud. En los dos casos, `refresh_request_status` decide el
estado y el mail: si se canceló todo, `Cancelada` y el mail "cancelada"; si hay piezas impresas
y no falta ninguna, `Finalizada` y el mail "listo". Nunca se mandan los dos.

Cada enum implementa `as_str()` (para `bind` en SQL y para JSON), `parse()` que devuelve
`Result<Self, ApplicationError>` y `Display`. **Ninguna lectura desde SQLite usa `.unwrap()`**:
si la base contuviera un valor fuera del `CHECK`, `parse()` propaga
`ApplicationError::InternalServerError`.

Los IDs se mantienen como `i64` crudos por decisión grupal (ver ficha 5.4). `TimeRange` y
las fechas usan `DateTime<Utc>` en memoria y texto `AAAA-MM-DDTHH:MM` en la base
(`agenda_time.rs`). Los tamaños de archivo usan `u64`/`usize` en disco y `i64` en SQLite
(`size_bytes`), con conversiones explícitas donde hace falta.

---

## 4. Base de Datos (SQLite + `sqlx`) y Transacciones

### 4.1 `Database` y el puente síncrono-asíncrono

`src/db/database.rs` define:

```rust
pub(crate) struct Database {
    pub(super) runtime: Runtime,      // tokio::runtime::Runtime propio
    pub(super) pool: SqlitePool,      // sqlx, máx. 5 conexiones
    pub(super) files: FileStore,      // archivos en disco
}
```

- `connect()` crea el runtime, configura SQLite en modo **WAL** (`journal_mode(WAL)`),
  `busy_timeout = 5s`, `acquire_timeout = 3s`, corre las migraciones `sqlx::migrate!("./migrations")`
  y devuelve el `Database` envuelto en `Arc` en `main.rs`.
- **Todo el acceso a la base es síncrono desde el punto de vista de los servicios**: se
  llama a `self.runtime.block_on(...)` en cada método de `db/`. Así el servidor de hilos
  no necesita ser `async`.
- Las transacciones empiezan con `BEGIN IMMEDIATE`: piden permiso para escribir desde el
  principio y, si hay otra escribiendo, esperan hasta `busy_timeout`. Con un `BEGIN` común, si
  una transacción lee y otra conexión escribe antes que ella, SQLite puede rechazarla en el
  momento con `database is locked`. La contra es que se hacen de a una, aunque solo lean.
- `begin()` abre una transacción y devuelve un `Transaction<'a>` con un campo
  `_context: EnterGuard<'a>`. Ese guard es la clave del orden de `drop`: los campos se
  liberan en orden de declaración, por lo que la conexión se descarta **mientras el
  contexto del runtime sigue activo**, que es lo que `sqlx` necesita para devolverla al pool.

### 4.2 Migraciones (0001 → 0016)

| Migración | Qué introduce |
|---|---|
| 0001 | `print_requests` |
| 0002 | `print_files` (STL embebido como BLOB) |
| 0003 | `slicing_status` |
| 0004 | índice de un archivo por solicitud |
| 0005 | `users`, `sessions` con roles |
| 0006 | parámetros de impresión |
| 0007 | `pieces`, `status` de solicitud, `print_files` por `(request, file_number)` |
| 0008 | `printers`, `agenda_entries`, `notifications` |
| 0009 | parámetros ajustados (`*_updated`) |
| 0010 | `email_settings`, `approved_by_user_id`, `sender_email` |
| 0011 | reconstruye `notifications` para añadir `recibida` |
| 0012 | `started_at`, `finished_at`, `filament_mm`, `notes` en `agenda_entries` |
| 0013 | `filament_mm` en `print_files` |
| 0014 | modelos y G-code pasan a disco; la base guarda rutas relativas |
| 0015 | estado `rechazada` con su motivo y mails `aprobada` y `rechazada` |
| 0016 | estado y mail `cancelada`, y `cancellation_reason` en `pieces` |

### 4.3 Relacional vs. archivos físicos

- La base guarda **rutas relativas** (`model_path`, `gcode_path`) y tamaños; los bytes
  viven en `FILES_DIR` (por defecto `data/files`, ver `config.rs`).
- `FileStore::model_path()` / `gcode_path()` construyen rutas como `<request>/<file>.stl`.
- `FileStore::create()` reserva el tamaño final con `set_len()`, y los chunks se escriben
  "en su lugar" con `write_at()` — por eso la transferencia puede recibir segmentos en
  cualquier orden dentro del rango declarado.
- WAL permite leer mientras otra conexión escribe. Para que el hilo de mantenimiento, los
  workers HTTP y los de slicer/email esperen su turno al escribir, hacen falta `busy_timeout` y
  `BEGIN IMMEDIATE` (ver 4.1). Si una espera supera los 5 s, todavía puede fallar con
  "database is locked".

---

## 5. Catálogo de Decisiones de Diseño y sus Alternativas

### 5.1 Servidor HTTP propio con cola no bloqueante de `ConnectionState`

1. **Decisión:** `src/server/server.rs` implementa HTTP/1.1 sobre `TcpListener` con un
   aceptador que solo encola `ConnectionState` y 4 workers que leen, parsean, ejecutan
   `api::handle_request` y escriben la respuesta sobre el mismo socket. La cola es
   `Arc<ConnectionQueue>` con capacidad 128 aplicada solo
   en el aceptador. No hay hilo respondedor.
2. **Por qué / Ventajas:** cero frameworks web y cero runtime async en la capa HTTP;
   un cliente lento nunca frena la aceptación porque el socket es no bloqueante
   (`set_nonblocking(true)`) y los workers reencolan sobre `WouldBlock`. El buffer de
   escritura con cursor permite sobrevivir a un socket lleno a mitad de respuesta, y
   la ausencia de `Mutex<TcpStream>` garantiza el orden FIFO del keep-alive por ownership.
   Control total sobre keep-alive, `MAX_HEADER_SIZE` (16 KB), `MAX_BODY_SIZE` (100 MB)
   e idle timeout (45 s).
3. **Alternativa en industria:** `axum` o `actix-web` sobre `tokio`, con middleware,
   HTTP/2 y TLS listos para usar. Ver ficha 5.8.
4. **Trade-offs:** no implementa HTTP/2 ni TLS; el parseo es manual. Se mantuvo por ser
   un proyecto académico que valora la transparencia del protocolo y las cero dependencias
   extra.

### 5.2 Puente síncrono-asíncrono con `sqlx` (`EnterGuard`)

1. **Decisión:** `Database` tiene su propio `tokio::Runtime` y todos los métodos de `db/`
   usan `runtime.block_on(...)`; `Transaction` guarda un `EnterGuard`.
2. **Por qué / Ventajas:** el servidor de hilos, los workers y el hilo de mantenimiento
   pueden llamar a la base con una API síncrona y simple, sin `async` propagado por todo
   el árbol de módulos.
3. **Alternativa en industria:** async de punta a punta (`#[tokio::main]`, `axum`, `sqlx`
   con `.await`), reutilizando un único runtime.
4. **Trade-offs:** hay un runtime dentro de un modelo mayormente síncrono y el orden de
   `drop` de `Transaction` es delicado. Se documentó con un comentario en `database.rs`
   y se mantuvo porque reescribir todas las capas a `async` queda fuera del alcance.

### 5.3 Serialización JSON manual

1. **Decisión:** `src/utils/json.rs::json_escape()` más funciones de formateo en
   `src/api/{users,print_requests,stats,agenda,notifications}.rs`. `src/models/` es
   100% agnóstico a JSON.
2. **Por qué / Ventajas:** cero dependencias nuevas (`serde` no está en `Cargo.toml`),
   control exacto del orden de claves y del formato de números (p. ej. `estimated_minutes`
   con `{:.0}`), contrato idéntico para el frontend WASM.
3. **Alternativa en industria:** `serde` + `serde_json` con DTOs separados del dominio.
4. **Trade-offs:** el armado de strings es repetitivo y propenso a errores de escape;
   se mitigó centralizando `json_escape` y moviendo toda la serialización a la capa API.

### 5.4 IDs primitivos (`i64`)

1. **Decisión:** `User.id`, `PrintRequest.id`, `piece_number`, `file_number`,
   `printer_id`, etc. son `i64` crudos.
2. **Por qué / Ventajas:** coincide directamente con `INTEGER PRIMARY KEY` de SQLite,
   evita conversiones en cada consulta y simplifica los helpers de tests.
3. **Alternativa en industria:** newtypes (`UserId(i64)`, `RequestId(i64)`) con
   `#[sqlx(transparent)]`, para que el compilador impida mezclar identificadores.
4. **Trade-offs:** se evaluó en la auditoría pero se descartó **por decisión grupal**:
   el costo de propagar los newtypes por `db/`, `service/`, `api/` y `protocol/` no se
   consideró justificado en este proyecto.

### 5.5 Hilo de polling con `std::thread::sleep`

1. **Decisión:** `main.rs` lanza un hilo que duerme 30 s (`AUTO_START_INTERVAL`) y luego
   llama a `agenda_service::start_due()` y `transfers.reap_dead(300s)`.
2. **Por qué / Ventajas:** latencia tolerada de 30 s, implementación trivial y sin
   señales que coordinar entre el servidor y la agenda. Está separado del `scheduler`,
   que solo **decide** turnos y no los dispara.
3. **Alternativa en industria:** `Condvar`/temporizador con eventos, o integrar el disparo
   en el propio scheduler con un loop `tokio::time::interval`.
4. **Trade-offs:** un hilo duerme la mayor parte del tiempo y el trabajo se hace a intervalos
   fijos. Se documentó el porqué en `main.rs` y se mantuvo por simplicidad.

### 5.6 Protocolo de transferencia propio

1. **Decisión:** `src/protocol/` define `InitialHeader`, `FileHandler` (64 KB por segmento)
   y `TransferRegistry`; los chunks se escriben directamente en el archivo destino.
2. **Por qué / Ventajas:** permite reanudar, write-at con `set_len` previo y soportar
   modelos de hasta 256 MB sin cargarlos en memoria; mantiene el HTTP simple.
3. **Alternativa en industria:** `multipart/form-data` con streaming (o presigned URLs
   a almacenamiento de objetos).
4. **Trade-offs:** es un protocolo personalizado que el cliente WASM debe implementar;
   se eligió por el requisito de subidas grandes con control de segmentos.

### 5.7 SQLite embebido + archivos en disco local

1. **Decisión:** `lma.db` en WAL + `uploads/`/`data/files` para modelos y G-code,
   gestionados por `FileStore`.
2. **Por qué / Ventajas:** despliegue de un solo binario, sin servidor de base ni
   servicios externos; transacciones ACID para la agenda; migraciones autocontenidas.
3. **Alternativa en industria:** PostgreSQL + S3/MinIO para escalar y separar cómputo
   de almacenamiento.
4. **Trade-offs:** no escala a múltiples instancias compartiendo estado; se mantuvo
   porque el laboratorio corre una sola instancia y valora la simplicidad operativa.

### 5.8 Sockets no bloqueantes + `Condvar` vs. `tokio`/`axum` vs. `epoll`/`mio`

1. **Decisión:** `src/server/connection.rs` y `server.rs` usan `TcpStream` en modo
   no bloqueante (`set_nonblocking(true)`), buffers de lectura/escritura parciales
   (`try_read`, `queue_write`, `flush_write` con cursor), una cola
   `Arc<ConnectionQueue>` y 4 workers. Si un worker recibe
   `WouldBlock` al leer o al escribir, reencola la conexión y duerme 2 ms
   (`IDLE_BACKOFF`) para no quemar CPU; el idle timeout es de 45 s sin recibir
   datos (`IDLE_TIMEOUT`).
2. **Por qué / Ventajas:** el aceptador nunca lee bytes, así un cliente lento
   (`scripts/cliente_lento.sh`) no bloquea la aceptación de otros. El socket viaja por
   ownership (sin `Mutex`) → orden FIFO garantizado por conexión. `Condvar` evita el
   busy-waiting de un loop con `try_lock`, y la capacidad solo se aplica al aceptador,
   por lo que reencolar nunca bloquea. Al sacar una conexión, el worker avisa por
   `not_full` para que el aceptador siga. Cero dependencias nuevas.
3. **Alternativa en industria:**
   - **`tokio` + `axum`**: un único runtime async con `epoll` por debajo, miles de
     conexiones por hilo, backpressure y timeouts nativos; `async fn` en vez de máquinas
     de estados manuales.
   - **`mio`/`epoll` directo**: un reactor de eventos con un solo hilo, sin `Condvar`
     ni `VecDeque`, escalando mejor que N hilos bloqueantes en `Condvar`.
4. **Trade-offs:** con 4 workers hay un límite real de concurrencia y cada conexión
   ociosa ocupa un lugar en la cola mientras se reencola; `flush_write` y `frame_request`
   son código manual propenso a bugs sutiles (los tests cubren `WouldBlock` de 4 MB,
   lectura parcial y keep-alive). Se mantuvo porque el objetivo académico es que el
   equipo vea explícitamente el manejo de buffers, el framing HTTP y la sincronización;
   migrar a `tokio` implicaría volver `async` toda la cadena `api → service → db`
   (ver ficha 5.2) y añadir dependencias, fuera del alcance actual.

---

## 6. Guía Rápida de Lectura ("Por dónde empezar")

1. **`src/main.rs`** — Arranca aquí: config (.env), `Database::connect`, `ensure_superadmin`,
   los dos workers (slicer y email), el hilo de mantenimiento y `Server::listen()`.
2. **`src/server/connection.rs` + `server.rs` + `http.rs`** — Entiende cómo entra una
   petición: aceptador → `ConnectionState` → cola con `Condvar` → workers que leen,
   parsean, ejecutan el handler y escriben en el mismo socket, y cómo se parsea `Request`.
3. **`src/api/router.rs`** — El mapa de rutas: qué endpoint llama a qué módulo de `api/`,
   dónde se autoriza y cómo se serializa la respuesta (`json_response`).
4. **`src/service/` → `src/db/` → `src/migrations/`** — Sigue un caso de uso completo
   (p. ej. aprobar una solicitud): reglas en `agenda_operations.rs`, transacción en
   `db/agenda.rs`, esquema en `0007_agenda.sql`.
5. **`src/models/` + `src/protocol/`** — Cierra el círculo: entidades y enums de estado,
   y cómo los archivos llegan por chunks antes de laminarlos. El frontend WASM consume
   el JSON descrito en el punto 3 y sirve sus estáticos desde `frontend/dist`.

Con esos cinco pasos cualquier integrante puede localizar rápidamente dónde cambiar algo:
¿HTTP? `server/`. ¿Ruta o JSON? `api/`. ¿Regla? `service/`. ¿SQL? `db/`. ¿Dominio? `models/`. ¿Archivos grandes? `protocol/`.
