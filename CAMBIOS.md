# Registro de cambios

En este archivo voy documentando, por secciones, qué cambió en cada commit importante, por qué tomé cada decisión y qué quedó pendiente.

---

## 1. Merge de la transferencia por chunks de Felipe (`b389d5a`)

### Contexto

Felipe tenía abierto un pull request de `feature/http` a `main` con la subida y descarga de archivos por chunks. Como no puedo aprobar mis propios pull requests y quería avanzar, mergeé `feature/http` en `final_details` y trabajé ahí. Antes revisé las dos versiones que había de esta funcionalidad: la de Felipe y la que Gonza armó en `arch`. Elegí partir de la de Felipe porque es la que funciona de punta a punta: una solicitud con varios archivos, copias, descripción, parámetros y mail de "recibida". La de Gonza partía de una versión vieja del trabajo de Felipe y creaba una solicitud por archivo, sin copias, sin descripción y sin parámetros.

El merge tuvo un solo conflicto, de imports, en `src/api/router.rs`: cada rama agregaba una línea distinta y dejé las dos.

### Cómo funciona la transferencia

**Subida (formulario del solicitante):**

1. `POST /api/v1/print-requests` con los datos del formulario (nombre, email, descripción y parámetros). Crea la solicitud vacía y encola el mail de "recibida".
2. Por cada archivo, `POST /api/v1/transfers/upload` con `print_request_id`, nombre, tamaño total y cantidad de copias. Crea la fila del archivo y sus piezas, y devuelve un `transfer_id`.
3. `POST /api/v1/transfers/upload/chunk` por cada segmento de hasta 64 KB. Cada segmento viaja con el formato `[sqn: u16][desc_len: u16][transfer_id][bytes]` en big-endian.
4. Cuando llega el último segmento, el servidor valida el STL. Si es válido, lo encola para el slicer. Si no, borra sus piezas y guarda el error.

**Descarga (panel del laboratorio, requiere sesión):**

1. `POST /api/v1/transfers/download` con `print_request_id`, `file_number` y `kind` (`stl` o `gcode`).
2. `GET /api/v1/transfers/download/next` con el `transfer_id`, una vez por segmento, hasta completar el archivo.

### Qué limpié después del merge

Para encontrar el código muerto saqué todos los `#[allow(dead_code)]` y `#[allow(unused_imports)]` y fui revisando lo que marcaba el compilador. Lo que solo usan los tests quedó con `#[cfg(test)]`.

- **Subida vieja por chunks:** borré `service/file_service.rs` y `FileUploadState`. Eran una implementación anterior de la misma idea, desconectada del resto y duplicada con la de Felipe. De `Client`, `Clients`, `Streams` y `Server` saqué los métodos y campos que nadie usaba.
- **`Ticket`:** el código real solo leía `ticket.id`. Saqué `label`, que repetía el formato de `ticket_code`, `status`, que siempre valía `Pending`, y los demás campos que no se leían. La consulta que arma los trabajos de la agenda pasó de traer 8 columnas a traer 4.
- **Variantes y funciones sin uso:**
  - `TimeRange::WeeklyRecurring`;
  - las constantes `MIN_JOB_DURATION_MINUTES`, `MAX_JOB_DURATION_MINUTES`, `WEEKDAY_START` y `WEEKDAY_END`;
  - los niveles de log `Trace` y `Debug`;
  - `SlicerConfig::load_from_environment_variables`, `ModelFormat::content_type` y `file_response`;
  - el archivo vacío `models/lma/lma.rs`.
- **Del código de Felipe:** `NewPrintFile::from_multipart`, que había quedado marcado como `#[cfg(test)]` y solo lo usaban sus propios tests, y un `mut` que sobraba en el front.
- **Front:** el componente `ApiConsoleDrawer`, que no estaba en ninguna pantalla, y el registro de pedidos de la agenda que lo alimentaba, que se llenaba y nadie leía.
- **Archivos de prueba:** saqué `ejemplos/Moleculas` (22 MB), que Felipe había subido para probar con Wireshark. Los del avión también los saqué de esta rama para no inflar el diff; quedaron en la rama `file-example`.
- **`.gitignore`:** agregué `uploads/`, que había quedado de correr la rama `arch`.

### Decisiones

**Una sola forma de descargar.** Había dos: el STL bajaba por chunks y el G-code iniciaba una transferencia por chunks, la abandonaba y bajaba entero por `GET /print-requests/{id}/files/{n}/gcode`. Dejé solo la descarga por chunks y borré los `GET` de STL y G-code.

Encontré por qué el G-code se había desviado. Se guarda como texto, y `length()` y `substr()` de SQLite cuentan caracteres en lugar de bytes. Con un G-code que tuviera acentos, el tamaño anunciado no coincidía con los bytes y la descarga se rompía. Lo arreglé leyendo el G-code como bytes con `CAST(gcode AS BLOB)`. Los chequeos que hacían los `GET` pasaron a la descarga por chunks: 409 si el G-code todavía se está generando o falló, y 404 si el archivo no existe. Agregué un test que cubre esos casos y un G-code con acentos. Verifiqué que falla sin el arreglo y pasa con él.

**Límites del formulario.** El flujo por chunks no validaba los límites de 20 archivos por solicitud y entre 1 y 20 copias por archivo, porque esa validación vivía en `from_multipart`. Los volví a poner con `validate_new_file`, que se chequea antes de crear cada archivo, y le agregué su test.

**Límites de tamaño.** Revisé si `MAX_STL_BYTES` (50 MB) y `MAX_UPLOAD_BYTES` (256 MB) estaban duplicados. No lo están: el primero es el máximo de un modelo y el segundo el de cualquier transferencia del protocolo, que también se usa para bajar G-code grandes.

### Estado al cerrar el merge

| Verificación | Resultado |
|---|---|
| Backend: build con `-Dwarnings`, igual que el CI | sin warnings |
| Backend: `cargo test` | 279 pasan, 0 fallan |
| Backend: `cargo clippy` | sin avisos |
| Front: check, 48 tests y clippy | sin errores ni avisos |

También lo probé en el navegador: una solicitud con varios archivos y copias, y la descarga de STL y G-code desde el panel.

### Pendientes que quedaron para los próximos pasos

- **Archivos en la base:** los archivos siguen guardados dentro de la base, y la subida escribe los chunks con funciones en C de SQLite usando `unsafe`. Lo resuelvo en el paso de pasar los archivos a disco.
- **Lógica de negocio en la API:** `api/transfers.rs` valida el STL, borra piezas y guarda errores del slicer. Lo muevo a la capa de servicio en el paso de capas.
- **Archivos en cualquier solicitud:** `POST /transfers/upload` es público y no verifica que la solicitud esté pendiente y recién creada, así que cualquiera podría agregar archivos a otra solicitud.
- **Solicitudes sin archivos:** la solicitud se crea antes de subir los archivos. Si la subida falla a la mitad, queda creada sin archivos y con el mail de "recibida" ya encolado.

---

## 2. Archivos en disco en lugar de en la base de datos

### Por qué

Los modelos (STL y OBJ) y los G-code se guardaban dentro de la base, en las columnas `stl` y `gcode` de `print_files`. Eso hacía crecer mucho la base: tengo copias de prueba que llegan a 140 MB y casi todo son archivos. Además, la subida por chunks escribía dentro del BLOB llamando con `unsafe` a funciones en C de SQLite.

La idea es que el laboratorio tenga una carpeta, que puede ser compartida, donde quedan los archivos, y que la base guarde solo la ruta de cada uno.

### Cómo quedó

**La carpeta.** Se configura con la variable de entorno `FILES_DIR`, y por defecto es `data/files`. En Docker el directorio de trabajo es `/app`, así que cae en `/app/data/files`, dentro del volumen `./data` que ya existía, y no hubo que tocar `docker-compose`. Si se usa una carpeta compartida por red, alcanza con apuntar `FILES_DIR` ahí.

**Las rutas.** La base guarda rutas relativas a esa carpeta, no absolutas. El modelo del archivo 1 de la solicitud 42 queda en `42/1.stl` (o `42/1.obj`) y su G-code en `42/1.gcode`. Así la carpeta se puede montar en distinto lugar en cada máquina sin tocar la base.

**La base.** La migración `0014_files_on_disk.sql` agrega a `print_files` las columnas `model_path`, `gcode_path` y `size_bytes`, y borra `stl` y `gcode`.

**Despliegue.** La base queda en el servidor, con una sola instancia del backend. Los archivos pueden estar en una carpeta compartida, pero la base no, porque SQLite sobre una carpeta de red puede corromperse.

### Qué cambió en el código

- **`db/file_store.rs` (nuevo):** un `FileStore` con la carpeta raíz. Crea un archivo con su tamaño final, escribe un chunk en su posición, lee un pedazo para la descarga y lee o escribe un archivo entero. Usa solo la biblioteca estándar (`seek` y `write_all`), así que funciona igual en Linux y Windows. También arma las rutas relativas de modelos y G-code.
- **`Database`:** ahora tiene adentro el `FileStore`, y `Database::connect` recibe la carpeta. Lo puse en la capa de base de datos porque guardar filas y guardar archivos es la misma responsabilidad: persistencia. Así el resto del código sigue llamando a `database.…` como antes.
- **Subida por chunks:** `create_empty_stl_file` crea el archivo en disco con su tamaño y `append_stl_chunk` escribe cada chunk en su lugar. Desapareció el `unsafe` con las funciones en C de SQLite. Con el BLOB no se podía escribir más allá del tamaño declarado, y mantuve esa protección: un chunk que se pasa del tamaño da error.
- **Descarga por chunks:** lee los pedazos del archivo en disco. El tamaño del modelo sale de `size_bytes` y el del G-code, del archivo.
- **G-code:** el del slicer (`save_gcode`) y el del operador (`replace_gcode`) se escriben en `N.gcode` y la base guarda la ruta. Mantuve la regla de que el del operador gana: el slicer solo escribe el archivo si la fila sigue marcada como automática, y la escritura pasa dentro de la misma transacción que actualiza la fila.
- **Slicer:** PrusaSlicer lee el modelo directo de la carpeta. Antes había que sacar el BLOB de la base y escribirlo en un archivo temporal antes de cada laminado. El G-code sigue saliendo a una carpeta temporal y después se guarda con `save_gcode`.
- **`config.rs` y `main.rs`:** leen `FILES_DIR`, se la pasan a la base y muestran en el log dónde se guardan los archivos.
- **`.gitignore`:** agregué `data/files/`.

El front no cambió.

### Decisiones

**`DROP COLUMN` en lugar de reconstruir la tabla.** `pieces` tiene una clave foránea hacia `print_files`. Reconstruir la tabla obligaba a apagar las claves foráneas fuera de la transacción de la migración. `ALTER TABLE … DROP COLUMN` es más simple y seguro, y SQLite lo permite porque `stl` y `gcode` no tienen índices ni restricciones. La contra es que `model_path` y `size_bytes` llevan un `DEFAULT`, porque SQLite no deja agregar una columna `NOT NULL` sin un valor por defecto. El código siempre los completa al crear un archivo.

**No migrar los archivos viejos.** Los datos que había son de desarrollo. La migración conserva las filas y les calcula la ruta, pero esos archivos no están en disco. Para las bases de prueba lo más limpio es borrar `lma.db` y arrancar de cero. En una base existente, el archivo `.db` no se achica solo al borrar las columnas: hace falta un `VACUUM`.

**Archivo suelto si algo falla.** Si falla algo entre escribir el archivo y confirmar la fila, puede quedar un archivo suelto. No rompe nada, porque la ruta depende de la solicitud y el número de archivo, y la próxima vez se sobrescribe.

### Estado

| Verificación | Resultado |
|---|---|
| Backend: build con `-Dwarnings` | sin warnings |
| Backend: `cargo test` | 284 pasan, 0 fallan |
| Backend: `cargo clippy` | sin avisos |
| `unsafe` en el código | ya no queda ninguno |
| Tests de PrusaSlicer (`--include-ignored`) | los 7 pasan; laminan leyendo el modelo del disco |
| Migración sobre una copia de una base real con archivos | arranca bien, queda en la versión 14 y cada fila tiene su ruta y tamaño |

Agregué tests para el `FileStore`, para comprobar que modelo y G-code quedan en disco con su ruta en la base, y para confirmar que `print_files` ya no tiene `stl` ni `gcode`.

**Backup:** desde este cambio son dos cosas, `data/lma.db` y la carpeta `data/files/`.

---

## 3. Separación estricta de capas

### Por qué

En la defensa del TP no tiene que haber nada que se pueda señalar como una violación de capas. Revisé todos los `use crate::…` de cada módulo y encontré dependencias en la dirección equivocada y lógica de negocio fuera de su lugar. La regla que tomé es que las dependencias van solo hacia adentro:

```
api (HTTP)  →  service (reglas y orquestación)  →  db (datos y archivos)
                         ↓
                 models (dominio: no depende de ninguna capa)
```

`server` (el servidor HTTP), `protocol` (el formato de la transferencia por chunks) y `slicer` (PrusaSlicer y la validación de modelos) son infraestructura, y tampoco dependen de las capas de arriba.

### Qué estaba mal y cómo quedó

**1. El dominio dependía de la infraestructura.**
- `models/`, `slicer/` y `protocol/` importaban `json_escape` desde `server::http`. Lo moví a `utils/json.rs`.
- `FileKey`, `StlFile`, `ModelFormat`, los nombres de descarga y `SlicingParameters` vivían en `slicer/`, así que `models/` y `db/` dependían del slicer. Los moví a `models/print_file.rs`.
- La validación del STL quedó en `slicer/stl_validation.rs` como `check_model`, porque usa la librería `stl_io`.

**2. La base analizaba el G-code.** `db/` llamaba a `gcode_info` para sacar los minutos estimados y el filamento. Ahora hay un tipo de dominio `Gcode` con el texto y esos datos: el servicio lo arma con `read_gcode` y la base lo guarda tal cual.

**3. El slicer orquestaba y leía configuración.**
- El worker que toma archivos de la cola, los lamina y guarda el resultado pasó a `service/slicing_service.rs`. `slicer/` quedó solo como el que ejecuta PrusaSlicer.
- `SlicerConfig` pasó a `config.rs`, junto con el resto de la configuración.

**4. Un servicio dependía de HTTP.** `auth_service` recibía el `Request` y armaba los headers `Set-Cookie`. Ahora recibe el token de la sesión. Lo de cookies (leer la cookie, armar y borrar el header, y los atajos `authenticate`/`authorize` para la API) pasó a `api/session.rs`.

**5. El protocolo de transferencia mezclaba estado y HTTP.** `TransferRegistry` recibía el `Request` y devolvía respuestas HTTP armadas.
- Ahora trabaja con datos: `start` devuelve un `TransferStarted`, `receive_segment` un `UploadProgress` y `next_segment` el segmento.
- `InitialHeader` ya no lee el `Request`.
- La lógica que estaba en `api/transfers.rs` pasó a `service/transfer_service.rs`: límites de archivos y copias, validar el STL al terminar, sacar piezas si es inválido, encolar el laminado y chequear que el G-code esté listo.
- `api/transfers.rs` solo lee los parámetros y arma las respuestas. La respuesta binaria quedó en `server::http::binary_response`.

**6. La API llamaba directo a la base.** Había 13 llamadas. Ahora la API solo habla con servicios:
- `print_requests_service`: crear, listar y ajustar parámetros de solicitudes;
- en `auth_service`: listar, crear, editar y activar operadores (el hash de la contraseña también se hace ahí);
- en `email_service`: los mails registrados y el modo de remitente;
- en `agenda_service`: impresoras y turnos;
- `health_service`: el estado de la base para el health check.

La API sigue recibiendo el `Database`, pero solo para pasárselo a los servicios: no llama a ningún método suyo.

**7. La base tenía lógica de negocio.** Era lo más grande:
- `db/agenda.rs` corría el scheduler adentro de sus transacciones;
- decidía las transiciones de estado (confirmar, arrancar, terminar y cancelar turnos, aprobar solicitudes, liberar impresoras);
- recalculaba el estado de la solicitud y armaba los textos de los mails;
- elegía el remitente;
- validaba las notas.

`db/print_requests.rs` decidía si se podían cambiar los parámetros y si había que volver a laminar, y armaba el mail de "recibida".

Para sacar esa lógica sin perder la atomicidad, la base ahora expone una transacción: `database.begin()` devuelve una `Transaction` con operaciones de datos simples, como leer el estado de un turno, cambiar el estado de una pieza, insertar una sugerencia o guardar un mail. Las reglas pasaron a:
- **`service/agenda_operations.rs` (nuevo):** cada operación de la agenda abre la transacción, aplica las reglas y la confirma. Están el scheduler, las transiciones de estado, el recálculo del estado de la solicitud, los textos de los mails y la elección del remitente. `agenda_service` sigue igual por fuera: toma el lock, llama a la operación, recalcula las sugerencias y avisa al worker de mails.
- **`print_requests_service`:** el alta de la solicitud con su mail y la regla de los parámetros.

`AgendaEntry` calcula su código de subticket y su prioridad en el dominio, en vez de que los arme la base al leer la fila. Los tipos que la base devuelve para que el servicio decida (`EntryState`, `WaitingPiece`, `RequestSummary`, `PieceCounts`, `NewNotification`) están en `models/agenda.rs`.

### Decisiones

**La transacción y el runtime.** Si una operación sale con error antes de confirmar, la transacción se descarta. sqlx necesita el contexto del runtime de tokio para devolver la conexión al pool, y descartarla fuera de ese contexto hacía `panic`. Lo encontré en los tests y lo resolví haciendo que la `Transaction` guarde el contexto del runtime: los campos de un struct se liberan en el orden en que se declaran, así que la conexión se descarta (y se deshace lo no confirmado) con el contexto todavía activo.

**Tests de la agenda.** Pasaron de `db/agenda.rs` a `service/agenda_operations.rs`, porque ahora prueban reglas del servicio. Los tests de otros módulos que preparaban datos con esas funciones ahora llaman a las operaciones del servicio.

**La transacción y el runtime: aclaración.** El `panic` de arriba no existía en la versión anterior ni existe ahora: apareció en el medio del reordenamiento y quedó resuelto antes de terminar.

### Qué cambió y qué no en el comportamiento

Este paso ordena el código; no cambia la lógica. Las reglas, los estados de turnos, piezas y solicitudes, los mensajes de error de negocio, los textos de los mails y las respuestas al front son los mismos de antes; lo que cambió es en qué capa vive cada cosa. Por eso los tests siguen verificando lo mismo: solo cambió desde dónde se llaman. El front no cambió.

Hay cuatro diferencias chicas, todas en casos de error o en casos que no se dan en el uso normal:

1. **Mensajes de algunos errores de la transferencia por chunks.** Antes el `TransferRegistry` armaba la respuesta de error él mismo; ahora el error pasa por el manejo común de la API. Por ejemplo, un 404 dice `"no existe Invalid Transference ID"` en lugar de `"Invalid Transference ID"`. Los códigos HTTP son los mismos (400, 403, 404 y 500).
2. **Parámetros faltantes al iniciar una subida.** Si falta el nombre o el tamaño no es un número, ahora dice `"falta name"` o `"total_size inválido"` en lugar de `"Missing name"` o `"Invalid total_size"`. Sigue siendo un 400.
3. **Token de la sesión al subir un archivo.** Antes, si no había cookie de sesión, también se aceptaba un campo `session_token` en el formulario. Ahora es solo la cookie, o `"public"` si no hay. El front nunca mandaba ese campo, así que en la práctica no cambia nada.
4. **Solicitud inexistente al recalcular su estado.** Antes daba un error interno (500) y ahora da "no existe" (404). Es un caso que no puede pasar en el uso normal, porque el estado siempre se recalcula sobre una solicitud que existe.

### Lo que no hice

Los dos arreglos de seguridad de la transferencia siguen pendientes. Decidí no agregarlos porque esa protección no existía antes:
- **Archivos en cualquier solicitud:** `POST /transfers/upload` acepta cualquier `print_request_id`.
- **Solicitudes sin archivos:** si la subida falla a la mitad, la solicitud queda creada sin archivos.

### Estado

| Verificación | Resultado |
|---|---|
| Backend: build con `-Dwarnings` | sin warnings |
| Backend: `cargo test` | 284 pasan, 0 fallan |
| Backend: `cargo clippy` | sin avisos |
| Tests de PrusaSlicer (`--include-ignored`) | los 7 pasan |
| Auditoría de `use crate::…` fuera de los tests | ninguna dependencia en la dirección equivocada |

También lo probé de punta a punta contra el servidor real, con una base y una carpeta temporales: crear una solicitud, subir un STL por chunks, laminarlo, aprobarla (y que la segunda aprobación dé 409), y bajar el STL y el G-code por chunks. Los archivos bajados son idénticos a los de disco y el log no tiene errores.

---

## 4. Arreglos en el servidor no bloqueante (`cd86904`)

### Contexto

Gonza cambió el servidor: ahora los sockets son no bloqueantes, y un aceptador y 4 workers comparten una cola de conexiones (`ConnectionState`). Después del merge (`65c105a`) comparé la versión anterior con la nueva:

- **Lógica de negocio:** no se perdió nada. Sacando el formato y los `pub(crate)`, fuera del servidor y su conexión en `main.rs` solo cambiaron comentarios y la fecha que usa un test, y se borró `agenda_json.rs`, que ya no se usaba.
- **Servidor:** el diseño nuevo conviene mantenerlo. Antes, una sola conexión abierta que no mandaba nada demoraba los demás pedidos casi 10 s; ahora `/health` responde al instante. Pero encontré tres problemas. Dos ya están arreglados, con el visto bueno de Gonza, y el tercero queda pendiente.

### 1. El servidor se colgaba con la cola llena (arreglado)

**Qué pasaba.** Cuando hay 128 conexiones en la cola, el aceptador se duerme en un `Condvar` hasta que haya lugar. Los workers sacaban conexiones sin avisarle. Si ninguna volvía a la cola, nadie lo despertaba: la cola se vaciaba, los workers también se dormían y el servidor no atendía conexiones nuevas hasta reiniciarlo.

**Cómo lo probé.** Mandé 400 pedidos a la vez. Usé logins con una contraseña incorrecta porque tardan en procesarse, pero puede pasar con cualquier pedido. Respondió 132 (4 que tenían los workers y 128 de la cola) y se colgó.

**Cómo quedó.** La cola es un struct, `ConnectionQueue`, con dos `Condvar`: los workers esperan en `not_empty` y el aceptador en `not_full`. Cada vez que un worker saca una conexión, avisa por `not_full`. Son dos para que `notify_one` no despierte al hilo equivocado. Siguen siendo 4 workers y 128 lugares: el cambio no aumenta la capacidad, solo evita el cuelgue.

### 2. Las subidas lentas se cortaban a los 45 s (arreglado)

**Qué pasaba.** Los 45 s de `IDLE_TIMEOUT` se contaban desde que se abría la conexión o desde el último pedido completo. Recibir datos no reiniciaba el reloj, así que un pedido que tardaba más en llegar se cortaba aunque siguiera avanzando. El caso más expuesto es el G-code que sube el operador, porque va entero en un solo pedido. Los modelos corren menos riesgo porque van en partes de 64 KB.

**Cómo lo probé.** Hice una subida de 55 s que mandaba un byte por segundo. La conexión se cortó a los 46 s; con el servidor anterior terminaba bien.

**Cómo quedó.** `touch()` se llama cada vez que llegan datos, así que el límite es de 45 s **sin recibir nada**. Saqué el `touch()` que se hacía al completar un pedido, que quedó redundante, y el control de vencimiento de los pedidos incompletos, que ya no podía cortar nada. Si los datos dejan de llegar, la conexión vence igual.

**La contra.** Un cliente que manda de a poco puede ocupar un lugar en la cola durante más tiempo. Me pareció peor cortar una subida legítima.

### 3. Uso de CPU con clientes lentos (pendiente)

**Qué pasa.** Si la respuesta no entra en los buffers y el cliente la recibe más lento de lo que la enviamos, `flush_write` devuelve `Ok(false)` y la conexión vuelve a la cola sin ninguna pausa. Los workers reintentan todo el tiempo. Además, si el cliente deja de leer sin cerrar la conexión, los 45 s no lo cortan. La sección 5.8 de `ARQUITECTURA_Y_DECISIONES.md` dice que al escribir también se duermen 2 ms, pero el código todavía no lo hace.

**Cómo lo probé.** Con un solo cliente lento, el servidor usó unos 2,5 núcleos (252 a 277 % de CPU). Pasó con uno que no leía y también con uno que leía a unos 460 KB/s. Con respuestas de 64 KB y 1 MB no pasó; con 3 MB, sí.

**Qué solución probé.** Al retomar una respuesta pendiente que todavía no se puede terminar de enviar, cerrar la conexión si venció o, si no, esperar 2 ms antes de reencolarla. También llamar a `touch()` cada vez que se logran escribir datos. Sin eso, una descarga lenta se cortaría a los 45 s aunque siguiera avanzando. Resultados con clientes que no leen (para `/health`, la mediana de 60 pedidos):

| Clientes | CPU sin el cambio | CPU con el cambio | `/health` sin el cambio | `/health` con el cambio |
|---|---|---|---|---|
| 1 | 258 % | 5 % | 0,3 ms | 0,8 ms |
| 10 | 336 % | 11 % | 0,8 ms | 4,9 ms |
| 100 | 341 % | 11 % | 1,1 ms | 54 ms |

La contra es que el worker queda ocupado durante esos 2 ms, y con muchos clientes lentos los demás pedidos esperan un poco más.

**Por qué no está aplicada.** Gonza está investigando si hay una solución mejor y lo va a arreglar él. Saqué el cambio y dejé los tests.

### Tests

**De lo que está arreglado.** Corren con `cargo test`:

- `test_acceptor_resumes_after_the_queue_was_full`: llena la cola y comprueba que todas las conexiones reciban respuesta. Falla sin el arreglo.
- `test_receiving_data_renews_the_idle_timeout`: si siguen llegando datos, la conexión no se corta. Falla sin el arreglo.
- `test_connection_without_new_data_expires`: si no llega nada, la conexión vence. Pasa antes y después: comprueba que el límite siga funcionando.

**De lo pendiente.** Están en `server/server.rs` con `#[ignore]`, porque fallan hasta que se arregle y romperían el CI:

| Test | Qué comprueba |
|---|---|
| `test_pending_write_does_not_busy_wait` | con un cliente que no lee, el servidor usa menos del 50 % de un núcleo. Solo corre en Linux, porque lee `/proc/self/stat` |
| `test_pending_write_expires_when_the_client_stops_reading` | si el cliente deja de leer, la conexión vence |
| `test_pending_write_progress_renews_the_idle_timeout` | enviar datos renueva los 45 s, para no cortar descargas lentas |

Se corren con:

```bash
cargo test pending_write -- --include-ignored --test-threads=1
```

Con `--include-ignored` corren los tres, tengan o no el `#[ignore]`, así que el comando sirve también después del arreglo. El `--test-threads=1` hace falta porque el primero mide la CPU de todo el proceso, y otro test corriendo a la vez cambiaría el resultado. Los tres fallan con el código actual y pasan con la solución que probé.

**Ojo con `cargo test -- --ignored`**, el comando del README para los tests de PrusaSlicer: también corre estos tres. Hasta que esté el arreglo va a mostrar 3 fallos, que no son de PrusaSlicer. Después, el de CPU todavía puede fallar con ese comando si corre a la vez que otros tests. Para correr solo los de PrusaSlicer: `cargo test slicer -- --ignored`.

Cuando esté el arreglo:

- A los dos últimos se les puede sacar el `#[ignore]` para que corran en el CI.
- **El de CPU conviene dejarlo ignorado** y correrlo aparte, porque con el resto de los tests en paralelo podría fallar sin que haya un problema. Hay que actualizar el texto de su `#[ignore]`.
- El de CPU usa el servidor como un cliente cualquiera, así que sirve para cualquier solución que mantenga `Server::listen`. Los otros dos usan `ConnectionState`, y el de vencimiento también `handle_connection`: si la solución cambia esas partes, hay que adaptarlos, pero lo que comprueban tiene que seguir valiendo.

### Estado

| Verificación | Resultado |
|---|---|
| Backend: build con `-Dwarnings` | sin warnings |
| Backend: `cargo test` | 292 pasan, 0 fallan, 7 ignorados (4 de PrusaSlicer y 3 del problema de CPU) |
| Backend: `cargo clippy` y `cargo fmt --check` | sin avisos |
| 400 pedidos a la vez, con los dos arreglos | responde los 400 y `/health` sigue funcionando |
| Subida de 55 s | termina bien |
| Subida que se frena o conexión que no manda nada | se cierran a los 45 s |

Todas estas pruebas de red las hice contra el servidor real, con una base y una carpeta temporales. No subí un G-code real desde el navegador. Los tests de PrusaSlicer no los corrí en este paso.

### Pendientes

- **CPU con clientes lentos:** lo arregla Gonza. Después hay que revisar las secciones 2.2 y 5.8 de `ARQUITECTURA_Y_DECISIONES.md`.
- **Conexiones inactivas:** con 140 conexiones abiertas sin mandar nada, `/health` tardó 44,5 s, porque ocupan la cola hasta que vencen. Lo medí antes de los arreglos, que no cambian ese límite.
- **Para revisar:** son dos cosas que vi en el código y no probé. `try_read` no limita cuánto acumula en memoria mientras siguen llegando datos. Y si llegan dos pedidos juntos por la misma conexión, el segundo puede quedar esperando.
