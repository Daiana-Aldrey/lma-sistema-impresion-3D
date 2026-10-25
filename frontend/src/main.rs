mod api;
mod json;

use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;
use web_sys::File;

const MAPS_URL: &str = "https://www.google.com/maps/search/?api=1&query=Facultad+de+Ingenier%C3%ADa+UBA+Av.+Paseo+Col%C3%B3n+850+Buenos+Aires";
const FORM_HASH: &str = "#solicitar";

fn main() {
    leptos::mount::mount_to_body(App);
}

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Home,
    Form,
}

fn current_page() -> Page {
    let hash = window().location().hash().unwrap_or_default();
    if hash == FORM_HASH {
        Page::Form
    } else {
        Page::Home
    }
}

#[component]
fn App() -> impl IntoView {
    let page = RwSignal::new(current_page());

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
        }}

        <footer>"Facultad de Ingeniería · Universidad de Buenos Aires"</footer>
    }
}

#[component]
fn Home() -> impl IntoView {
    view! {
        <section class="hero">
            <div class="hero-inner">
                <div class="hero-text">
                    <span class="eyebrow">"Impresión 3D en la facultad"</span>
                    <h1>"¿Tenés una idea? " <span class="accent">"La imprimimos."</span></h1>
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
                    Err(message) => error.set(Some(format!(
                        "La solicitud #{} se creó sin archivo: {}",
                        created.id, message
                    ))),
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

fn selected_file(input: &NodeRef<html::Input>) -> Result<File, String> {
    input
        .get_untracked()
        .and_then(|input| input.files())
        .and_then(|files| files.get(0))
        .ok_or("Elegí un archivo STL.".to_string())
}
