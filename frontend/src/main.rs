mod api;
mod calendar;
mod components;
mod format;
mod guide;
mod json;
mod operators;

use std::time::Duration;

use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;
use web_sys::File;

use api::{Piece, PrintFile, PrintParamsForm, PrintRequest, Role, SlicingStatus, StaffUser};
use components::agenda::PrinterAgenda;
use operators::{AccountPanel, OperatorsPanel};

const MAPS_URL: &str = "https://www.google.com/maps/search/?api=1&query=Facultad+de+Ingenier%C3%ADa+UBA+Av.+Paseo+Col%C3%B3n+850+Buenos+Aires";
pub(crate) const FORM_HASH: &str = "#solicitar";
const STAFF_HASH: &str = "#laboratorio";
const GUIDE_HASH: &str = "#guia";

/// Cada cuánto se vuelve a pedir la lista mientras haya algún G-code generándose.
const POLL_INTERVAL: Duration = Duration::from_secs(5);
/// El mensaje del slicer puede ser toda la ayuda de PrusaSlicer: se muestra solo el principio.
const MAX_SLICING_ERROR_CHARS: usize = 200;
/// Los mismos límites que valida el backend (stl_file.rs y model_constants.rs).
const MAX_STL_MB: u32 = 50;
const MAX_COPIES_PER_FILE: u32 = 20;

fn main() {
    leptos::mount::mount_to_body(App);
}

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Home,
    Form,
    Staff,
    Guide,
}

fn current_page() -> Page {
    let hash = window().location().hash().unwrap_or_default();
    match hash.as_str() {
        FORM_HASH => Page::Form,
        STAFF_HASH => Page::Staff,
        GUIDE_HASH => Page::Guide,
        _ => Page::Home,
    }
}

#[component]
fn App() -> impl IntoView {
    let page = RwSignal::new(current_page());
    // Vive en App y no en la página del laboratorio para que la sesión siga abierta
    // si se va al inicio y se vuelve. Al recargar se recupera con la cookie de sesión.
    let session = RwSignal::new(None::<StaffUser>);
    // true mientras se pregunta al backend si la sesión guardada sigue vigente.
    let checking_session = RwSignal::new(true);

    spawn_local(async move {
        session.set(api::current_user().await);
        checking_session.set(false);
    });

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
            Page::Staff => view! {
                <StaffPage session=session checking_session=checking_session />
            }
            .into_any(),
            Page::Guide => view! { <guide::GuidePage /> }.into_any(),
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
    // Los archivos elegidos, cada uno con su cantidad de copias. `File` es un objeto del
    // navegador y no se puede compartir entre hilos, por eso la señal es local.
    let chosen = RwSignal::new_local(Vec::<ChosenFile>::new());

    // Parámetros de impresión. Cada uno es texto; el vacío significa "no lo completó".
    let material = RwSignal::new(String::new());
    let layer_height = RwSignal::new(String::new());
    let infill_percent = RwSignal::new(String::new());
    let infill_pattern = RwSignal::new(String::new());
    let supports = RwSignal::new(String::new());
    let orientation = RwSignal::new(String::new());
    let quality = RwSignal::new(String::new());
    let params_unknown = RwSignal::new(false);

    let sending = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let success = RwSignal::new(None::<String>);

    let on_submit = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();

        error.set(None);
        success.set(None);

        let files: Vec<(File, u32)> = chosen
            .get_untracked()
            .into_iter()
            .map(|chosen| (chosen.file, chosen.copies))
            .collect();
        if files.is_empty() {
            error.set(Some("Agregá al menos un archivo STL.".to_string()));
            return;
        }

        sending.set(true);

        let parameters = PrintParamsForm {
            material: material.get_untracked(),
            layer_height: layer_height.get_untracked(),
            infill_percent: infill_percent.get_untracked(),
            infill_pattern: infill_pattern.get_untracked(),
            supports: supports.get_untracked(),
            orientation: orientation.get_untracked(),
            quality: quality.get_untracked(),
            params_unknown: params_unknown.get_untracked(),
        };

        spawn_local(async move {
            let result = api::create_print_request(
                &name.get_untracked(),
                &email.get_untracked(),
                &description.get_untracked(),
                &parameters,
                &files,
            )
            .await;

            // Si falla no se creó nada: se dejan los datos cargados para corregir y reenviar.
            match result {
                Ok(created) => {
                    success.set(Some(format!(
                        "Solicitud {} creada: {} {} y {} {} para imprimir.",
                        created.ticket,
                        created.files.len(),
                        if created.files.len() == 1 { "archivo" } else { "archivos" },
                        created.pieces.len(),
                        if created.pieces.len() == 1 { "pieza" } else { "piezas" },
                    )));
                    name.set(String::new());
                    email.set(String::new());
                    description.set(String::new());
                    material.set(String::new());
                    layer_height.set(String::new());
                    infill_percent.set(String::new());
                    infill_pattern.set(String::new());
                    supports.set(String::new());
                    orientation.set(String::new());
                    quality.set(String::new());
                    params_unknown.set(false);
                    chosen.set(Vec::new());
                }
                Err(message) => error.set(Some(format!("No se envió la solicitud: {}", message))),
            }
            sending.set(false);
        });
    };

    // Los archivos nuevos se suman a los que ya estaban, con 1 copia cada uno. Después se
    // vacía el input para poder volver a elegir el mismo archivo si se quitó por error.
    let on_file_change = move |_| {
        let Some(input) = stl_input.get_untracked() else {
            return;
        };
        if let Some(list) = input.files() {
            chosen.update(|chosen| {
                for index in 0..list.length() {
                    if let Some(file) = list.get(index) {
                        chosen.push(ChosenFile { file, copies: 1 });
                    }
                }
            });
        }
        input.set_value("");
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
                    placeholder="Para qué es, material o color preferido..."
                    bind:value=description
                ></textarea>
            </div>

            <fieldset class="params">
                <legend>"Parámetros de impresión"</legend>
                <p class="params-help">
                    "Completá los que conozcas. Si no sabés alguno, dejalo en blanco y marcá la opción del final."
                </p>

                <div class="row">
                    <div class="field">
                        <label for="material">"Material"</label>
                        <select id="material" bind:value=material>
                            <ChoiceOptions options=MATERIAL_OPTIONS value=material />
                        </select>
                    </div>
                    <div class="field">
                        <label for="quality">"Calidad de impresión"</label>
                        <select id="quality" bind:value=quality>
                            <ChoiceOptions options=QUALITY_OPTIONS value=quality />
                        </select>
                    </div>
                </div>

                <div class="row">
                    <div class="field">
                        <label for="layer_height">"Altura de capa (mm)"</label>
                        // Texto y no "number": un campo numérico informa vacío mientras el número
                        // está a medio escribir ("0,") y la señal borraba la coma o el punto.
                        <input
                            id="layer_height"
                            type="text"
                            inputmode="decimal"
                            title="Entre 0,08 y 0,40 mm"
                            placeholder="0,2"
                            bind:value=layer_height
                        />
                    </div>
                    <div class="field">
                        <label for="infill_percent">"Relleno (%)"</label>
                        <input id="infill_percent" type="number" min="0" max="100" placeholder="20" bind:value=infill_percent />
                    </div>
                </div>

                <div class="row">
                    <div class="field">
                        <label for="infill_pattern">"Patrón de relleno"</label>
                        <select id="infill_pattern" bind:value=infill_pattern>
                            <ChoiceOptions options=PATTERN_OPTIONS value=infill_pattern />
                        </select>
                    </div>
                    <div class="field">
                        <label for="supports">"Soportes"</label>
                        <select id="supports" bind:value=supports>
                            <ChoiceOptions options=SUPPORT_OPTIONS value=supports />
                        </select>
                    </div>
                </div>

                <div class="field">
                    <label for="orientation">"Orientación de la pieza"</label>
                    <input id="orientation" type="text" placeholder="Ej.: cara plana hacia abajo" bind:value=orientation />
                </div>

                <label class="checkbox">
                    <input type="checkbox" bind:checked=params_unknown />
                    "No conozco los parámetros no completados (los define el laboratorio)"
                </label>

                <a class="guide-link" href=GUIDE_HASH target="_blank" rel="noopener noreferrer">
                    <span class="guide-link-icon" aria-hidden="true">"📖"</span>
                    <span>
                        <strong>"Consultar guía de parámetros"</strong>
                        <small>"Qué es cada uno y qué valores elegir (se abre en otra pestaña)"</small>
                    </span>
                    <span class="guide-link-arrow" aria-hidden="true">"→"</span>
                </a>
            </fieldset>

            <div class="field">
                <label for="stl">"Modelos 3D"</label>
                <div class="dropzone">
                    <input
                        id="stl"
                        type="file"
                        accept=".stl"
                        multiple
                        node_ref=stl_input
                        on:change=on_file_change
                    />
                    <span class="dropzone-title">"Elegí o arrastrá tus archivos .stl"</span>
                    <span class="dropzone-hint">
                        {format!(
                            "Podés subir varios (uno por parte). Hasta {} MB cada uno.",
                            MAX_STL_MB
                        )}
                    </span>
                </div>
                <ChosenFileList chosen=chosen />
            </div>

            {move || error.get().map(|message| view! { <p class="message error">{message}</p> })}
            {move || success.get().map(|message| view! { <p class="message success">{message}</p> })}

            <button class="button" type="submit" disabled=move || sending.get()>
                {move || if sending.get() { "Enviando..." } else { "Enviar solicitud" }}
            </button>
        </form>
    }
}

/// Un archivo elegido en el formulario, con la cantidad de copias que se piden.
#[derive(Clone)]
struct ChosenFile {
    file: File,
    copies: u32,
}

/// La lista de archivos elegidos: cada uno con su cantidad y un botón para quitarlo.
/// Abajo se resume cuántas piezas se van a imprimir en total.
#[component]
fn ChosenFileList(chosen: RwSignal<Vec<ChosenFile>, LocalStorage>) -> impl IntoView {
    let change_copies = move |index: usize, delta: i32| {
        chosen.update(|chosen| {
            if let Some(item) = chosen.get_mut(index) {
                let copies = item.copies as i32 + delta;
                item.copies = copies.clamp(1, MAX_COPIES_PER_FILE as i32) as u32;
            }
        });
    };
    let remove = move |index: usize| {
        chosen.update(|chosen| {
            if index < chosen.len() {
                chosen.remove(index);
            }
        });
    };

    move || {
        let items = chosen.get();
        if items.is_empty() {
            return None;
        }
        let pieces: u32 = items.iter().map(|item| item.copies).sum();
        let summary = format!(
            "{} {} · {} {} para imprimir",
            items.len(),
            if items.len() == 1 { "archivo" } else { "archivos" },
            pieces,
            if pieces == 1 { "pieza" } else { "piezas" },
        );
        let rows = items
            .into_iter()
            .enumerate()
            .map(|(index, item)| {
                let name = item.file.name();
                view! {
                    <li class="chosen-file">
                        <span class="chosen-name">
                            <strong>{name.clone()}</strong>
                            <small>{format::megabytes(item.file.size() as i64)}</small>
                        </span>
                        <span class="copies" role="group" aria-label=format!("Copias de {}", name)>
                            <button
                                type="button"
                                aria-label="Una copia menos"
                                disabled={item.copies <= 1}
                                on:click=move |_| change_copies(index, -1)
                            >
                                "−"
                            </button>
                            <output>{item.copies}</output>
                            <button
                                type="button"
                                aria-label="Una copia más"
                                disabled={item.copies >= MAX_COPIES_PER_FILE}
                                on:click=move |_| change_copies(index, 1)
                            >
                                "+"
                            </button>
                            <small>"copias"</small>
                        </span>
                        <button type="button" class="link-button" on:click=move |_| remove(index)>
                            "Quitar"
                        </button>
                    </li>
                }
            })
            .collect_view();
        Some(view! {
            <ul class="chosen-files">{rows}</ul>
            <p class="chosen-summary">{summary}</p>
        })
    }
}

#[derive(Clone, Copy, PartialEq)]
enum StaffTab {
    Agenda,
    Requests,
    Operators,
    Account,
}

#[component]
fn StaffPage(
    session: RwSignal<Option<StaffUser>>,
    checking_session: RwSignal<bool>,
) -> impl IntoView {
    let wide = RwSignal::new(false);

    view! {
        <main class="staff w-full max-w-none px-4 md:px-8">
            <div
                class="staff-content"
                class:narrow=move || session.get().is_none()
                class:wide=move || session.get().is_some() && wide.get()
            >
                <a class="back" href="#">"← Volver"</a>
                {move || {
                    if checking_session.get() {
                        return view! { <p class="empty">"Cargando..."</p> }.into_any();
                    }
                    match session.get() {
                        Some(user) => {
                            view! { <StaffArea user=user session=session wide=wide /> }.into_any()
                        }
                        None => view! { <LoginForm session=session /> }.into_any(),
                    }
                }}
            </div>
        </main>
    }
}

#[component]
fn StaffArea(
    user: StaffUser,
    session: RwSignal<Option<StaffUser>>,
    wide: RwSignal<bool>,
) -> impl IntoView {
    let tab = RwSignal::new(StaffTab::Agenda);
    let is_superadmin = user.role == Role::Superadmin;

    Effect::new(move |_| wide.set(tab.get() == StaffTab::Agenda));

    let on_logout = move |_| {
        spawn_local(async move {
            api::logout().await;
            session.set(None);
        });
    };

    let tab_button = move |target: StaffTab, label: &'static str| {
        view! {
            <button
                class="tab"
                class:active=move || tab.get() == target
                on:click=move |_| tab.set(target)
            >
                {label}
            </button>
        }
    };

    view! {
        <section class="intro staff-header">
            <h1>{format!("Hola, {}", user.first_name)}</h1>
            <button class="link-button" on:click=on_logout>
                "Cerrar sesión"
            </button>
        </section>
        <nav class="tabs">
            {tab_button(StaffTab::Agenda, "Agenda de impresoras")}
            {tab_button(StaffTab::Requests, "Solicitudes")}
            {is_superadmin.then(|| tab_button(StaffTab::Operators, "Operadores"))}
            {tab_button(StaffTab::Account, "Mi cuenta")}
        </nav>
        {move || match tab.get() {
            StaffTab::Agenda => view! { <PrinterAgenda /> }.into_any(),
            StaffTab::Operators if is_superadmin => view! { <OperatorsPanel /> }.into_any(),
            StaffTab::Account => view! { <AccountPanel user=user.clone() /> }.into_any(),
            StaffTab::Requests | StaffTab::Operators => view! { <RequestList /> }.into_any(),
        }}
    }
}

#[component]
fn LoginForm(session: RwSignal<Option<StaffUser>>) -> impl IntoView {
    let login = RwSignal::new(String::new());
    let password = RwSignal::new(String::new());
    let sending = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let expired = api::take_session_expired();

    let on_submit = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        error.set(None);
        sending.set(true);

        spawn_local(async move {
            match api::login(&login.get_untracked(), &password.get_untracked()).await {
                Ok(user) => session.set(Some(user)),
                Err(message) => {
                    error.set(Some(message));
                    password.set(String::new());
                }
            }
            sending.set(false);
        });
    };

    view! {
        <section class="intro">
            <h1>"Acceso del laboratorio"</h1>
            <p>"Solo para el personal del laboratorio."</p>
        </section>
        <form class="card login" on:submit=on_submit>
            {expired.then(|| view! {
                <p class="message error">"Tu sesión venció. Ingresá de nuevo."</p>
            })}
            <div class="field">
                <label for="login">"Usuario o email"</label>
                <input id="login" type="text" required autocomplete="username" bind:value=login />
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
            <button class="button" type="submit" disabled=move || sending.get()>
                {move || if sending.get() { "Ingresando..." } else { "Ingresar" }}
            </button>
        </form>
    }
}

#[component]
fn RequestList() -> impl IntoView {
    let print_requests = RwSignal::new(None::<Vec<PrintRequest>>);
    let error = RwSignal::new(None::<String>);
    let next_reload = StoredValue::new(None::<TimeoutHandle>);
    let is_empty = Memo::new(move |_| print_requests.with(|list| list.as_ref().map(Vec::is_empty)));

    load_requests(print_requests, error, next_reload);
    let reload = Callback::new(move |_: ()| load_requests(print_requests, error, next_reload));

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
                        // La clave incluye todo lo que puede cambiar: si cambia, la tarjeta se redibuja.
                        key=|request| request_key(request)
                        children=move |request| view! { <RequestCard request=request on_change=reload /> }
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
            .files
            .iter()
            .any(|file| file.slicing_status == SlicingStatus::Pending)
    })
}

fn request_key(request: &PrintRequest) -> String {
    let files: Vec<String> = request
        .files
        .iter()
        .map(|file| format!("{:?}/{}/{:?}", file.slicing_status, file.operator_gcode, file.estimated_minutes))
        .collect();
    let pieces: Vec<&str> = request.pieces.iter().map(|piece| piece.status.as_str()).collect();
    format!("{}|{}|{}|{}", request.id, request.status, files.join(","), pieces.join(","))
}

fn request_status_label(status: &str) -> (&'static str, &'static str) {
    match status {
        "pendiente" => ("Pendiente de aprobación", "status-pending"),
        "aprobada" => ("Aprobada", "status-approved"),
        "en_ejecucion" => ("En ejecución", "status-running"),
        "finalizada" => ("Finalizada · lista para retirar", "status-done"),
        _ => ("Estado desconocido", "status-pending"),
    }
}

#[component]
fn RequestCard(request: PrintRequest, on_change: Callback<()>) -> impl IntoView {
    let mailto = format!("mailto:{}", request.email);
    let error = RwSignal::new(None::<String>);
    let working = RwSignal::new(false);
    let request_id = request.id;
    let (status_label, status_class) = request_status_label(&request.status);

    let on_approve = move |_| {
        working.set(true);
        error.set(None);
        spawn_local(async move {
            match api::approve_request(request_id).await {
                Ok(()) => on_change.run(()),
                Err(message) => error.set(Some(format!("No se pudo aprobar: {}", message))),
            }
            working.set(false);
        });
    };

    let files = if request.files.is_empty() {
        view! { <div class="file-status file-none">"Sin archivos STL"</div> }.into_any()
    } else {
        request
            .files
            .iter()
            .map(|file| {
                let pieces: Vec<Piece> = request.pieces_of(file.file_number).cloned().collect();
                view! {
                    <FileStatus
                        print_request_id=request.id
                        file=file.clone()
                        pieces=pieces
                        on_change=on_change
                        error=error
                    />
                }
            })
            .collect_view()
            .into_any()
    };
    let files_summary = format!(
        "{} {} · {} {}",
        request.files.len(),
        if request.files.len() == 1 { "archivo" } else { "archivos" },
        request.pieces.len(),
        if request.pieces.len() == 1 { "pieza" } else { "piezas" },
    );
    let requested = request.parameters.clone();
    let requested_count = filled_count(&requested);
    let updated = RwSignal::new(request.updated.clone());
    let params_summary = move || {
        let updated_count = updated.with(filled_count);
        let mut summary = format!(
            "{} de {} indicados por el solicitante",
            requested_count, PARAMETER_COUNT
        );
        if updated_count > 0 {
            summary.push_str(&format!(" · {} ajustados por el laboratorio", updated_count));
        }
        summary
    };
    let locked = request
        .pieces
        .iter()
        .any(|piece| matches!(piece.status.as_str(), "en_ejecucion" | "finalizada"));

    view! {
        <article class="card request-card">
            <div class="request-head">
                <h3>{format!("{} · {}", request.ticket, request.name)}</h3>
                <span class=format!("request-status {}", status_class)>{status_label}</span>
            </div>
            <div class="request-meta">
                <a href=mailto>{request.email}</a>
                " · "
                {request.created_at}
            </div>
            <p class="request-description">{request.description}</p>
            {(request.status == "pendiente").then(|| view! {
                <div class="request-actions">
                    <button class="button" type="button" disabled=move || working.get() on:click=on_approve>
                        {move || if working.get() { "Aprobando..." } else { "Aprobar solicitud" }}
                    </button>
                    <small>"Al aprobarla, sus piezas aparecen como sugerencias en la agenda."</small>
                </div>
            })}
            {move || error.get().map(|message| view! { <p class="message error">{message}</p> })}
            <details class="request-section">
                <summary>
                    <span class="section-title">"Archivos"</span>
                    <small>{files_summary}</small>
                </summary>
                <div class="request-files">{files}</div>
            </details>
            <details class="request-section">
                <summary>
                    <span class="section-title">"Parámetros de impresión"</span>
                    <small>{params_summary}</small>
                </summary>
                <ParamsEditor
                    print_request_id=request.id
                    requested=requested
                    updated=updated
                    locked=locked
                />
            </details>
        </article>
    }
}

/// Valores de las listas de parámetros (valor que espera el backend, texto a mostrar).
/// Son los mismos que acepta print_request.rs.
const MATERIAL_OPTIONS: &[(&str, &str)] = &[("PLA", "PLA"), ("PETG", "PETG"), ("ABS", "ABS"), ("TPU", "TPU")];
const QUALITY_OPTIONS: &[(&str, &str)] = &[("borrador", "Borrador"), ("normal", "Normal"), ("alta", "Alta")];
const PATTERN_OPTIONS: &[(&str, &str)] = &[
    ("rectilíneo", "Rectilíneo"),
    ("giroide", "Giroide"),
    ("panal", "Panal"),
    ("concéntrico", "Concéntrico"),
];
const SUPPORT_OPTIONS: &[(&str, &str)] = &[("si", "Sí"), ("no", "No")];

/// Las opciones de un `<select>` de parámetros, con "Elegir..." primero (sin valor).
#[component]
fn ChoiceOptions(options: &'static [(&'static str, &'static str)], value: RwSignal<String>) -> impl IntoView {
    view! {
        <option value="" selected=move || value.get().is_empty()>"Elegir..."</option>
        {options
            .iter()
            .map(|(option, label)| view! {
                <option value=*option selected=move || value.get() == *option>{*label}</option>
            })
            .collect_view()}
    }
}

#[derive(Clone, Copy)]
enum ParamKind {
    Choice(&'static [(&'static str, &'static str)]),
    /// Se edita como texto (con el teclado numérico en el celular): ver el campo de altura de
    /// capa del formulario del solicitante. `input_mode` es "decimal" o "numeric".
    Number {
        unit: &'static str,
        input_mode: &'static str,
        min: &'static str,
        max: &'static str,
        placeholder: &'static str,
    },
    Text { placeholder: &'static str },
}

struct ParamDef {
    key: &'static str,
    label: &'static str,
    kind: ParamKind,
}

const PARAMETER_COUNT: usize = 7;

const PARAMS: [ParamDef; PARAMETER_COUNT] = [
    ParamDef { key: "material", label: "Material", kind: ParamKind::Choice(MATERIAL_OPTIONS) },
    ParamDef { key: "quality", label: "Calidad", kind: ParamKind::Choice(QUALITY_OPTIONS) },
    ParamDef {
        key: "layer_height",
        label: "Altura de capa",
        kind: ParamKind::Number { unit: "mm", input_mode: "decimal", min: "0,08", max: "0,40", placeholder: "0,2" },
    },
    ParamDef {
        key: "infill_percent",
        label: "Relleno",
        kind: ParamKind::Number { unit: "%", input_mode: "numeric", min: "0", max: "100", placeholder: "20" },
    },
    ParamDef { key: "infill_pattern", label: "Patrón de relleno", kind: ParamKind::Choice(PATTERN_OPTIONS) },
    ParamDef { key: "supports", label: "Soportes", kind: ParamKind::Choice(SUPPORT_OPTIONS) },
    ParamDef {
        key: "orientation",
        label: "Orientación",
        kind: ParamKind::Text { placeholder: "Ej.: cara plana hacia abajo" },
    },
];

/// El valor de un parámetro como texto de formulario ("" si no tiene).
fn raw_value(parameters: &api::PrintParams, key: &str) -> String {
    match key {
        "material" => parameters.material.clone(),
        "layer_height" => parameters.layer_height.map(|mm| mm.to_string()),
        "infill_percent" => parameters.infill_percent.map(|percent| percent.to_string()),
        "infill_pattern" => parameters.infill_pattern.clone(),
        "supports" => parameters.supports.map(|yes| if yes { "si" } else { "no" }.to_string()),
        "orientation" => parameters.orientation.clone(),
        "quality" => parameters.quality.clone(),
        _ => None,
    }
    .unwrap_or_default()
}

/// El valor como se muestra: el texto de la opción o el número con su unidad.
fn display_value(def: &ParamDef, raw: &str) -> String {
    if raw.is_empty() {
        return String::new();
    }
    match def.kind {
        ParamKind::Choice(options) => options
            .iter()
            .find(|(option, _)| *option == raw)
            .map_or(raw.to_string(), |(_, label)| label.to_string()),
        ParamKind::Number { unit, .. } => format!("{} {}", raw, unit),
        ParamKind::Text { .. } => raw.to_string(),
    }
}

fn filled_count(parameters: &api::PrintParams) -> usize {
    PARAMS
        .iter()
        .filter(|def| !raw_value(parameters, def.key).is_empty())
        .count()
}

fn params_form(values: &[(&str, String)]) -> PrintParamsForm {
    let mut form = PrintParamsForm::default();
    for (key, value) in values {
        let field = match *key {
            "material" => &mut form.material,
            "layer_height" => &mut form.layer_height,
            "infill_percent" => &mut form.infill_percent,
            "infill_pattern" => &mut form.infill_pattern,
            "supports" => &mut form.supports,
            "orientation" => &mut form.orientation,
            "quality" => &mut form.quality,
            _ => continue,
        };
        *field = value.clone();
    }
    form
}

/// Los parámetros de una solicitud: a la izquierda, en gris, lo que pidió el solicitante
/// (no se modifica); a la derecha, el ajuste del laboratorio. "Editar" abre un campo al
/// lado de cada uno y "Guardar" guarda todos juntos, pisando el ajuste anterior.
#[component]
fn ParamsEditor(
    print_request_id: i64,
    requested: api::PrintParams,
    updated: RwSignal<api::PrintParams>,
    locked: bool,
) -> impl IntoView {
    let editing = RwSignal::new(false);
    let saving = RwSignal::new(false);
    let saved = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let drafts: [RwSignal<String>; PARAMETER_COUNT] = std::array::from_fn(|_| RwSignal::new(String::new()));

    let show_updated = move || editing.get() || updated.with(|updated| filled_count(updated) > 0);

    let start_edit = move |_| {
        updated.with_untracked(|updated| {
            for (def, draft) in PARAMS.iter().zip(drafts) {
                draft.set(raw_value(updated, def.key));
            }
        });
        saved.set(false);
        error.set(None);
        editing.set(true);
    };
    let cancel = move |_| {
        editing.set(false);
        error.set(None);
    };
    let save = move |_| {
        let values: Vec<(&str, String)> = PARAMS
            .iter()
            .zip(drafts)
            .map(|(def, draft)| (def.key, draft.get_untracked()))
            .collect();
        let form = params_form(&values);
        saving.set(true);
        error.set(None);
        spawn_local(async move {
            match api::update_parameters(print_request_id, &form).await {
                Ok(new_values) => {
                    updated.set(new_values);
                    editing.set(false);
                    saved.set(true);
                }
                Err(message) => error.set(Some(format!("No se guardaron los cambios: {}", message))),
            }
            saving.set(false);
        });
    };

    let rows = PARAMS
        .iter()
        .zip(drafts)
        .map(|(def, draft)| {
            let id = format!("param-{}-{}", print_request_id, def.key);
            let requested_text = display_value(def, &raw_value(&requested, def.key));
            let input_id = id.clone();
            let updated_cell = move || {
                if !show_updated() {
                    return None;
                }
                if !editing.get() {
                    let text = updated.with(|updated| display_value(def, &raw_value(updated, def.key)));
                    let empty = text.is_empty();
                    return Some(view! {
                        <div class="param-value param-updated" class:param-empty=empty>{text}</div>
                    }
                    .into_any());
                }
                let id = input_id.clone();
                Some(match def.kind {
                    ParamKind::Choice(options) => view! {
                        <select
                            id=id
                            class="param-input"
                            on:change=move |ev| draft.set(event_target_value(&ev))
                        >
                            <ChoiceOptions options=options value=draft />
                        </select>
                    }
                    .into_any(),
                    ParamKind::Number { unit, input_mode, min, max, placeholder } => view! {
                        <div class="param-number">
                            <input
                                id=id
                                class="param-input"
                                type="text"
                                inputmode=input_mode
                                title=format!("Entre {min} y {max} {unit}")
                                placeholder=placeholder
                                prop:value=move || draft.get()
                                on:input=move |ev| draft.set(event_target_value(&ev))
                            />
                            <span>{unit}</span>
                        </div>
                    }
                    .into_any(),
                    ParamKind::Text { placeholder } => view! {
                        <input
                            id=id
                            class="param-input"
                            type="text"
                            maxlength="200"
                            placeholder=placeholder
                            prop:value=move || draft.get()
                            on:input=move |ev| draft.set(event_target_value(&ev))
                        />
                    }
                    .into_any(),
                })
            };
            view! {
                <label class="param-label" for=id>{def.label}</label>
                <div class="param-value param-requested" title="Lo que pidió el solicitante (no se modifica)">
                    {requested_text}
                </div>
                {updated_cell}
            }
        })
        .collect_view();

    view! {
        <div class="params-box">
            <div class="params-toolbar">
                {locked.then(|| view! {
                    <small class="params-locked">"No se puede editar: una pieza ya se está imprimiendo."</small>
                })}
                {move || (saved.get() && !editing.get()).then(|| view! {
                    <small class="params-saved">"Cambios guardados"</small>
                })}
                {move || (!editing.get()).then(|| view! {
                    <button class="params-edit" type="button" disabled=locked on:click=start_edit>
                        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor"
                            stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                            <path d="M12 20h9"></path>
                            <path d="M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4Z"></path>
                        </svg>
                        "Editar"
                    </button>
                })}
            </div>

            <div class="params-grid" class:with-updated=show_updated>
                <span class="params-heading">"Parámetro"</span>
                <span class="params-heading">"Lo que pidió el solicitante"</span>
                {move || show_updated().then(|| view! {
                    <span class="params-heading params-heading-updated">"Ajuste del laboratorio"</span>
                })}
                {rows}
            </div>

            {move || error.get().map(|message| view! { <p class="message error">{message}</p> })}

            {move || editing.get().then(|| view! {
                <div class="params-actions">
                    <button class="params-cancel" type="button" on:click=cancel>"Cancelar"</button>
                    <button class="params-save" type="button" disabled=move || saving.get() on:click=save>
                        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor"
                            stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                            <path d="M20 6 9 17l-5-5"></path>
                        </svg>
                        {move || if saving.get() { "Guardando..." } else { "Guardar" }}
                    </button>
                </div>
            })}

            <p class="params-note">
                "Al imprimir se usa el ajuste del laboratorio; si un parámetro no tiene ajuste, se usa el del solicitante."
            </p>
        </div>
    }
}

/// Un archivo de la solicitud: los subtickets de sus piezas, el G-code (con la opción de
/// subir el del operador, que reemplaza al automático) y el STL.
#[component]
fn FileStatus(
    print_request_id: i64,
    file: PrintFile,
    pieces: Vec<Piece>,
    on_change: Callback<()>,
    error: RwSignal<Option<String>>,
) -> impl IntoView {
    let file_number = file.file_number;
    let uploading = RwSignal::new(false);
    let gcode_input = NodeRef::<html::Input>::new();

    let on_gcode_chosen = move |_| {
        let Some(input) = gcode_input.get_untracked() else {
            return;
        };
        let Some(chosen) = input.files().and_then(|files| files.get(0)) else {
            return;
        };
        input.set_value("");
        uploading.set(true);
        error.set(None);
        spawn_local(async move {
            match api::upload_gcode(print_request_id, file_number, &chosen).await {
                Ok(()) => on_change.run(()),
                Err(message) => error.set(Some(format!("No se pudo subir el G-code: {}", message))),
            }
            uploading.set(false);
        });
    };

    let estimate = file
        .estimated_minutes
        .map(|minutes| format!(" · {}", calendar::format_duration(minutes.max(0) as u32)))
        .unwrap_or_default();
    // El G-code vigente: el del operador si lo subió; si no, el automático, que solo
    // sirve para estimar el tiempo (y que puede estar generándose o haber fallado).
    let gcode = if file.operator_gcode {
        view! {
            <div class="file-status file-done">
                <span class="file-name">{format!("G-code del operador{}", estimate)}</span>
                <a class="download" href=api::gcode_url(print_request_id, file_number) download>
                    "Descargar G-code"
                </a>
            </div>
        }
        .into_any()
    } else {
        match file.slicing_status {
            SlicingStatus::Pending => view! {
                <div class="file-status file-pending">
                    <span>"Generando G-code automático…"</span>
                </div>
            }
            .into_any(),
            SlicingStatus::Done => view! {
                <div class="file-status file-auto">
                    <span class="file-name">{format!("G-code automático{}", estimate)}</span>
                    <span>"Se puede imprimir con este o reemplazarlo por el del operador."</span>
                    <a class="download" href=api::gcode_url(print_request_id, file_number) download>
                        "Descargar"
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
                        <span class="file-name">"No se pudo generar el G-code automático"</span>
                        {message.map(|message| view! { <pre class="slicing-error">{message}</pre> })}
                    </div>
                }
                .into_any()
            }
        }
    };

    let copies = pieces.len();
    view! {
        <section class="request-file">
            <div class="piece-codes">
                {pieces
                    .into_iter()
                    .map(|piece| {
                        let label = piece_status_label(&piece.status);
                        view! {
                            <span class=format!("piece-code piece-{}", piece.status) title=label>
                                {piece.code}
                            </span>
                        }
                    })
                    .collect_view()}
                {(copies > 1).then(|| view! { <small>{format!("{} copias", copies)}</small> })}
            </div>
            <div class="file-boxes">
                {gcode}
                <label class="upload-gcode" class:busy=move || uploading.get()>
                    <input
                        type="file"
                        accept=".gcode,.gco"
                        node_ref=gcode_input
                        on:change=on_gcode_chosen
                        disabled=move || uploading.get()
                    />
                    {move || {
                        if uploading.get() {
                            "Subiendo G-code…"
                        } else {
                            "Reemplazar G-code"
                        }
                    }}
                </label>
                <div class="file-status file-stl">
                    <span class="file-name">{file.file_name}</span>
                    <span>{format::megabytes(file.size_bytes)}</span>
                    <a class="download download-stl" href=api::stl_url(print_request_id, file_number) download>
                        "Descargar STL"
                    </a>
                </div>
            </div>
        </section>
    }
}

fn piece_status_label(status: &str) -> &'static str {
    match status {
        "pendiente" => "Pendiente",
        "programada" => "Programada",
        "en_ejecucion" => "Imprimiéndose",
        "finalizada" => "Impresa",
        "cancelada" => "Cancelada",
        _ => "Estado desconocido",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request_with_status(id: i64, status: Option<SlicingStatus>) -> PrintRequest {
        PrintRequest {
            id,
            ticket: format!("LMA-2026-10-{:05}", id),
            name: "Ana".to_string(),
            email: "ana@fi.uba.ar".to_string(),
            description: "Engranaje".to_string(),
            created_at: "2026-10-25 03:08:19".to_string(),
            status: "pendiente".to_string(),
            files: status
                .map(|slicing_status| PrintFile {
                    file_number: 1,
                    file_name: "pieza.stl".to_string(),
                    size_bytes: 10,
                    slicing_status,
                    slicing_error: None,
                    operator_gcode: false,
                    estimated_minutes: None,
                })
                .into_iter()
                .collect(),
            pieces: Vec::new(),
            parameters: api::PrintParams::default(),
            updated: api::PrintParams::default(),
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
}
