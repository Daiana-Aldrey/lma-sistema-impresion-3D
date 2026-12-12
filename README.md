# Taller de Programacion {Rust Enjoyers}

## Integrantes

## Como usar 

A continuacion se detallan los pasos para compilar y ejecutar el programa.

# Sistema Web para Gestión y Programación de Trabajos de Manufactura Aditiva

Sistema para el **Laboratorio de Manufactura Aditiva (LMA)** de la FIUBA, desarrollado por el equipo **Rust Enjoyers** para Taller de Programación I.

Permite enviar solicitudes de impresión con sus modelos 3D, generar el G-code con PrusaSlicer, organizar los turnos en la agenda de impresoras, enviar correos y consultar estadísticas.

```
Navegador (Leptos, puerto 3000) ──HTTP──► Backend (Rust, puerto 8080) ──► PostgreSQL (puerto 5432)
```

---

## Índice

1. [Requisitos](#1-requisitos)
2. [Instalación](#2-instalación)
3. [Ejecutar el sistema](#3-ejecutar-el-sistema)
4. [Probar el flujo completo](#4-probar-el-flujo-completo)
5. [Tests automatizados](#5-tests-automatizados)
6. [API](#6-api)
7. [Configuración](#7-configuración)
8. [Estructura del proyecto](#8-estructura-del-proyecto)
9. [Decisiones técnicas](#9-decisiones-técnicas)
10. [Estimación de recursos](#10-estimación-de-recursos)
11. [Problemas frecuentes](#11-problemas-frecuentes)

---

## 1. Requisitos

Probado en **Ubuntu 24.04**.

| Herramienta | Para qué se usa | ¿Obligatoria? |
|---|---|---|
| Rust (`rustc` y `cargo`) | Compilar el backend y el frontend | Sí |
| Target `wasm32-unknown-unknown` | Compilar el frontend para el navegador | Sí |
| Trunk | Compilar y servir el frontend | Sí |
| PrusaSlicer | Generar el G-code a partir de los archivos STL | Sí, si el backend se ejecuta con `cargo run` (la imagen de Docker ya lo incluye) |
| Docker y Docker Compose | Ejecutar PostgreSQL y MailHog (y, si se quiere, también el backend) | Sí |

## 2. Instalación

### Rust

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

Elegir la opción por defecto. Después, **cerrar y volver a abrir la terminal** y verificar:

```bash
rustc --version
cargo --version
```

Si al compilar aparece un error de *linker* o de `cc`:

```bash
sudo apt install build-essential
```

### Soporte para WebAssembly y Trunk (frontend)

```bash
rustup target add wasm32-unknown-unknown
cargo install --locked trunk
```

La instalación de Trunk tarda varios minutos, porque se compila desde el código fuente.

### PrusaSlicer (slicer)

El backend ejecuta `prusa-slicer` por línea de comandos para convertir cada STL u OBJ subido en G-code, usando el perfil base `slicer/config.ini` y, cuando la solicitud elige una configuración rápida, cargando encima el perfil correspondiente de `slicer/presets/` (`rapido.ini`, `solido.ini`, `resistente.ini` o `vase.ini`). Si se usa `cargo run`, tiene que estar instalado en la máquina:

```bash
sudo apt update
sudo apt install prusa-slicer
```

Verificar que quedó disponible en la terminal:

```bash
prusa-slicer --help | head -1
```

Debe mostrar algo como `PrusaSlicer-2.9.4 ...`.

Para comprobar que el perfil base junto con una configuración rápida funciona, se puede generar un G-code a mano con cualquier STL:

```bash
prusa-slicer --export-gcode --load slicer/config.ini --load slicer/presets/rapido.ini --output /tmp/prueba.gcode modelo.stl
```

> Si PrusaSlicer se instaló de otra forma (por ejemplo, AppImage), indicar la ruta del ejecutable con la variable `SLICER_PROGRAM` (ver [Configuración](#7-configuración)):
> `SLICER_PROGRAM=/ruta/a/PrusaSlicer.AppImage cargo run`
>
> Con Docker no hace falta instalarlo: la imagen ya lo trae.

### Docker

Hace falta para ejecutar la base de datos PostgreSQL y MailHog, y opcionalmente el backend.

```bash
curl -fsSL https://get.docker.com | sh
sudo usermod -aG docker $USER
```

Cerrar la sesión y volver a entrar para que se aplique el permiso. Verificar:

```bash
docker run hello-world
docker compose version
```

> Si Docker se instaló desde los repositorios de Ubuntu y `docker compose version` dice que el comando no existe, instalar el plugin con `sudo apt install docker-compose-v2`.

### PostgreSQL

No hace falta instalarlo: corre en el contenedor `postgres` de Docker Compose. Para consultar la base desde la terminal se usa el `psql` que trae ese contenedor:

```bash
docker compose exec postgres psql -U lma_admin -d lma
```

## 3. Ejecutar el sistema

Se necesitan **dos terminales**: una para el backend y otra para el frontend. Antes, hay que levantar la base de datos.

### Preparar variables de entorno

Antes de iniciar por primera vez sobre una base vacía, copiar la plantilla de ejemplo:

```bash
cp .env.example .env
```

Completar `POSTGRES_PASSWORD` y poner esa misma contraseña en `DATABASE_URL`: las dos describen la misma base y **tienen que coincidir**. Revisar también `ADMIN_PASSWORD` (obligatoria si todavía no existe el superadministrador en la base; debe tener al menos **12 caracteres** y no ser una clave común). En desarrollo local con Docker Compose se levanta automáticamente **MailHog** (`http://localhost:8025`) para capturar y consultar todos los correos sin enviarlos a destinatarios reales; al correr con `cargo run` sin Docker se puede usar `SMTP_HOST=mock` para verlos en consola.

### Base de datos y MailHog

```bash
docker compose up -d postgres mailhog
```

> PostgreSQL crea el usuario y la contraseña **solo la primera vez**, cuando el volumen `postgres-data` está vacío. Si después se cambia `POSTGRES_PASSWORD`, la base sigue con la contraseña vieja y el backend falla con `password authentication failed`. En desarrollo se soluciona con `docker compose down -v` (borra los datos).

### Terminal 1: backend

Desde la raíz del proyecto. En `.env`, el host de `DATABASE_URL` es `postgres`, el nombre del contenedor, que solo existe dentro de Docker. Desde la máquina hay que usar `localhost`; las variables definidas en la terminal tienen prioridad sobre `.env`:

```bash
export DATABASE_URL=postgres://lma_admin:<POSTGRES_PASSWORD>@localhost:5432/lma
export SMTP_HOST=127.0.0.1 SMTP_PORT=1025 SMTP_TLS=none   # correos a MailHog
cargo run
```

Al arrancar, el backend se conecta a PostgreSQL y aplica las migraciones que falten. Cuando está listo, muestra:

```
[INFO] Connected to the database and migrations applied
[INFO] Server listening on http://0.0.0.0:8080
```

<details>
<summary><b>Alternativa: todo con Docker (frontend Nginx + backend + MailHog)</b></summary>

```bash
docker compose up --build
```

Docker Compose combina automáticamente `docker-compose.yml` con `docker-compose.override.yml` y levanta **cuatro servicios separados**:
- **`frontend`** (`Dockerfile.frontend`, Nginx sin privilegios en puerto `8080`): sirve los activos estáticos compilados y reenvía `/api/` hacia `app:8080` mediante `frontend/nginx.dev.conf`. Se abre en **http://localhost:8080** y no hace falta la terminal 2.
- **`app`** (`Dockerfile.backend`, API Rust + PrusaSlicer como usuario no-root `lma`).
- **`postgres`** (`postgres:17-alpine`): base PostgreSQL con volumen persistente `postgres-data` y *healthcheck*.
- **`mailhog`** (`mailhog/mailhog:v1.0.1`) en **http://localhost:8025** para inspeccionar todos los correos enviados desde `lab.ma@fi.uba.ar`.

La primera vez tarda unos minutos al compilar Trunk/WASM y Rust; después se reutiliza la caché por capas. La base se guarda en el volumen `postgres-data` y los archivos del contenedor en `lma-dev-data` (separados de `data/files/` usado por `cargo run`).

- Apagar: `docker compose down`
- Apagar y **borrar todos los datos de Docker** (base y archivos del contenedor): `docker compose down -v`. No borra `data/files/`.

En **test/producción (Docker Swarm + Traefik)** se usa únicamente `docker-compose.yml` (sin `override`), que publica `frontend` (`LMA_FRONTEND_IMAGE`) para `/` y `app` (`LMA_IMAGE`) para `/api`, apunta por `DATABASE_URL` al PostgreSQL externo, monta el volumen `lma-files` en `/app/data/files` y lee `ADMIN_PASSWORD_FILE` y `SMTP_PASSWORD_FILE` desde Docker secrets (`lma_admin_password` y `lma_smtp_password`).

> Usar `cargo run` **o** el contenedor `app`, no los dos a la vez: ambos usan el puerto 8080. Para frenar solo el contenedor: `docker compose stop app`.

</details>

### Terminal 2: frontend

```bash
cd frontend
trunk serve --open
```

La primera compilación tarda unos minutos. Después se abre el navegador en **http://localhost:3000**.

Trunk reenvía al backend todos los pedidos que empiezan con `/api/` (configurado en `frontend/Trunk.toml`), así que **el backend tiene que estar corriendo** para que la página funcione.

> **Por qué la página y la API tienen que estar en el mismo origen.** La sesión del personal viaja en una cookie (`lma_session`) que el navegador solo manda al mismo sitio del que vino la página, y el frontend pide la API con rutas relativas (`/api/v1/...`). En desarrollo con Trunk lo resuelve `frontend/Trunk.toml`, en Docker desarrollo lo resuelve el proxy de `frontend/nginx.dev.conf`, y en producción detrás de Traefik se enruta `/api` al backend y `/` al frontend en el mismo dominio.

### Sin Trunk: la página servida por el backend

```bash
cd frontend && trunk build --release && cd ..
cargo run
```

`trunk build` deja la página en `frontend/dist/`, que es la carpeta que el backend sirve por defecto. Se abre en **http://localhost:8080**.

## 4. Probar el flujo completo

### Desde el navegador

1. Abrir **http://localhost:3000**.
2. Completar el formulario y presionar **Enviar solicitud**.
3. Debe aparecer el mensaje *"Solicitud #N creada."* y la solicitud en la lista.
4. Probar un email inválido (por ejemplo, `hola@x`): debe mostrarse el error del backend.
5. Recargar la página: las solicitudes siguen apareciendo, porque se leen de la base.

### Verificar que los datos están en la base

```bash
docker compose exec postgres psql -U lma_admin -d lma -c "SELECT * FROM print_requests;"
```

### Usar una base temporal para las pruebas (opcional)

`subir_solicitud.sh` y `carga_concurrente.sh` guardan solicitudes en la base. Para no mezclarlas con los datos de desarrollo, apagar el backend (Ctrl + C), crear otra base en el mismo contenedor y volver a levantarlo desde la raíz apuntando a ella, con una carpeta de archivos temporal:

```bash
docker compose exec postgres createdb -U lma_admin lma_demo
DATABASE_URL=postgres://lma_admin:<POSTGRES_PASSWORD>@localhost:5432/lma_demo \
  FILES_DIR=/tmp/lma-demo/files cargo run
```

Con el backend corriendo, ejecutar los comandos y scripts de las secciones siguientes en otra terminal, también desde la raíz.

Para borrar los datos de prueba, apagar el backend y ejecutar `docker compose exec postgres dropdb -U lma_admin lma_demo` y `rm -rf /tmp/lma-demo`.

### Verificar el backend con `curl`

```bash
# Estado del servidor y de la base
curl http://localhost:8080/api/v1/health

# Crear una solicitud completa con un modelo propio: la crea, sube el archivo en
# segmentos y confirma el envío. Muestra el ticket.
./scripts/subir_solicitud.sh pieza.stl "Ana Pérez" ana@example.com

# Consultar su estado (reemplazar el ticket por el que mostró el script)
curl -X POST http://localhost:8080/api/v1/print-requests/status \
  -d "ticket=LMA-2026-11-00001" -d "email=ana@example.com"

# Error de validación (responde 400 y no se guarda nada)
curl -i -X POST http://localhost:8080/api/v1/print-requests \
  -d "name=Ana" -d "email=malo" -d "description=X" -d "params_unknown=true"

# Listar las solicitudes: hace falta iniciar sesión. La cookie se guarda en cookies.txt.
# (Reemplazar <ADMIN_PASSWORD> por la contraseña configurada en ADMIN_PASSWORD)
curl -c cookies.txt -d "login=LMAFIUBA" --data-urlencode "password=<ADMIN_PASSWORD>" http://localhost:8080/api/v1/auth/login
curl -b cookies.txt http://localhost:8080/api/v1/print-requests
```

### Verificar la concurrencia

**Varios clientes a la vez:** envía 20 solicitudes completas en paralelo, cada una con un STL de prueba que crea el script. Al final tiene que decir `Completas: 20 de 20`:

```bash
./scripts/carga_concurrente.sh
```

También se puede indicar la cantidad de clientes y el archivo que sube cada uno:

```bash
./scripts/carga_concurrente.sh 50 "/ruta/a/tu_pieza.stl"
```

**Un cliente lento no bloquea a los demás:** manda un pedido grande despacio y, mientras tanto, mide `/health`, que tiene que responder en milisegundos. La subida lenta termina con `HTTP 400`, porque no es una solicitud válida: así la prueba no guarda nada.

```bash
./scripts/cliente_lento.sh
```

También se puede probar con una conexión que no envía nada (requiere `sudo apt install netcat-openbsd`):

```bash
nc localhost 8080
```

Mientras sigue abierta, en otra terminal, esta petición debe responder al instante:

```bash
curl http://localhost:8080/api/v1/health
```

## 5. Tests automatizados

Los tests del backend que usan la base necesitan un PostgreSQL **exclusivo para tests**, indicado en `TEST_DATABASE_URL`. Cada test crea su propio esquema dentro de esa base; esos esquemas no se borran solos (para limpiar, borrar la base y crearla de nuevo).

```bash
# Una sola vez: crear la base de tests en el contenedor
docker compose exec postgres createdb -U lma_admin lma_test
export TEST_DATABASE_URL=postgres://lma_admin:<POSTGRES_PASSWORD>@localhost:5432/lma_test

# Backend (desde la raíz)
cargo test

# Tests ignorados: 5 necesitan PrusaSlicer instalado, por eso se corren de a uno
cargo test -- --ignored --test-threads=1

# Frontend: lector de JSON, codificación de formularios y manejo de errores
cd frontend
cargo test
```

## 6. API

Todas las rutas comienzan con `/api/v1`.

Acceso: **público**, **personal** (operador o superadmin, con sesión iniciada) o **superadmin**.

| Método | Ruta | Acceso | Descripción |
|---|---|---|---|
| `GET` | `/health` | Público | Estado del servidor y de la base (`200` si está operativa, `503` si la base no responde) |
| `POST` | `/print-requests` | Público | Crea una solicitud, todavía sin archivos |
| `GET` | `/print-requests` | Personal | Lista las solicitudes, de la más nueva a la más vieja |
| `POST` | `/print-requests/status` | Público | El estado de una solicitud, con `ticket` y `email` |
| `POST` | `/print-requests/{id}/submitted` | Público | Confirma que se subieron todos los archivos y genera el mail de recibida |
| `POST` | `/print-requests/{id}/approve` | Personal | Aprueba una solicitud pendiente |
| `POST` | `/print-requests/{id}/reject` | Personal | Rechaza una solicitud pendiente, con el motivo en `reason` |
| `POST` | `/print-requests/{id}/cancel` | Personal | Cancela una solicitud aprobada o en ejecución, con el motivo en `reason` |
| `PATCH` | `/print-requests/{id}/parameters` | Personal | Ajusta los parámetros de impresión |
| `POST` | `/print-requests/{id}/files/{n}/gcode` | Personal | Reemplaza el G-code de un archivo (`multipart/form-data`, campo `gcode`, máximo 50 MB) |
| `POST` | `/transfers/upload` | Público | Empieza a subir un modelo y devuelve el `transfer_id` |
| `POST` | `/transfers/upload/chunk` | Público | Sube un segmento del modelo |
| `POST` | `/transfers/download` | Personal | Empieza a descargar un modelo (`kind=stl`) o su G-code (`kind=gcode`) |
| `GET` | `/transfers/download/next` | Personal | Descarga el segmento siguiente, con `transfer_id` |
| `GET` | `/agenda` | Personal | Turnos entre `from` y `to` (`AAAA-MM-DD`, los dos incluidos) |
| `PATCH` | `/agenda/{id}` | Personal | Mueve un turno a otra impresora u horario |
| `POST` | `/agenda/{id}/{acción}` | Personal | `confirm`, `start`, `finish`, `fail` o `cancel` (con el motivo en `notes`) |
| `GET` | `/stats` | Personal | Estadísticas de un período |
| `GET` | `/notifications` | Personal | Mails generados y si ya se enviaron |
| `GET` | `/email-settings` | Superadmin | Con qué remitente salen los mails |
| `PATCH` | `/email-settings` | Superadmin | Cambia ese remitente |
| `POST` | `/auth/login` | Público | Inicia sesión con `login` (usuario o email) y `password` |
| `POST` | `/auth/logout` | Personal | Cierra la sesión |
| `GET` | `/auth/me` | Personal | El usuario de la sesión |
| `PATCH` | `/auth/password` | Personal | Cambia la contraseña propia y cierra las otras sesiones |
| `GET` | `/operators` | Superadmin | Lista los operadores |
| `POST` | `/operators` | Superadmin | Da de alta un operador |
| `PATCH` | `/operators/{id}` | Superadmin | Edita un operador (solo los campos enviados) |
| `PATCH` | `/operators/{id}/active` | Superadmin | Habilita o deshabilita un operador |
| `GET` | `/printers` | Personal | Lista las impresoras |
| `POST` | `/printers` | Superadmin | Agrega una impresora |
| `PATCH` | `/printers/{id}/status` | Personal | Cambia el estado de una impresora |
| `DELETE` | `/printers/{id}` | Superadmin | Da de baja una impresora |

Cualquier otra ruta `GET` que no empiece con `/api/` devuelve los archivos de la página.

### Enviar una solicitud

La página lo hace en estos pasos, y `scripts/subir_solicitud.sh` también:

1. **`POST /print-requests`**, como formulario (`application/x-www-form-urlencoded`). Responde `201` con la solicitud, en estado `pendiente` y todavía sin archivos.

   | Campo | Obligatorio | Límite |
   |---|---|---|
   | `name` | Sí | 100 caracteres |
   | `email` | Sí (con formato válido) | 254 caracteres |
   | `description` | Sí | 2000 caracteres |
   | Parámetros de impresión (`quality`, `material`, `supports`, `orientation`) | Todos, o `params_unknown=true` si falta alguno (`vase` no admite `supports=si`) | – |

2. **`POST /transfers/upload`** por cada archivo, con `print_request_id`, `name`, `total_size` y `copies`. Responde `201` con el `transfer_id`. Se aceptan hasta 20 archivos `.stl` u `.obj` por solicitud, de hasta 50 MB y entre 1 y 20 copias cada uno.
3. **`POST /transfers/upload/chunk`** por cada segmento de hasta 64 KB, en orden. El formato es `[número: u16][largo del id: u16][transfer_id][bytes]`, en big-endian. Con el último se valida el modelo: si es inválido responde `400`; si es válido, empieza a generarse el G-code.
4. **`POST /print-requests/{id}/submitted`**, cuando terminaron de subirse todos. Genera el mail de solicitud recibida.

> `created_at` se guarda en hora **UTC**.

### Sesión

`POST /auth/login` responde con el usuario y con el header `Set-Cookie: lma_session=...; HttpOnly; SameSite=Strict`, más `Secure` cuando el sitio se publica por HTTPS (ver `COOKIE_SECURE`). El navegador guarda la cookie y la manda sola en los pedidos siguientes. `HttpOnly` impide que el JavaScript de la página la lea, y `SameSite=Strict` impide que viaje en pedidos que salen de otro sitio.

Tras 5 intentos fallidos con el mismo usuario en 15 minutos, el login de ese usuario queda bloqueado 15 minutos: responde `429` con `Retry-After`, aunque la contraseña sea la correcta.

### Errores

Todos los errores responden con el formato `{"error": "mensaje"}`:

| Código | Cuándo |
|---|---|
| `400` | Datos inválidos o faltantes |
| `401` | Falta iniciar sesión, o la sesión venció |
| `403` | La sesión es válida pero el rol no alcanza |
| `404` | Ruta inexistente |
| `409` | Conflicto: por ejemplo, un email o usuario repetido |
| `429` | Demasiados intentos fallidos de inicio de sesión (incluye `Retry-After` en segundos) |
| `500` | Error interno (el detalle queda en el log del servidor) |
| `503` | Base de datos no disponible (en `/api/v1/health`) |

## 7. Configuración

El backend se configura con variables de entorno (o mediante un archivo `.env` local basado en `.env.example`). Cualquier variable también admite su variante `*_FILE` (por ejemplo `DATABASE_URL_FILE`, `ADMIN_PASSWORD_FILE` o `SMTP_PASSWORD_FILE`) para leer secretos montados por Docker Swarm. Casi todas tienen valor por defecto para desarrollo, **excepto `DATABASE_URL`**, que siempre es obligatoria, y **`ADMIN_PASSWORD`**, que es obligatoria al inicializar una base nueva sin superadministrador y debe cumplir la política de contraseñas (al menos 12 caracteres y sin claves comunes).

| Variable | Valor por defecto | Descripción |
|---|---|---|
| `LMA_IMAGE` / `LMA_FRONTEND_IMAGE` | `registry.fi.uba.ar/lma/proyecto-lma[-frontend]:0.1.0` | Imágenes usadas por `docker-compose.yml` en test/producción (Swarm) |
| `LMA_DOMAIN` | `lma.fi.uba.ar` | Dominio público usado en las reglas de Traefik |
| `HOST` | `0.0.0.0` | Dirección en la que escucha el servidor |
| `PORT` | `8080` | Puerto del servidor |
| `DATABASE_URL` | — (**obligatoria**) | Conexión a PostgreSQL: `postgres://usuario:clave@host:puerto/base`. En Docker el host es `postgres`; con `cargo run`, `localhost` |
| `TEST_DATABASE_URL` | — | Base exclusiva para `cargo test` |
| `POSTGRES_DB` / `POSTGRES_USER` / `POSTGRES_PASSWORD` | `lma` / `lma_admin` / — (**obligatoria**) | Base, usuario y contraseña que crea el contenedor `postgres` (solo con el volumen vacío) |
| `POSTGRES_PORT` | `5432` | Puerto de PostgreSQL publicado en `127.0.0.1` |
| `FILES_DIR` | `data/files` | Carpeta donde se guardan modelos 3D y G-code |
| `SLICER_PROGRAM` | `prusa-slicer` | Programa que se ejecuta para generar el G-code |
| `SLICER_PROFILE` | `slicer/config.ini` | Perfil base de impresión; los presets rápidos se buscan en `presets/` junto a este archivo |
| `STATIC_DIR` | `frontend/dist` | Carpeta con la página compilada que sirve el backend (en Docker, `/app/static`) |
| `CORS_ALLOWED_ORIGIN` | — (sin cabecera) | Origen permitido para CORS; vacío en despliegue de mismo origen |
| `ADMIN_USERNAME` | `LMAFIUBA` | Usuario del superadmin inicial |
| `ADMIN_EMAIL` | `lab.ma@fi.uba.ar` | Email del superadmin inicial |
| `ADMIN_PASSWORD` | — (**obligatoria** en base nueva) | Contraseña del superadmin inicial (mínimo 12 caracteres, sin claves triviales) |
| `SESSION_HOURS` | `8` | Cuántas horas dura una sesión |
| `COOKIE_SECURE` | `true` si `PUBLIC_URL` es `https://`, si no `false` | Atributo `Secure` de la cookie de sesión. Se puede forzar con `true` o `false` |
| `MAX_UPLOAD_BYTES` | `52428800` (50 MiB) | Tamaño máximo, en bytes, de cada archivo subido (STL, OBJ o G-code). Se valida al iniciar la subida y al recibir la petición |
| `SMTP_HOST` | — (deshabilitado; `mailhog` en Docker) | Servidor SMTP (`mailhog` en Compose, `mock` para consola local) |
| `SMTP_PORT` | `587` (`1025` en Docker) | Puerto del servidor SMTP |
| `SMTP_TLS` | `starttls` (`none` en Docker) | Modo de cifrado SMTP (`starttls`, `tls` o `none`) |
| `SMTP_USER` | — | Usuario SMTP (opcional) |
| `SMTP_PASSWORD` | — | Contraseña SMTP (opcional) |
| `SMTP_FROM` | `lab.ma@fi.uba.ar` | Remitente institucional de correo electrónico |
| `PUBLIC_URL` | `http://localhost:8080` | Dirección de la página para los links de los mails. **Cambiarla en producción**: la de por defecto solo funciona en la misma computadora |
| `TZ` | Zona del sistema | Zona horaria usada por la agenda (en Docker, `America/Argentina/Buenos_Aires`) |

> Los datos del superadmin se usan **solo la primera vez**, cuando todavía no existe. Cambiar estas variables después no modifica al superadmin ya creado: la contraseña se cambia desde *Mi cuenta*.

Ejemplo: `PORT=9000 cargo run`

Con Docker, el puerto publicado en la máquina se puede cambiar creando un archivo `.env` en la raíz con `APP_PORT=8081`. Ese archivo es personal y está excluido del repositorio.

## 8. Estructura del proyecto

```
.
├── .env.example             Plantilla de variables de entorno (copiar a .env)
├── Cargo.toml               Dependencias del backend
├── build.rs                 Recompila el backend cuando cambian las migraciones
├── Dockerfile               Imagen del backend (idéntica a `Dockerfile.backend`)
├── Dockerfile.backend       Imagen de producción del backend (API + PrusaSlicer, no-root)
├── Dockerfile.frontend      Imagen de producción del frontend (Nginx no-root en `:8080`)
├── docker-compose.yml       Stack de referencia para Swarm + Traefik (`frontend` y `app`)
├── docker-compose.override.yml Override local para desarrollo (builds, Nginx proxy `/api/`, PostgreSQL y MailHog)
├── scripts/                 Pruebas contra el servidor: subir una solicitud, carga y cliente lento
├── migrations/              Scripts SQL que crean y modifican las tablas
├── slicer/                  Perfil base (`config.ini`) y configuraciones rápidas (`presets/*.ini`)
├── src/                     Backend
│   ├── main.rs              Punto de entrada: configuración, base, slicer y servidor
│   ├── config.rs            Lectura de variables de entorno
│   ├── constants/           Horario del laboratorio, márgenes y límites
│   ├── api/
│   │   ├── router.rs        Enrutador: asocia cada ruta con su función y controla permisos
│   │   ├── print_requests.rs Solicitudes: alta, listado, aprobación, parámetros, STL y G-code
│   │   ├── agenda.rs        Impresoras y turnos
│   │   └── users.rs         Sesión, operadores y Mi cuenta
│   ├── db/
│   │   ├── types.rs         Alias de tipos de PostgreSQL (`PgPool`, `Postgres`, formato UTC)
│   │   ├── database.rs      Conexión a PostgreSQL, migraciones, bloqueo asesor y limitador de intentos de login
│   │   ├── print_requests.rs Solicitudes, archivos y piezas
│   │   ├── agenda.rs        Impresoras y turnos
│   │   └── users.rs         Usuarios y sesiones
│   ├── models/              Solicitud de impresión, agenda, usuarios y planificador
│   ├── service/             Reglas que combinan varias operaciones (agenda, autenticación)
│   ├── slicer/              Validación de STL y generación del G-code con PrusaSlicer
│   ├── protocol/            Transferencia de archivos por segmentos
│   ├── server/              Adaptador HTTP (`tiny_http`), tipos HTTP, multipart y estáticos
│   └── utils/               Errores, logger y rate limiter de autenticación
└── frontend/                Frontend (proyecto independiente)
    ├── Cargo.toml
    ├── Trunk.toml           Puerto 3000 y reenvío de /api/ al backend
    ├── nginx.conf           Configuración Nginx para producción/Swarm (puerto 8080)
    ├── nginx.dev.conf       Configuración Nginx para Docker desarrollo (proxy `/api/` a `app:8080`)
    ├── index.html
    ├── tailwind.css         Utilidades CSS empaquetadas localmente (sin CDN)
    ├── style.css
    ├── agenda.css
    └── src/
        ├── main.rs          App: encabezado, pie y elección de página
        ├── pages/           Inicio, formulario y consulta de solicitudes, guía y página del laboratorio
        ├── components/      Agenda de impresoras (con íconos SVG locales)
        ├── params.rs        Opciones de los parámetros de impresión
        ├── api.rs           Pedidos HTTP al backend
        ├── calendar.rs      Fechas y horas
        └── json.rs          Lector de JSON
```

## 9. Decisiones técnicas

- **Servidor HTTP en el backend (`tiny_http`):** reemplaza al parser TCP artesanal manteniendo el modelo síncrono con **4 workers** (`std::thread`) y cierre ordenado ante `SIGTERM`/`SIGINT` mediante `server.unblock()`. Se evaluaron **`tiny_http`** frente a **`rouille`** (y frente a frameworks asíncronos como `axum`/`actix-web`):
  - Se eligió `tiny_http` porque resuelve directamente el protocolo HTTP/1.1 estándar detrás de un proxy reverso (`Transfer-Encoding: chunked`, *keep-alive*, cabeceras múltiples, `Content-Length` explícito y límite máximo configurable `MAX_UPLOAD_BYTES`) conservando intacto el enrutador, los permisos y las pruebas unitarias existentes, sin introducir un runtime async en la capa HTTP ni duplicar helpers de JSON/cookies/multipart que ya aporta `rouille` (que internamente también usa `tiny_http`).
- **Cliente HTTP en el frontend (`reqwest` sobre WASM):** reemplaza las llamadas directas con `web-sys` (`fetch_with_request`) en un cliente unificado (`frontend/src/api.rs`, compartido por la agenda). Frente a mantener `web-sys` directo, se eligió `reqwest` conforme a la recomendación del trabajo práctico por ofrecer una interfaz uniforme para formularios, segmentos binarios y `multipart/form-data` (G-code del operador), resolviendo rutas relativas `/api/v1/...` sobre `window.location().origin()` y enviando `fetch_credentials_same_origin()` para preservar la cookie `HttpOnly` detrás de Nginx y Traefik.
- **Réplica única detrás del proxy reverso (`replicas: 1`):** con el volumen relevado del LMA (**10 a 20 pedidos/mes**), una réplica del backend en `docker-compose.yml` cubre con holgura la carga y evita sincronizar en red las sesiones de subida fragmentada ni el cerrojo del planificador. Si en el futuro se escalara a `replicas >= 2`, esas estructuras en memoria deberán persistirse/coordinarse en PostgreSQL.
- **Base de datos PostgreSQL:** reemplazó a SQLite por requisito de la infraestructura de FIUBA. Corre como un servicio aparte y el backend se conecta con `DATABASE_URL`, así el mismo binario sirve en desarrollo, test y producción. Las migraciones se aplican al arrancar. Para conservar el comportamiento que tenía SQLite, las transacciones de escritura se ejecutan de a una con un bloqueo asesor (`pg_advisory_xact_lock`); las lecturas siguen siendo concurrentes.
- **`sqlx` y `tokio`:** `sqlx` es asíncrono, por lo que el backend usa un entorno de `tokio` **únicamente para ejecutar las consultas a la base**. El servidor HTTP (`tiny_http`) y los hilos trabajadores siguen siendo síncronos.
- **Sin `serde`:** la lectura de formularios, la generación de JSON (backend) y la lectura de JSON (frontend) están implementadas con la biblioteca estándar.
- **Formato de los datos:** el frontend envía los datos como formulario web (`clave=valor&...`), binario (`Vec<u8>`) en transferencias por segmentos o `multipart/form-data` para G-code manual, y el backend responde en JSON o flujo binario.

### Crates utilizados

| Crate | Dónde | Uso |
|---|---|---|
| `tiny_http` | Backend | Servidor HTTP/1.1 síncrono detrás del proxy reverso |
| `chrono` | Backend | Fechas del logger y timestamps UTC |
| `ctrlc` | Backend | Captura de `SIGTERM`/`SIGINT` para cierre ordenado en contenedores |
| `sqlx` | Backend | Acceso a PostgreSQL y migraciones |
| `tokio` | Backend | Entorno para ejecutar las consultas de `sqlx` |
| `leptos` | Frontend | Interfaz web |
| `reqwest` | Frontend | Cliente HTTP WASM (`fetch` unificado, binario y `multipart`) |
| `web-sys`, `wasm-bindgen`, `wasm-bindgen-futures` | Frontend | Acceso a DOM, `File`, `Blob`, `Location` y `Storage` del navegador |

## 10. Estimación de recursos

Según el relevamiento realizado con el Laboratorio de Manufactura Aditiva (minuta del 6 de octubre de 2026), el volumen habitual de operación es de **10 a 20 pedidos por mes** (120 a 240 pedidos por año) sobre un parque de **10 impresoras** (9 operativas Kuttercraft PK3 y 1 destinada a investigación).

### Volumen de correos electrónicos y justificación de cola

Cada solicitud emite como máximo **2 correos** si se rechaza (`recibida` y `rechazada`) o **4 correos** en un ciclo completo (`recibida`, `aprobada`, `inicio` y `listo` o `cancelada`), deduplicados por `(print_request_id, kind)`:

| Escenario | Pedidos | Correos generados | Promedio por día hábil |
|---|---|---|---|
| **Operación habitual** | 10 a 20 / mes | **40 a 80 / mes** (480 a 960 / año) | ~2 a 4 / día |
| **Pico académico (3×)** | 30 a 60 / mes | **120 a 240 / mes** | ~6 a 12 / día |

**Evaluación de arquitectura de cola:** con un caudal de ~2 a 12 correos diarios no se justifica incorporar un broker de mensajería externo (como RabbitMQ o Kafka). La **bandeja de salida transaccional en base de datos** (tabla `notifications` + hilo trabajador con reintentos cada 60 s) desacopla los pedidos HTTP del servidor SMTP, evita pérdida de avisos ante fallas transitorias y mantiene la operación simple. *(Al pasar a PostgreSQL con múltiples réplicas, basta usar un trabajador único o bloqueo SQL por fila).*

### Almacenamiento de archivos y persistencia

Suponiendo un promedio de **1 a 3 archivos por pedido** (120 a 720 modelos/año para 120–240 pedidos/año):

| Tipo de archivo | Formato | Tamaño promedio | Máximo permitido | Cantidad anual estimada | Persistencia y retención |
|---|---|---|---|---|---|
| Modelos 3D subidos | STL / OBJ | ~1–10 MB | `50 MiB` (`MAX_UPLOAD_BYTES`, hasta 20 por pedido) | 120 a 720 / año | Persistente en volumen dedicado (`/app/data/files`); depurable/archivable tras finalizar o rechazar el pedido |
| G-code automático | Texto plano (`.gcode`) | ~2–25 MB | Sin tope fijo (limitado por modelo) | 120 a 720 / año | Persistente durante ciclo activo; **regenerable** desde el modelo + preset si se archiva |
| G-code de operador | Texto plano (`.gcode`) | ~2–25 MB | `50 MiB` (`MAX_UPLOAD_BYTES`) | Fracción menor de pedidos ajustados | Persistente (no regenerable automáticamente); igual retención que el pedido |
| Reportes / exportaciones | — | No aplica hoy | No aplica | Bajo demanda | Efímeros (generados al vuelo sin persistir en disco) |

- **Capacidad anual estimada:** entre **~0,4 GB y ~25 GB por año** en operación normal; asignar **20 a 50 GB** al volumen persistente `lma-files` (`/app/data/files` en `docker-compose.yml`) cubre 1 a 2 años completos con margen holgado antes de requerir purga o archivado.

### Requisitos estimados de cómputo, costos externos y operación

- **Recursos estimados por entorno:** `1–2 vCPU` y `1–2 GB RAM` totales para el stack completo (`frontend` Nginx consume < 50 MB RAM, `app` en reposo < 100 MB RAM con picos breves al ejecutar `PrusaSlicer`, y `postgres` < 256 MB RAM para el volumen actual).
- **Costos de servicios externos:** **$0**. Toda la aplicación y sus herramientas son software libre/abierto (Rust/crates con licencias MIT/Apache-2.0, `PrusaSlicer`, PostgreSQL, Nginx, MailHog) y se compilan activos locales sin CDNs ni APIs pagas externas; el correo en producción utiliza el servidor SMTP institucional de FIUBA.
- **Operación, monitoreo y respaldos:**
  - *Salud y logs:* el backend y el frontend emiten logs a `stdout`/`stderr` (`docker service logs` / `docker compose logs`) y exponen verificación de salud (`/api/v1/health`, devuelve `200 OK` o `503 Service Unavailable` si falla `SELECT 1` contra PostgreSQL).
  - *Respaldo y restauración:* respaldar periódicamente la base PostgreSQL (`pg_dump -Fc "$DATABASE_URL" > lma_backup.dump`) junto con el volumen `lma-files` (`/app/data/files`). Para restaurar, levantar una base vacía y ejecutar `pg_restore -d "$DATABASE_URL" lma_backup.dump` manteniendo `/app/data/files` sincronizado.

## 11. Problemas frecuentes

**`address already in use` al iniciar el backend o Docker**
Otro programa usa el puerto 8080; por ejemplo, un `cargo run` que quedó abierto. Detenerlo con `Ctrl+C`, o identificarlo con:

```bash
sudo ss -ltnp | grep 8080
```

**El G-code no se genera y el log muestra `no se pudo ejecutar 'prusa-slicer'`**
PrusaSlicer no está instalado o no está en el `PATH`. Instalarlo con `sudo apt install prusa-slicer` (ver [Instalación](#prusaslicer-slicer)) o indicar la ruta con `SLICER_PROGRAM`. Los archivos que quedaron pendientes se vuelven a procesar al reiniciar el backend.

**La página muestra "no se pudo conectar con el servidor"**
El backend no está corriendo. Iniciarlo con `cargo run` en la raíz del proyecto.

**El backend no arranca: `password authentication failed`**
`DATABASE_URL` no coincide con `POSTGRES_PASSWORD`, o se cambió la contraseña después de crear el volumen. En desarrollo: `docker compose down -v` y volver a levantar.

**`cargo run` no encuentra la base (`failed to lookup address information`)**
`DATABASE_URL` tiene el host `postgres`, que solo existe dentro de Docker. Con `cargo run`, usar `localhost`.

**`address already in use` en el puerto 5432**
Hay un PostgreSQL instalado en la máquina. Cambiar `POSTGRES_PORT` en `.env` (por ejemplo, `5433`) y usar ese puerto en `DATABASE_URL`.

**Una página muestra "error interno del servidor"**
El detalle está en el log del backend (la terminal de `cargo run` o `docker compose logs -f app`). Las líneas `response failed ... 500` que muestra `trunk serve` solo indican que el backend respondió con error.

**Los tests fallan con `TEST_DATABASE_URL debe apuntar a una base PostgreSQL...`**
Falta exportar `TEST_DATABASE_URL` (ver [Tests automatizados](#5-tests-automatizados)).

**El backend no arranca después de cambiar una migración**
`sqlx` detecta que una migración ya aplicada fue modificada. Volver a dejarla como estaba, o en desarrollo borrar la base y volver a intentar:

```bash
docker compose down -v
```

> Las migraciones que ya están en `main` **no se modifican**: para cambiar la estructura de la base, se agrega una migración nueva (`0002_...sql`, `0003_...sql`).

**El editor marca en rojo `sqlx::migrate!` pero `cargo build` compila**
Es un problema del editor. Reiniciar rust-analyzer: `Ctrl+Shift+P` → *rust-analyzer: Restart server*.