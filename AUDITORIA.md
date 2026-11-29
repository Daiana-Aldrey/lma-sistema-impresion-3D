# 🔍 Informe de Auditoría Técnica — Repositorio `262C-Rust-Enjoyers`

**Autor:** Arquitectura de Software Senior / Experto en Rust  
**Fecha:** 26 de noviembre de 2026  
**Estado:** Solo diagnóstico (no se modificó código todavía)

---

## 1. Estado General

- **Salud del proyecto:** El proyecto compila limpio (`cargo check --all-targets` sin errores), tiene una arquitectura por capas bien definida (`api → service → db + models`), uso correcto de `Result`/`ApplicationError` en rutas de producción (sin `.unwrap()` que pueda paniquear fuera de tests), y pruebas unitarias extensas.
- **Dependencias:** `cargo machete` no encontró dependencias sin usar en `Cargo.toml`.
- **Clippy:** ~319 warnings en el binario y ~412 en tests (con `-W clippy::pedantic -W clippy::nursery`). No hay errores. Las categorías dominantes son: `variables` (134), `unnecessary` (74), `casting` / `cast_possible_truncation` (43), y `needless_pass_by_value` (13). La mayoría están en código de prueba o en `protocol/transfer_registry.rs`. No hay `#[allow(dead_code)]` ni `#[allow(unused)]` escondiendo problemas.

---

## 2. Críticos (Riesgo de Panic, Bugs o Violación de Arquitectura)

### Crítico 1 — Lógica de serialización de transporte filtrada al núcleo del dominio

**Archivos y líneas exactas:**
- `src/models/user.rs:52-69` (`User::to_json`)
- `src/models/print_request.rs:64-78` (`PrintParameters::json_fields`)
- `src/models/print_request.rs:121-134` (`UpdatedParameters::to_json`)
- `src/models/print_request.rs:142-153` (`PrintRequest::to_json_with_files`)

**Problema:** Los modelos de dominio conocen el formato de salida JSON (armado manual de strings). Esto acopla el núcleo del negocio a un detalle de transporte/serialización, violando la separación de capas. Si cambia el contrato de la API, hay que tocar modelos de dominio.

**Cómo solucionarlo (fragmento):**

```rust
// src/models/user.rs — ELIMINAR este impl
// impl User { pub fn to_json(&self) -> String { ... } }

// src/api/users.rs — construir aquí la respuesta
pub(super) fn current_user(request: &Request, database: &Database) -> Result<String, ApplicationError> {
    let user = authenticate(request, database)?;
    // serialización vive en la API, no en el dominio
    Ok(json_response(200, &format!("{{\"user\":{}}}", user_to_json(&user))))
}
```

*(Alternativa a más largo plazo: agregar `serde` y derive `Serialize` solo en structs de transporte de la capa API.)*

### Crítico 2 — Primitive Obsession: identificadores como `i64` crudos

**Archivos y líneas exactas:**
- `src/models/print_request.rs:82` — `pub id: i64` (y `file_number: i64` en `FileKey`)
- `src/models/user.rs:41` — `pub id: i64`
- `src/db/agenda.rs` y `src/service/` reciben/pasan `i64` sin distinción entre `RequestId`, `UserId`, `PieceId`, `PrinterId`.

**Problema:** El compilador no impide mezclar identificadores de distinto dominio (pasar un `user.id` donde se espera un `print_request_id`). Es un clásico *primitive obsession*.

**Cómo solucionarlo (fragmento):**

```rust
// src/models/ids.rs (nuevo)
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RequestId(pub i64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UserId(pub i64);

// Usar en dominios en lugar de i64 plano
pub struct PrintRequest { pub id: RequestId, ... }
```

### Crítico 3 — Estados de dominio representados como `String`

**Archivos y líneas exactas:**
- `src/models/print_request.rs:88` — `pub status: String` ('pendiente' | 'aprobada' | 'en_ejecucion' | 'finalizada')
- `src/models/print_request.rs:188` — `pub status: String` en `Piece`

**Problema:** Strings mágicos sin validación en el tipo. Cualquier texto compila y llega a la base/API.

**Cómo solucionarlo (fragmento):**

```rust
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub enum PrintRequestStatus {
    Pendiente, Aprobada, EnEjecucion, Finalizada,
}

impl PrintRequestStatus {
    pub fn as_str(&self) -> &'static str { ... }
    pub fn parse(s: &str) -> Option<Self> { ... }
}

pub struct PrintRequest { pub status: PrintRequestStatus, ... }
```

### Nota de concurrencia (no es un panic, pero vale mención)

**Archivo y línea:** `src/main.rs:76-83`

```rust
std::thread::spawn(move || loop {
    std::thread::sleep(AUTO_START_INTERVAL);
    if let Err(err) = agenda_service::start_due(&database, &email_notifier) { ... }
    transfers.reap_dead(std::time::Duration::from_secs(300));
});
```

**Problema:** Un hilo dedicado hace *polling* bloqueante cada 30 s. Funciona, pero es un ciclo de vida de hilo suelto fuera del servidor. No es un panic (corre en su propio hilo y usa `if let Err`), pero sería más limpio integrarlo al planificador de agenda o al menos documentar el trade-off.

---

## 3. Mejoras de Idiomatismo y Diseño

| Anti-patrón | Dónde | Propuesta de refactorización |
|---|---|---|
| **Pub excesivo en dominio** | `src/models/user.rs`, `src/models/print_request.rs`, `src/models/print_file.rs` | Muchos campos `pub` (`username`, `email`, `status`, `id`). Para modelos de dominio usados internamente, usar `pub(crate)` y exponer constructores/accesores controlados. |
| **Config con todos los campos `pub`** | `src/config.rs:55-100` (`ServerConfiguration`) | Aceptable por ser struct de arranque, pero los campos podrían ser privados con getters si se quiere encapsular validación. |
| **`ApplicationError` con `String`** | `src/utils/error.rs:3-11` | El enum es tipado (bueno), pero cada variante lleva un `String`. Para errores de dominio reutilizables, considerar variantes sin payload o tipos más estructurados; no es bloqueante. |
| **`.clone()` para eludir borrow checker** | ~36 usos fuera de tests; ejemplo `src/service/print_requests_service.rs:36` (`new_request.email.clone()`) | No hay abuso generalizado. Revisar cada `.clone()`: si solo se necesita lectura, usar `&String` / `&str`. |
| **Getters/Setters estilo Java** | No detectados (`get_x`/`set_x`) | Los enums usan `as_str()`/`parse()` — idiomático. Mantener. |
| **`Box<dyn Trait>` innecesario** | No detectado (grepeo sin coincidencias) | Excelente: todo el polimorfismo es estático (`impl Trait`/genéricos). |
| **Manejo de errores genérico** | No hay `Box<dyn Error>` ni `String` como error de dominio | `ApplicationError` es un enum tipado. Correcto. |

---

## 4. Auditoría de Comentarios

### Comentarios de calidad (mantener, son el "por qué" y reglas de negocio)

- `src/config.rs:9-13` — explica por qué se activan solo ciertas features de `sqlx`. **Mantener.**
- `src/models/print_request.rs:24-27` — explica `params_unknown` y el flujo de parámetros opcionales. **Mantener.**
- `src/db/agenda.rs:4-5` — delimita responsabilidades: DB lee/escribe, reglas en `service::agenda_operations`. **Mantener.**
- `src/server/server.rs:57` — documenta el pipeline 3-stage del servidor. **Mantener.**

### Comentarios ruidosos / obvios a considerar eliminar o reducir

No hay comentarios tipo `// suma 1 al contador` ni Javadoc generado línea por línea. Los comentarios existentes son, en general, cortos y en lenguaje natural. Puntos menores:

- `src/api/agenda.rs:65-66` — `// El operador ya aceptó el aviso de "fuera de horario laboral".` es redundante con el nombre de la variable `allow_outside_hours`. Puede simplificarse o borrarse.
- Algunos comentarios en `src/models/lma/printer.rs` (líneas 80-138) explican *qué* hace cada método de forma obvia (`// Libera un turno...`). Se pueden comprimir a una frase del *por qué*.

### Donde falta explicar una decisión de diseño o trade-off

- `src/server/server.rs` — No explica por qué se eligió un servidor HTTP propio con thread pool en lugar de `axum`/`actix`/`tokio`. Vale un comentario de una frase en `Server::bind` o `listen`.
- `src/main.rs:76-83` — El hilo de polling con `std::thread::sleep` carece de comentario sobre por qué no se integra al scheduler existente.
- `src/db/database.rs:16-20` — Los campos `pub(super)` y la estructura `Transaction` con `_context: EnterGuard` merecen una frase sobre el orden de drop y por qué sqlx lo necesita (ya hay un comentario en líneas 63-65, bueno).

---

## 5. Código Muerto y Limpieza

- **Sin dependencias sin usar** (`cargo machete` limpio).
- **Sin `#[allow(dead_code)]` ni `#[allow(unused)]`.**
- `#[allow(clippy::module_inception)]` en 3 archivos (`src/server/mod.rs:5`, `src/models/scheduler/mod.rs:4`, `src/slicer/mod.rs:5`). Es legítimo (módulo con el mismo nombre que el archivo), pero podría evitarse renombrando el archivo o el módulo si se quiere eliminar el `allow`. Bajo prioridad.
- `#[allow(clippy::too_many_arguments)]` en `src/api/router.rs:209` — solo en código de test (`test_support`). Aceptable.
- Comentario de prueba documentando funcionalidad eliminada: `src/api/print_requests.rs:266` `test_separate_stl_upload_no_longer_exists`. Útil como documentación de por qué esa ruta devuelve 404. Mantener.

---

## Siguientes pasos

El reporte está completo. **¿Qué bloque de problemas quieres que corrija primero?**

Opciones sugeridas (elige una o más):

1. **Violación de capas** — quitar `to_json()`/serialización de los modelos de dominio (Crítico 1).
2. **Primitive Obsession** — introducir newtypes para IDs y un `enum` para estados (Críticos 2 y 3).
3. **Clippy** — reducir las ~319/412 warnings (casting, needless_pass_by_value, variables).
4. **Visibilidad** — revisar `pub` excesivo en dominio y configuración.
5. **Comentarios** — limpiar ruido y agregar el "por qué" en el servidor y el hilo de polling.

Indícame el número o el nombre del bloque y avanzo con el código.