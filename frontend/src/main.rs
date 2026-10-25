mod api;
mod json;

use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;
use web_sys::File;

use api::PrintRequest;

fn main() {
    leptos::mount::mount_to_body(App);
}

#[component]
fn App() -> impl IntoView {
    let print_requests = RwSignal::new(Vec::<PrintRequest>::new());
    let error = RwSignal::new(None::<String>);

    let reload = move || {
        spawn_local(async move {
            match api::list_print_requests().await {
                Ok(list) => print_requests.set(list),
                Err(message) => error.set(Some(message)),
            }
        });
    };

    reload();

    view! {
        <h1>"Laboratorio de Manufactura Aditiva"</h1>
        <p class="subtitle">"Solicitudes de impresión 3D"</p>

        <NewRequestForm on_created=move || reload() />

        <h2>"Solicitudes"</h2>
        {move || error.get().map(|message| view! { <p class="error">{message}</p> })}
        <Show
            when=move || !print_requests.get().is_empty()
            fallback=|| view! { <p class="meta">"Todavía no hay solicitudes."</p> }
        >
            <For
                each=move || print_requests.get()
                key=|request| request.id
                children=|request| view! { <RequestCard request=request /> }
            />
        </Show>
    }
}

#[component]
fn NewRequestForm(on_created: impl Fn() + Copy + 'static) -> impl IntoView {
    let name = RwSignal::new(String::new());
    let email = RwSignal::new(String::new());
    let description = RwSignal::new(String::new());
    let stl_input = NodeRef::<html::Input>::new();

    let sending = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let success = RwSignal::new(None::<String>);

    let on_submit = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();

        error.set(None);
        success.set(None);

        // Se toma el archivo antes de crear la solicitud, así no queda una solicitud sin STL
        // por no haber elegido ninguno.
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
                Ok(created) => {
                    // Con el id de la solicitud recién creada se sube el archivo.
                    match api::upload_stl(created.id, &file).await {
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
                        }
                        Err(message) => error.set(Some(format!(
                            "La solicitud #{} se creó sin archivo: {}",
                            created.id, message
                        ))),
                    }
                    on_created();
                }
                Err(message) => error.set(Some(message)),
            }
            sending.set(false);
        });
    };

    view! {
        <form on:submit=on_submit>
            <h2>"Nueva solicitud"</h2>

            <label for="name">"Nombre"</label>
            <input id="name" type="text" required bind:value=name />

            <label for="email">"Email"</label>
            <input id="email" type="email" required bind:value=email />

            <label for="description">"Descripción de la pieza"</label>
            <textarea id="description" rows="3" required bind:value=description></textarea>

            <label for="stl">"Archivo STL"</label>
            <input id="stl" type="file" accept=".stl" required node_ref=stl_input />

            {move || error.get().map(|message| view! { <p class="error">{message}</p> })}
            {move || success.get().map(|message| view! { <p class="success">{message}</p> })}

            <button type="submit" disabled=move || sending.get()>
                {move || if sending.get() { "Enviando..." } else { "Enviar solicitud" }}
            </button>
        </form>
    }
}

/// Devuelve el archivo elegido en el campo, si hay uno.
fn selected_file(input: &NodeRef<html::Input>) -> Result<File, String> {
    input
        .get_untracked()
        .and_then(|input| input.files())
        .and_then(|files| files.get(0))
        .ok_or("Elegí un archivo STL.".to_string())
}

#[component]
fn RequestCard(request: PrintRequest) -> impl IntoView {
    view! {
        <div class="card">
            <h3>{format!("#{} · {}", request.id, request.name)}</h3>
            <div class="meta">{format!("{} · {}", request.email, request.created_at)}</div>
            <p class="description">{request.description}</p>
        </div>
    }
}
