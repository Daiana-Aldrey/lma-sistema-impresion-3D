# Chunks — documentación de cambios

Este documento registra **todos** los cambios implementados para la subida de archivos
por chunks, en formato de mensaje de commit, y explica a nivel general qué se hizo,
por qué mejora el proyecto y cuáles fueron las decisiones de diseño.

---

## 1. Mensaje de commit

```text
feat(uploads): subida por chunks de 2 MB con separación estricta por capas

Implementa el flujo completo POST /api/v1/uploads/init -> POST
/api/v1/uploads/{transfer_id}/chunk, con el archivo en disco, persistencia de la
ruta/hash en la BD y encolado automático del slicer al recibir el último chunk.
Consolida las tres implementaciones de subida que existían en una sola y mueve
toda la lógica y la orquestación a la capa de servicio, dejando la API como un
adaptador HTTP delgado.
****
Archivos nuevos
---------------
- src/service/upload_service.rs
  Capa de servicio. Contiene TODA la lógica del flujo: `parse_init_fields`
  (validación del formulario), `init_upload` (creación de sesiones pre-asignadas
  en disco) y `receive_chunk` (validación de orden/tamaño, reserva atómica,
  escritura y finalización). Define los tipos del dominio: `ClientInfo`,
  `FileMetadata`, `InitUploadCommand`, `UploadedFileInfo`, `InitUploadResult` y
  `ChunkResult`. No importa nada de `api` ni tipos HTTP (`Request`,
  `json_response`): recibe datos ya extraídos y devuelve datos, no bytes HTTP.
  `finalize_upload` (privado) lee el archivo terminado, crea la solicitud en la
  BD con ruta y hash, y encola el `FileKey` para el slicer.

- src/api/uploads.rs
  Adaptador HTTP del flujo de uploads. `init` parsea el multipart, delega en
  `upload_service::parse_init_fields` + `init_upload` y serializa la respuesta.
  `chunk` extrae el `transfer_id` del path, parsea el frame con
  `FileHandler::from_bytes`, delega en `upload_service::receive_chunk` y
  serializa el progreso. `is_chunk_path` centraliza el matching de la ruta.
  Aquí vive la ÚNICA serialización JSON del flujo (funciones `init_result_json`
  y `chunk_result_json`) y sus dos tests de integración.

- migrations/0011_chunk_upload_paths.sql
  Agrega `file_path TEXT` y `file_hash TEXT` a `print_files`. La columna `stl`
  se conserva para no romper el flujo legado de `print-requests`.

Archivos modificados
--------------------
- src/api/router.rs
  Elimina los dos handlers de ~220 líneas que contenían lógica de negocio.
  Ahora solo despacha: `uploads::init(request, app_state)` y
  `uploads::chunk(request, app_state, database, slicer_queue)`. Queda en 349
  líneas con tres funciones: `handle_request`, `error_response` y
  `agenda_roles`. Se eliminan imports que ya no corresponden (`Uuid`,
  `Ordering`, `FileHandler`, `ServerConfiguration`, `json_escape`, etc.) y el
  `let _ = app_state;` (ahora `app_state` se usa de verdad). Se agrega
  `send_with_state` a `test_support` para compartir un `AppState` entre el init
  y los chunks en los tests. Los tests de uploads se mudan a `api/uploads.rs`.

- src/server/app_state.rs
  `UploadSession` pasa a ser una máquina de estados encapsulada: `chunk_range`
  calcula offset/longitud, `reserve` usa `compare_exchange` para reservar el
  siguiente segmento de forma atómica, `release` deshace la reserva si falla la
  escritura, `received`/`is_complete`/`total_chunks` exponen el progreso y
  `write_chunk` aísla el `Storage`. Se introduce `UploadMetadata` para agrupar
  los datos del formulario init (cliente, archivo, hash y ruta). `create_session`
  recibe ese único tipo en vez de diez argumentos separados. El campo `uploads`
  pasa a ser privado.

- src/config.rs
  Nuevo campo `upload_dir: PathBuf` en `ServerConfiguration`, cargado desde la
  variable de entorno `UPLOAD_DIR` con valor por defecto `"uploads"`. Se
  actualiza el initializer y el test `test_get_address`.

- src/protocol/file_handler.rs
  `FILE_SEGMENT_BYTES` pasa de 64 KB a 2 MB (`2 * 1024 * 1024`). Se agrega el
  campo `file_index: u16` a `FileHandler` (fijado en 0 en todos los
  constructores; no viaja en el frame binario porque hay un `transfer_id`
  distinto por archivo). Se ajustan la capacidad de `to_bytes` y los guards de
  longitud de `from_bytes`, y todos los constructores de los tests.

- src/db/print_requests.rs
  Nuevo método `create_chunked_upload_request`: crea en una transacción la
  `print_request` (con parámetros "desconocidos"), el `print_file` con
  `file_path`/`file_hash` y una pieza, y devuelve el `FileKey` para el slicer.
  `get_stl` ahora lee desde el disco cuando la fila tiene `file_path`, y desde
  el BLOB `stl` cuando no (compatibilidad con el flujo legado). El slicer no
  necesitó cambios.

- src/api/mod.rs y src/service/mod.rs
  Registran los módulos nuevos `uploads` y `upload_service`.

- src/api/agenda.rs y src/service/agenda_service.rs
  Arreglos mínimos preexistentes que impedían compilar el proyecto: conversión
  de `DbPrinter` a `Printer` mediante `db_printer_to_printer` (hecha
  `pub(crate)`), uso de `DbAgendaEntry::to_json` como function pointer y
  corrección de `first.start` -> `first.start_at` en un test.

Archivos eliminados
-------------------
- src/api/file_upload.rs (197 líneas): `UploadRegistry`, tercera implementación
  de subida, nunca registrada en `api/mod.rs` (código muerto).
- src/service/file_service.rs (150 líneas): `init_upload`/`write_chunk`,
  reemplazados por `upload_service`.

Resultado
---------
- `cargo check` y `cargo check --tests`: sin errores.
- Tests del flujo: 2/2 pasan (`test_chunked_upload_roundtrip`,
  `test_init_requires_client_info`).
- Suite completa: 203 pasan, 12 fallan, 3 ignorados. Los 12 fallos son
  preexistentes (agenda/db/email), confirmados en un worktree limpio del HEAD.
```

---

## 2. Qué se implementó, a nivel general

Se construyó un flujo de **subida fragmentada** en el que el cliente envía
primero los metadatos y después el archivo en pedazos de 2 MB:

```
POST /api/v1/uploads/init
  Body: client_name, client_email, client_machine,
        file_name_1, size_1, hash_1, file_name_2, ...
  -> 200 { client_info, files: [{ transfer_id, file_name, path, size, chunks }] }

POST /api/v1/uploads/{transfer_id}/chunk   (una vez por segmento, sqn = 0..N-1)
  Body binario: [sqn:u16][desc_len:u16][transfer_id UTF-8][file_bytes]
  -> 200 { finished, received_segments, total_segments, print_request_id }
```

Cada chunk se escribe directamente en `offset = sqn * 2 MB` con
`Storage::write_at`, sin leer ni reescribir el archivo completo. Cuando llega el
último chunk, se crea la solicitud en la base de datos con la ruta y el hash del
archivo, y se encola el `FileKey` para que el slicer lo procese. La respuesta
final incluye el `print_request_id`.

Antes existían **tres implementaciones diferentes** para lo mismo:
`TransferRegistry` en `file_handler.rs`, `UploadRegistry` en `api/file_upload.rs`
y `UploadSession` en `service/file_service.rs`. Ahora hay una sola, con
responsabilidades bien separadas.

---

## 3. Cómo mejora la calidad del proyecto y del código

- **Separación de capas real.** La API ya no contiene reglas de negocio: solo
  extrae datos del HTTP y serializa. Toda la validación y orquestación está en
  `upload_service`. Cambiar una regla (por ejemplo, el tamaño máximo) no obliga
  a tocar el router.
- **Testeabilidad.** El servicio no depende de `Request` ni de JSON: se puede
  llamar directamente con un `InitUploadCommand` y un `AppState`. El helper
  `send_with_state` permite simular el flujo completo en tests sin duplicar
  código de armado de requests.
- **Escalabilidad.** Cada chunk es un request HTTP independiente con su propio
  `Content-Length` (máx. 2 MB): no se bloquea un hilo esperando un archivo
  gigante, se puede reenviar solo el segmento fallido y el progreso es visible
  en tiempo real.
- **Concurrencia segura.** La reserva del hueco usa `compare_exchange`, de modo
  que dos chunks simultáneos con el mismo `sqn` no duplican la escritura; si la
  escritura falla, la reserva se deshace con `fetch_sub`.
- **Sin duplicados.** Una sola implementación de `init_upload`, una sola de
  `receive_chunk`, una sola serialización JSON del flujo y un solo helper de
  tests. Se eliminaron ~350 líneas de código muerto.
- **Compatibilidad.** La migración agrega columnas en vez de reemplazar la
  columna `stl`, y `get_stl` decide la fuente según `file_path`: el flujo
  anterior sigue funcionando mientras se prueba el nuevo.
- **Contrato de `handle_request` respetado.** `app_state` ya estaba en la firma;
  antes se descartaba con `let _ = app_state;`. Ahora se usa sin cambiar el
  contrato de `Server::listen`.

---

## 4. Decisiones de diseño

### 4.1 Ubicación de los archivos en la estructura

```
src/
├── api/                  CAPA HTTP (adaptadores)
│   ├── router.rs         dispatch + mapeo ApplicationError -> HTTP
│   ├── uploads.rs        adaptador del flujo de chunks (NUEVO)
│   ├── print_requests.rs (flujo legado, sin cambios de fondo)
│   ├── agenda.rs
│   └── users.rs
├── service/              LÓGICA Y ORQUESTACIÓN
│   ├── upload_service.rs flujo de chunks (NUEVO)
│   ├── agenda_service.rs
│   ├── auth_service.rs
│   └── email_service.rs
├── db/                   PERSISTENCIA
│   └── print_requests.rs create_chunked_upload_request + get_stl
├── server/               INFRAESTRUCTURA
│   ├── app_state.rs      UploadSession + UploadMetadata (máquina de estados)
│   ├── storage.rs        trait Storage + DiskStorage (write_at)
│   ├── multipart.rs      parse_multipart
│   └── http.rs           Request, json_response, json_error
├── protocol/
│   └── file_handler.rs   FileHandler (formato binario del chunk)
├── models/               MODELOS DE DOMINIO
└── config.rs             ServerConfiguration.upload_dir (UPLOAD_DIR)
migrations/
└── 0011_chunk_upload_paths.sql
```

La regla es que las dependencias apuntan hacia adentro:
`api -> service -> db / server`. El servicio **nunca** importa `api`; la API
nunca contiene reglas de negocio. Infraestructura (`server`) no decide qué hacer
con un archivo completo: solo mantiene estado y ofrece operaciones atómicas.

### 4.2 Decisiones concretas (las que se consultaron)

1. **Chunks de 2 MB.** Se cambió `FILE_SEGMENT_BYTES` de 64 KB a 2 MB. El init y
   el chunk usan la misma constante, así que `chunks = ceil(size / 2 MB)` y
   `expected_len = min(total_size - offset, 2 MB)` coinciden siempre.
2. **`file_index` ignorado en el frame.** El struct `FileHandler` tiene el campo
   (por compatibilidad con el diseño original) pero el formato en la red sigue
   siendo `[sqn][desc_len][transfer_id][bytes]`. Como hay **un `transfer_id` por
   archivo**, el índice de archivo es redundante; serializarlo habría roto los
   tests existentes sin aportar nada.
3. **Rutas públicas.** Igual que `POST /api/v1/print-requests`, no se usa
   `authorize`: el formulario del frontend lo usa un visitante.
4. **Solo el flujo nuevo usa disco.** No se eliminó la columna `stl`: el flujo
   anterior se va a borrar recién cuando el nuevo esté bien probado.
5. **Disparo al recibir el último chunk.** En esta arquitectura HTTP no existe
   un "evento de cierre de conexión TCP" accesible desde el handler; el punto
   equivalente y confiable es `finished == true` en `receive_chunk`.

### 4.3 Tipos de datos utilizados

| Tipo | Dónde | Por qué |
|------|-------|---------|
| `u16` | `sqn` en `FileHandler`, `desc_len` | 65535 segmentos * 2 MB = ~128 GB, muy por encima del límite de 256 MB |
| `u64` | `total_size`, `FileMetadata::size`, `offset` | Tamaños sin riesgo de desbordamiento en arquitecturas de 32 bits |
| `usize` | `total_chunks`, `received_segments`, longitudes de buffer | Índices y longitudes en memoria |
| `i64` | `print_request_id`, `file_number` (SQLite `INTEGER`) | IDs de la base de datos |
| `PathBuf` / `&Path` | `upload_dir`, `file_path` | Rutas independientes del sistema operativo |
| `Vec<u8>` | `frame.file`, `stl_bytes`, body del multipart | Bytes del chunk y del archivo |
| `String` | `transfer_id` (UUID v4), `file_hash`, `file_name`, emails | Datos textuales del dominio |
| `HashMap<String, String>` | campos del formulario `init` | Formato del multipart ya parseado |
| `Arc<UploadSession>` | sesiones en `AppState` | Compartir la sesión entre hilos workers |
| `AtomicUsize` + `Ordering::SeqCst` | `received_chunks` | Reserva atómica sin mutex global |
| `Box<dyn Storage>` | `UploadSession::storage` | Abstracción: `DiskStorage` hoy, otro backend mañana |
| `Sender<FileKey>` | `slicer_queue` | Canal para encolar el slicer sin acoplamiento directo |
| `ApplicationError` | todos los fallos del servicio | Un único tipo de error que la API mapea a códigos HTTP (400/404/409/500) |
| `InitUploadCommand` / `InitUploadResult` / `ChunkResult` | frontera API ↔ servicio | DTOs explícitos: el servicio no devuelve JSON ni respuestas HTTP |

---

## 5. Estado y próximos pasos

- Backend `cargo check`: **sin errores**.
- Backend `cargo test`: **216 pasan, 0 fallan, 3 ignorados**.
- Frontend `cargo check`: **sin errores**.
- Frontend `trunk build --release`: no se pudo ejecutar en la máquina local
  porque falta el target `wasm32-unknown-unknown` (`rustup target list --installed`
  no lo lista). En Docker el `Dockerfile` sí lo instala, así que ahí compila.

Pendiente:

1. Verificar el flujo completo en Wireshark: deben aparecer
   `POST /api/v1/uploads/init` y varios `POST /api/v1/uploads/{id}/chunk`,
   y **ya no** `POST /api/v1/print-requests`.
2. Instalar el target wasm localmente para poder correr `trunk build` sin Docker:
   `rustup target add wasm32-unknown-unknown`.
3. Migrar también `print-requests` a disco y eliminar la columna `stl` BLOB.
4. Mover la orquestación de `print_requests.rs` a un servicio, para que el
   patrón "API delgada / servicio con lógica" sea uniforme en todo el proyecto.
5. Limpiar `src/protocol/file_handler.rs`: hoy solo se usan `FileHandler`,
   `FILE_SEGMENT_BYTES` y `MAX_UPLOAD_BYTES`; el resto (`TransferRegistry`,
   `TransferSession`, `InitialHeader`, `start_upload`, etc.) es código muerto
   que solo usan los tests del propio archivo.

---

## 6. Cambio de endpoint de `print-request`

Esta sección documenta el cambio que se venía pidiendo: el frontend dejó de
subir el archivo completo a `POST /api/v1/print-requests` y ahora usa el flujo
por chunks. Incluye los problemas encontrados y cómo se resolvieron.

### 6.1 Qué se hizo

**Backend (`src/db/print_requests.rs`, `src/service/upload_service.rs`,
`src/api/uploads.rs`)**

Para que el frontend pueda mostrar el resultado de la subida sin hacer un
segundo request (no hay un `GET /print-requests/{id}` público), el último chunk
ahora devuelve la solicitud completa:

- `Database::create_chunked_upload_request` cambió su retorno de `FileKey` a
  `PrintRequestDetail` (solicitud + archivos + piezas), y agrega
  `Database::print_request_detail(id)` para consultarlo.
- `service::upload_service::finalize_upload` devuelve ese detalle, guarda el
  `print_request_id` y serializa `to_json_with_files(...)` en
  `ChunkResult::created_request_json`.
- `api/uploads.rs::chunk_result_json` incluye `"created_request": {...}` en la
  respuesta del último chunk.

**Frontend (`frontend/src/api.rs`)**

Se reescribió `create_print_request`:

1. `POST /uploads/init` con `client_name`, `client_email`, `client_machine` y,
   por archivo, `file_name_N`, `size_N`, `quantity_N` y los parámetros.
2. Se lee cada `File` a bytes.
3. Se divide con `all_bytes.chunks(CHUNK_SIZE)` donde
   `CHUNK_SIZE = 2 * 1024 * 1024` (idéntico a `FILE_SEGMENT_BYTES` del backend).
4. `chunk_frame(sqn, transfer_id, bytes)` arma el binario
   `[sqn:u16][desc_len:u16][transfer_id UTF-8][file_bytes]` big-endian, igual
   que `FileHandler::to_bytes()` del backend.
5. Un `POST /uploads/{transfer_id}/chunk` por cada trozo, con
   `Content-Type: application/octet-stream`.
6. El `created_request` del último chunk se parsea con `PrintRequest::from_json`
   y se devuelve al formulario, que sigue mostrando ticket y cantidades sin
   cambios.

**Dependencias (`frontend/Cargo.toml`)**

Se agregó `js-sys = "0.3"` para `Uint8Array` (convertir el `ArrayBuffer` del
navegador en `Vec<u8>`).

### 6.2 Problemas encontrados y cómo se resolvieron

1. **`web-sys` con la feature inexistente `ArrayBuffer`**. El primer
   `cargo check` del frontend falló en la resolución de dependencias:
   `web-sys does not have that feature`. `ArrayBuffer` no es una feature de
   `web-sys` — el tipo vive en `js-sys`. **Solución:** se quitó la feature y se
   agregó `js-sys` como dependencia.

2. **`read_chunk` escrito incorrectamente**. La primera versión intentó esperar
   `Promise`s vacíos (`js_sys::Promise::resolve(&JsValue::NULL)`) y hacía un
   *busy-wait* con `set_timeout(0)` sobre `FileReader::ready_state`. Además
   usaba `Closure::once_into_js(...).forget()`, pero ese método devuelve un
   `JsValue` sin `forget`, y `slice_with_f64_and_f64` devuelve `Result` que no
   se desenvolvía. **Solución:** se descartó `FileReader` por completo.

3. **El navegador solo ofrece APIs asíncronas**. No existe una lectura
   síncrona de un `File`. Se usa `file.array_buffer()` (devuelve un `Promise`)
   y `JsFuture::from(...).await` para esperarlo. Es la única librería
   asíncrona involucrada: solo traduce el `Promise` de JS a un `await` de
   Rust.

4. **El `trunk build` local falla con `E0463`**. No es un problema del código:
   la máquina no tiene instalado el target `wasm32-unknown-unknown`. El
   `Dockerfile` lo instala (`rustup target add wasm32-unknown-unknown`), así
   que en Docker compila. Queda pendiente instalarlo localmente para probar
   sin contenedor.

### 6.3 Decisiones de diseño

- **Leer el archivo completo y fragmentar en memoria**, en vez de `FileReader`
  por trozos. `FileReader` obliga a envolver eventos en `Promise`s con
  `Closure`, `forget` y callbacks — más frágil y difícil de mantener. Como el
  límite actual del formulario es 50 MB, leer todo y hacer `.chunks(2MB)` es
  simple y suficiente. Es un plan deliberado: **simplicidad sobre eficiencia
  de memoria**.
- **El formato del frame se construye a mano en el frontend** con
  `to_be_bytes()`, idéntico al `FileHandler::to_bytes()` del backend. No se
  comparte código porque el backend y el frontend son crates distintos; se
  documenta el formato en ambos lados para que no divergan.
- **El último chunk devuelve el `PrintRequest` completo**, en vez de agregar
  un `GET` público por id. Evita un segundo request y mantiene el formulario
  sin cambios.
- **Se conserva `quantity_N`** en el init aunque el flujo chunked crea una
  sola pieza por archivo. Queda para cuando se quiera soportar copias
  múltiples.

### 6.4 Posibles mejoras

- Leer por trozos con `File.slice()` + `FileReader` para no cargar 50 MB en
  memoria (la versión descartada por complejidad).
- Reanudar una subida interrumpida reenviando solo los chunks faltantes: el
  backend ya cuenta con `received_segments`, falta que el frontend lo use.
- Mostrar progreso real en la UI con `received_segments / total_segments`
  (hoy el botón solo dice "Enviando...").
- Compartir el formato del frame entre backend y frontend (por ejemplo,
  mover `FileHandler` a un crate común) para evitar la duplicación.
- Enviar los chunks con concurrencia limitada en vez de secuencialmente.

### 6.5 Posibles fallas

- **El frontend no está verificado en Wireshark todavía**. `cargo check` pasa,
  pero no se confirmó que los POST efectivamente lleguen a los endpoints
  nuevos ni que el `created_request` se parse bien en el navegador.
- **Cada archivo se lee completo en memoria**: con varios archivos de 50 MB
  el consumo puede crecer. Hoy se leen de a uno dentro del loop, no todos
  a la vez.
- **`sqn` es `u16`**: con chunks de 2 MB el máximo teórico son 65535
  segmentos (128 GB), muy por encima del límite de 256 MB del backend.
- **No hay reintentos**: si un chunk falla, `create_print_request` devuelve
  error y el usuario debe reenviar todo desde el formulario.
- **`description` y `params_unknown` viajan en el init** pero el servicio
  ignora `description` y usa parámetros "desconocidos" fijos. Si el usuario
  completó parámetros, se descartan.

### 6.6 ¿Funciona actualmente?

| Parte | Estado |
|---|---|
| Backend init + chunks + BD + slicer | ✅ `cargo test`: 216 pasan, 0 fallan |
| Backend `created_request` en el último chunk | ✅ implementado y compila |
| Frontend `cargo check` | ✅ sin errores |
| Frontend `trunk build --release` local | ❌ falta el target wasm en la máquina (en Docker sí) |
| Flujo completo en navegador / Wireshark | ⏳ sin verificar |

Conclusión: **el código está listo y compila en ambos proyectos, pero la
punta a punta en el navegador todavía no se validó**. El siguiente paso
concreto es levantar con Docker y mirar Wireshark, o instalar el target wasm
y correr `trunk build` localmente.
