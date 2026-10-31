mod api;
mod calendar;
mod components;
mod format;
mod json;

use std::time::Duration;

use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;
use web_sys::File;

use api::{PrintFile, PrintRequest, SlicingStatus, UploadError};
use components::agenda::PrinterAgenda;

const MAPS_URL: &str = "https://www.google.com/maps/search/?api=1&query=Facultad+de+Ingenier%C3%ADa+UBA+Av.+Paseo+Col%C3%B3n+850+Buenos+Aires";
const FORM_HASH: &str = "#solicitar";
const STAFF_HASH: &str = "#laboratorio";

// Acceso provisorio del personal del laboratorio. OJO: se controla solo en el navegador
// (cualquiera puede leer estos valores en el .wasm) y la API sigue abierta. Sirve para que
// la página pública no muestre los datos, pero no protege nada: hace falta autenticación
// en el backend para eso.
const STAFF_USER: &str = "LMAFIUBA";
const STAFF_PASSWORD: &str = "123456";

/// Cada cuánto se vuelve a pedir la lista mientras haya algún G-code generándose.
const POLL_INTERVAL: Duration = Duration::from_secs(5);
/// El mensaje del slicer puede ser toda la ayuda de PrusaSlicer: se muestra solo el principio.
const MAX_SLICING_ERROR_CHARS: usize = 200;

fn main() {
    leptos::mount::mount_to_body(App);
}

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Home,
    Form,
    Staff,
}

fn current_page() -> Page {
    let hash = window().location().hash().unwrap_or_default();
    match hash.as_str() {
        FORM_HASH => Page::Form,
        STAFF_HASH => Page::Staff,
        _ => Page::Home,
    }
}

#[component]
fn App() -> impl IntoView {
    let page = RwSignal::new(current_page());
    // Vive en App y no en la página del laboratorio para que la sesión siga abierta
    // si se va al inicio y se vuelve. Al recargar la página se pierde.
    let logged_in = RwSignal::new(false);

    let _ = window_event_listener(leptos::ev::hashchange, move |_| {
        page.set(current_page());
        window().scroll_to_with_x_and_y(0.0, 0.0);
    });

    view! {
        <header class="topbar">
            <div class="topbar-inner">
                <div class="lab">
                    <a class="lab-name" href="#">"Laboratorio de Manufactura Aditiva"</a>
                    <a
                        class="location"
                        href=MAPS_URL
                        target="_blank"
                        rel="noopener noreferrer"
                        title="Ver en el mapa"
                    >
                        <svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true">
                            <path
                                fill="currentColor"
                                d="M12 2a7 7 0 0 0-7 7c0 5.25 7 13 7 13s7-7.75 7-13a7 7 0 0 0-7-7zm0 9.5A2.5 2.5 0 1 1 12 6.5a2.5 2.5 0 0 1 0 5z"
                            />
                        </svg>
                        "Av. Paseo Colón 850, CABA"
                    </a>
                </div>
                <img class="logo" src="/logo-fiuba.png" alt="FIUBA - Facultad de Ingeniería, UBA" />
            </div>
        </header>

        {move || match page.get() {
            Page::Home => view! { <Home /> }.into_any(),
            Page::Form => view! { <RequestPage /> }.into_any(),
            Page::Staff => view! { <StaffPage logged_in=logged_in /> }.into_any(),
        }}

        <footer>
            "Facultad de Ingeniería · Universidad de Buenos Aires"
            <a class="staff-link" href=STAFF_HASH>"Acceso del laboratorio"</a>
        </footer>
    }
}

#[component]
fn Home() -> impl IntoView {
    view! {
        <section class="hero">
            <div class="hero-inner">
                <div class="hero-text">
                    <span class="eyebrow">"Impresión 3D en la facultad"</span>
                    <h1>"¿Tenés una idea? " <span class="accent">"La imprimimos."</span></h1>
                    <p class="lead">
                        "El laboratorio imprime piezas para estudiantes, docentes e investigadores "
                        "de FIUBA: prototipos, repuestos, maquetas y piezas para tus trabajos "
                        "prácticos o proyectos. Subí tu modelo y nosotros nos encargamos del resto."
                    </p>
                    <div class="hero-actions">
                        <a class="button button-large" href=FORM_HASH>"Solicitar impresión"</a>
                    </div>
                </div>
                <PrinterIllustration />
            </div>
        </section>

        <section class="steps">
            <h2>"¿Cómo funciona?"</h2>
            <div class="steps-grid">
                <article class="step">
                    <span class="step-number">"1"</span>
                    <h3>"Mandá tu modelo"</h3>
                    <p>"Completá el formulario con tus datos, contanos qué necesitás y subí el archivo STL."</p>
                </article>
                <article class="step">
                    <span class="step-number">"2"</span>
                    <h3>"Lo imprimimos"</h3>
                    <p>"El laboratorio revisa el modelo, lo prepara y lo imprime. Te escribimos si hace falta algún ajuste."</p>
                </article>
                <article class="step">
                    <span class="step-number">"3"</span>
                    <h3>"Retirás tu pieza"</h3>
                    <p>"Cuando esté lista te avisamos por email para que la pases a buscar por el laboratorio."</p>
                </article>
            </div>
        </section>

        <section class="cta-band">
            <h2>"¿Listo para imprimir?"</h2>
            <a class="button button-light button-large" href=FORM_HASH>"Solicitar impresión"</a>
        </section>
    }
}

/// Dibujo de una impresora armando una pieza capa por capa (la animación está en el CSS).
#[component]
fn PrinterIllustration() -> impl IntoView {
    let layers = (0..10)
        .map(|index| {
            let height = f64::from(index) / 9.0;
            let width = 70.0 + 40.0 * (height * std::f64::consts::PI).sin() + 20.0 * height;
            let y = 246.0 - 14.0 * f64::from(index);
            let class = if index % 2 == 0 {
                "layer"
            } else {
                "layer layer-alt"
            };
            view! { <rect class=class x=160.0 - width / 2.0 y=y width=width height="12" rx="4" /> }
        })
        .collect_view();

    view! {
        <svg class="printer" viewBox="0 0 320 300" role="img" aria-label="Impresora 3D imprimiendo una pieza">
            <defs>
                <clipPath id="printed">
                    <rect class="printed-area" x="0" y="120" width="320" height="140" />
                </clipPath>
            </defs>
            <circle class="backdrop" cx="160" cy="150" r="148" />
            <rect class="frame" x="30" y="30" width="12" height="244" rx="4" />
            <rect class="frame" x="278" y="30" width="12" height="244" rx="4" />
            <rect class="frame" x="30" y="24" width="260" height="14" rx="5" />
            <rect class="bed" x="56" y="260" width="208" height="12" rx="4" />
            <g class="piece" clip-path="url(#printed)">{layers}</g>
            <g class="gantry">
                <rect class="frame" x="36" y="94" width="248" height="8" rx="4" />
                <g class="carriage">
                    <rect class="head" x="140" y="84" width="40" height="28" rx="6" />
                    <path class="nozzle" d="M152 112 h16 l-5 10 h-6 z" />
                </g>
            </g>
        </svg>
    }
}

#[component]
fn RequestPage() -> impl IntoView {
    view! {
        <main>
            <a class="back" href="#">"← Volver"</a>
            <section class="intro">
                <h1>"Solicitud de impresión 3D"</h1>
                <p>
                    "Completá tus datos, contanos qué pieza necesitás y adjuntá el modelo en "
                    "formato STL. El laboratorio te va a contactar por email."
                </p>
            </section>

            <NewRequestForm />

            <aside class="notice">
                <svg class="notice-icon" viewBox="0 0 48 48" width="44" height="44" aria-hidden="true">
                    <circle cx="24" cy="24" r="21" fill="none" stroke="currentColor" stroke-width="3" />
                    <circle cx="24" cy="24" r="15" fill="none" stroke="currentColor" stroke-width="1.5" opacity="0.5" />
                    <circle cx="24" cy="24" r="10" fill="none" stroke="currentColor" stroke-width="1.5" opacity="0.5" />
                    <circle cx="24" cy="24" r="5" fill="currentColor" />
                </svg>
                <div>
                    <h2>"Sin costo monetario"</h2>
                    <p>
                        "La impresión es gratuita. A cambio, por cada metro de filamento que se use "
                        "en tu pieza, te pedimos que traigas "
                        <strong>"un metro de filamento"</strong>
                        " cuando la vayas a retirar. Así el laboratorio puede seguir imprimiendo para todos."
                    </p>
                </div>
            </aside>
        </main>
    }
}

#[component]
fn NewRequestForm() -> impl IntoView {
    let name = RwSignal::new(String::new());
    let email = RwSignal::new(String::new());
    let description = RwSignal::new(String::new());
    let stl_input = NodeRef::<html::Input>::new();
    let file_name = RwSignal::new(None::<String>);

    let sending = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let success = RwSignal::new(None::<String>);

    let on_submit = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();

        error.set(None);
        success.set(None);

        let file = match selected_file(&stl_input) {
            Ok(file) => file,
            Err(message) => {
                error.set(Some(message));
                return;
            }
        };

        sending.set(true);

        spawn_local(async move {
            let result = api::create_print_request(
                &name.get_untracked(),
                &email.get_untracked(),
                &description.get_untracked(),
            )
            .await;

            match result {
                Ok(created) => match api::upload_stl(created.id, &file).await {
                    Ok(()) => {
                        success.set(Some(format!(
                            "Solicitud #{} creada con su archivo STL.",
                            created.id
                        )));
                        name.set(String::new());
                        email.set(String::new());
                        description.set(String::new());
                        if let Some(input) = stl_input.get_untracked() {
                            input.set_value("");
                        }
                        file_name.set(None);
                    }
                    Err(upload_error) => {
                        error.set(Some(upload_error_text(created.id, &upload_error)))
                    }
                },
                Err(message) => error.set(Some(message)),
            }
            sending.set(false);
        });
    };

    let on_file_change = move |_| {
        file_name.set(selected_file(&stl_input).ok().map(|file| file.name()));
    };

    view! {
        <form class="card" on:submit=on_submit>
            <div class="row">
                <div class="field">
                    <label for="name">"Nombre y apellido"</label>
                    <input id="name" type="text" required bind:value=name />
                </div>
                <div class="field">
                    <label for="email">"Email"</label>
                    <input id="email" type="email" required placeholder="usuario@fi.uba.ar" bind:value=email />
                </div>
            </div>

            <div class="field">
                <label for="description">"Descripción de la pieza"</label>
                <textarea
                    id="description"
                    rows="4"
                    required
                    placeholder="Para qué es, material o color preferido, cantidad de copias..."
                    bind:value=description
                ></textarea>
            </div>

            <div class="field">
                <label for="stl">"Modelo 3D"</label>
                <div class="dropzone" class:has-file=move || file_name.get().is_some()>
                    <input
                        id="stl"
                        type="file"
                        accept=".stl"
                        required
                        node_ref=stl_input
                        on:change=on_file_change
                    />
                    {move || match file_name.get() {
                        Some(name) => view! {
                            <span class="dropzone-title">{name}</span>
                            <span class="dropzone-hint">"Hacé clic para elegir otro archivo"</span>
                        }
                        .into_any(),
                        None => view! {
                            <span class="dropzone-title">"Elegí o arrastrá un archivo .stl"</span>
                            <span class="dropzone-hint">"Hasta 50 MB"</span>
                        }
                        .into_any(),
                    }}
                </div>
            </div>

            {move || error.get().map(|message| view! { <p class="message error">{message}</p> })}
            {move || success.get().map(|message| view! { <p class="message success">{message}</p> })}

            <button class="button" type="submit" disabled=move || sending.get()>
                {move || if sending.get() { "Enviando..." } else { "Enviar solicitud" }}
            </button>
        </form>
    }
}

/// El texto que ve el usuario cuando falla la subida del STL.
fn upload_error_text(print_request_id: i64, error: &UploadError) -> String {
    match error {
        UploadError::AlreadyHasFile(message) => {
            format!("No se subió el archivo: {}.", message)
        }
        UploadError::Failed(message) => format!(
            "La solicitud #{} se creó sin archivo: {}",
            print_request_id, message
        ),
    }
}

fn selected_file(input: &NodeRef<html::Input>) -> Result<File, String> {
    input
        .get_untracked()
        .and_then(|input| input.files())
        .and_then(|files| files.get(0))
        .ok_or("Elegí un archivo STL.".to_string())
}

fn valid_credentials(user: &str, password: &str) -> bool {
    user == STAFF_USER && password == STAFF_PASSWORD
}

#[derive(Clone, Copy, PartialEq)]
enum StaffTab {
    Agenda,
    Requests,
}

#[component]
fn StaffPage(logged_in: RwSignal<bool>) -> impl IntoView {
    let active_tab = RwSignal::new(StaffTab::Agenda);

    view! {
        <main class="staff w-full max-w-none px-4 md:px-8">
            <a class="back" href="#">"← Volver"</a>
            {move || {
                if logged_in.get() {
                    view! {
                        <section class="intro staff-header">
                            <h1>"Panel del Laboratorio"</h1>
                            <button class="link-button" on:click=move |_| logged_in.set(false)>
                                "Cerrar sesión"
                            </button>
                        </section>

                        // Selector de Pestañas
                        <div class="staff-tabs">
                            <button
                                class=move || {
                                    format!(
                                        "button button-tab {}",
                                        if active_tab.get() == StaffTab::Agenda { "active" } else { "button-light" },
                                    )
                                }

                                on:click=move |_| active_tab.set(StaffTab::Agenda)
                            >
                                "Agenda de Impresoras"
                            </button>

                            <button
                                class=move || {
                                    format!(
                                        "button button-tab {}",
                                        if active_tab.get() == StaffTab::Requests { "active" } else { "button-light" },
                                    )
                                }

                                on:click=move |_| active_tab.set(StaffTab::Requests)
                            >
                                "Solicitudes recibidas"
                            </button>
                        </div>

                        {move || match active_tab.get() {
                            StaffTab::Agenda => view! { <PrinterAgenda /> }.into_any(),
                            StaffTab::Requests => view! { <RequestList /> }.into_any(),
                        }}
                    }
                    .into_any()
                } else {
                    view! { <LoginForm logged_in=logged_in /> }.into_any()
                }
            }}
        </main>
    }
}

#[component]
fn LoginForm(logged_in: RwSignal<bool>) -> impl IntoView {
    let user = RwSignal::new(String::new());
    let password = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);

    let on_submit = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        if valid_credentials(&user.get_untracked(), &password.get_untracked()) {
            logged_in.set(true);
        } else {
            error.set(Some("Usuario o contraseña incorrectos.".to_string()));
            password.set(String::new());
        }
    };

    view! {
        <section class="intro">
            <h1>"Acceso del laboratorio"</h1>
            <p>"Solo para el personal del laboratorio."</p>
        </section>
        <form class="card login" on:submit=on_submit>
            <div class="field">
                <label for="user">"Usuario"</label>
                <input id="user" type="text" required autocomplete="username" bind:value=user />
            </div>
            <div class="field">
                <label for="password">"Contraseña"</label>
                <input
                    id="password"
                    type="password"
                    required
                    autocomplete="current-password"
                    bind:value=password
                />
            </div>
            {move || error.get().map(|message| view! { <p class="message error">{message}</p> })}
            <button class="button" type="submit">"Ingresar"</button>
        </form>
    }
}

#[component]
fn RequestList() -> impl IntoView {
     // None mientras llega la primera respuesta.
    let print_requests = RwSignal::new(None::<Vec<PrintRequest>>);
    let error = RwSignal::new(None::<String>);
        // El temporizador de la próxima recarga, si hay una programada. Se guarda para
    // cancelarlo cuando la lista deja de mostrarse (por ejemplo, al cerrar sesión).
    let next_reload = StoredValue::new(None::<TimeoutHandle>);

    // El bloque de abajo solo depende de esto, y no de toda la lista: así el <For> no se
    // vuelve a crear entero en cada recarga y solo se redibujan las tarjetas que cambiaron.
    let is_empty = Memo::new(move |_| print_requests.with(|list| list.as_ref().map(Vec::is_empty)));

    load_requests(print_requests, error, next_reload);

        // Leptos corre esto antes de liberar las señales del componente.
    on_cleanup(move || {
        if let Some(handle) = next_reload.try_update_value(Option::take).flatten() {
            handle.clear();
        }
    });

    view! {
        {move || error.get().map(|message| view! { <p class="message error">{message}</p> })}
        {move || match is_empty.get() {
            None => view! { <p class="empty">"Cargando solicitudes..."</p> }.into_any(),
            Some(true) => view! { <p class="empty">"Todavía no hay solicitudes."</p> }.into_any(),
            Some(false) => view! {
                <div class="request-list">
                    <For
                        each=move || print_requests.get().unwrap_or_default()
                                                // La clave incluye el estado: si cambia, la tarjeta se vuelve a dibujar.
                        key=|request| (request.id, request.file.as_ref().map(|file| file.slicing_status))
                        children=|request| view! { <RequestCard request=request /> }
                    />
                </div>
            }
            .into_any(),
        }}
    }
}

/// Pide la lista al backend y, si queda algún G-code generándose, programa la próxima
/// recarga con un `set_timeout`. Cada recarga programa como mucho una siguiente, y recién
/// cuando terminó la anterior, así que nunca hay dos temporizadores ni dos pedidos a la vez.
fn load_requests(
    print_requests: RwSignal<Option<Vec<PrintRequest>>>,
    error: RwSignal<Option<String>>,
    next_reload: StoredValue<Option<TimeoutHandle>>,
) {
    spawn_local(async move {
        match api::list_print_requests().await {
            Ok(list) => {
                error.set(None);
                print_requests.set(Some(list));
            }
            Err(message) => error.set(Some(message)),
        }

        // Si la lista se dejó de mostrar mientras se esperaba la respuesta, la señal ya no
        // existe y no se programa nada. Si el pedido falló, se decide con la lista anterior,
        // así un error de red pasajero no corta la actualización.
        let Some(pending) = print_requests
            .try_with_untracked(|list| list.as_deref().is_some_and(has_pending_slicing))
        else {
            return;
        };
        if let Some(old) = next_reload.try_update_value(Option::take).flatten() {
            old.clear();
        }
        if pending {
            let handle = set_timeout_with_handle(
                move || load_requests(print_requests, error, next_reload),
                POLL_INTERVAL,
            );
            next_reload.try_set_value(handle.ok());
        }
    });
}

fn has_pending_slicing(print_requests: &[PrintRequest]) -> bool {
    print_requests.iter().any(|request| {
        request
            .file
            .as_ref()
            .is_some_and(|file| file.slicing_status == SlicingStatus::Pending)
    })
}

#[component]
fn RequestCard(request: PrintRequest) -> impl IntoView {
    let mailto = format!("mailto:{}", request.email);
    view! {
        <article class="card request-card">
            <h3>{format!("#{} · {}", request.id, request.name)}</h3>
            <div class="request-meta">
                <a href=mailto>{request.email}</a>
                " · "
                {request.created_at}
            </div>
            <p class="request-description">{request.description}</p>
            <FileStatus print_request_id=request.id file=request.file />
        </article>
    }
}

#[component]
fn FileStatus(print_request_id: i64, file: Option<PrintFile>) -> impl IntoView {
    let Some(file) = file else {
        return view! { <div class="file-status file-none">"Sin archivo STL"</div> }.into_any();
    };

    // Arriba va el estado del G-code y abajo el STL original, que se puede bajar
    // apenas se sube, aunque el G-code todavía se esté generando o haya fallado.
    let gcode = match file.slicing_status {
        SlicingStatus::Pending => view! {
            <div class="file-status file-pending">
                <span>"Generando G-code…"</span>
            </div>
        }
        .into_any(),
        SlicingStatus::Done => view! {
            <div class="file-status file-done">
                <span class="file-name">"G-code listo"</span>
                                // Enlace común: el navegador hace la descarga con el nombre que manda el backend.
                <a class="download" href=api::gcode_url(print_request_id) download>
                    "Descargar G-code"
                </a>
            </div>
        }
        .into_any(),
        SlicingStatus::Error => {
            let message = file
                .slicing_error
                .map(|message| format::shorten(&message, MAX_SLICING_ERROR_CHARS));
            view! {
                <div class="file-status file-error">
                    <span class="file-name">"No se pudo generar el G-code"</span>
                    {message.map(|message| view! { <pre class="slicing-error">{message}</pre> })}
                </div>
            }
            .into_any()
        }
    };

    view! {
        <div class="file-boxes">
            {gcode}
            <div class="file-status file-stl">
                <span class="file-name">{file.file_name}</span>
                <span>{format::megabytes(file.size_bytes)}</span>
                <a class="download download-stl" href=api::stl_url(print_request_id) download>
                    "Descargar STL"
                </a>
            </div>
        </div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request_with_status(id: i64, status: Option<SlicingStatus>) -> PrintRequest {
        PrintRequest {
            id,
            name: "Ana".to_string(),
            email: "ana@fi.uba.ar".to_string(),
            description: "Engranaje".to_string(),
            created_at: "2026-10-25 03:08:19".to_string(),
            file: status.map(|slicing_status| PrintFile {
                id,
                file_name: "pieza.stl".to_string(),
                size_bytes: 10,
                slicing_status,
                slicing_error: None,
            }),
        }
    }

    #[test]
    fn test_has_pending_slicing() {
        let done = request_with_status(1, Some(SlicingStatus::Done));
        let without_file = request_with_status(2, None);
        let pending = request_with_status(3, Some(SlicingStatus::Pending));

        assert!(!has_pending_slicing(&[]));
        assert!(!has_pending_slicing(&[done.clone(), without_file.clone()]));
        assert!(has_pending_slicing(&[done, without_file, pending]));
    }

    #[test]
    fn test_upload_error_text() {
        assert_eq!(
            upload_error_text(
                3,
                &UploadError::AlreadyHasFile("la solicitud 3 ya tiene un archivo STL".to_string())
            ),
            "No se subió el archivo: la solicitud 3 ya tiene un archivo STL."
        );
        assert_eq!(
            upload_error_text(3, &UploadError::Failed("el archivo está vacío".to_string())),
            "La solicitud #3 se creó sin archivo: el archivo está vacío"
        );
    }

    #[test]
    fn test_valid_credentials() {
        assert!(valid_credentials("LMAFIUBA", "123456"));
        assert!(!valid_credentials("lmafiuba", "123456"));
        assert!(!valid_credentials("LMAFIUBA", "1234567"));
        assert!(!valid_credentials("", ""));
    }
}
