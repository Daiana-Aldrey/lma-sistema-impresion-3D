use std::time::Duration;

use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;

use super::params_editor::{PARAMETER_COUNT, ParamsEditor, filled_count};
use crate::api::{self, Piece, PrintFile, PrintRequest, SlicingStatus};
use crate::{calendar, format};

/// Cada cuánto se vuelve a pedir la lista mientras haya algún G-code generándose.
const POLL_INTERVAL: Duration = Duration::from_secs(5);
/// El mensaje del slicer puede ser toda la ayuda de PrusaSlicer: se muestra solo el principio.
const MAX_SLICING_ERROR_CHARS: usize = 200;

#[component]
pub fn RequestList() -> impl IntoView {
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

#[component]
fn FileStatus(
    print_request_id: i64,
    file: PrintFile,
    pieces: Vec<Piece>,
    on_change: Callback<()>,
    error: RwSignal<Option<String>>,
) -> impl IntoView {
    let transfer_notice = use_context::<RwSignal<Option<String>>>();
    let file_number = file.file_number;

    // Señales separadas para G-code y STL
    let gcode_busy = RwSignal::new(false);
    let gcode_progress = RwSignal::new(None::<String>);
    let stl_downloading = RwSignal::new(false);
    let stl_progress = RwSignal::new(None::<String>);

    let gcode_input = NodeRef::<html::Input>::new();

    let on_gcode_chosen = move |_| {
        let Some(input) = gcode_input.get_untracked() else {
            return;
        };
        let Some(chosen) = input.files().and_then(|files| files.get(0)) else {
            return;
        };
        input.set_value("");
        gcode_busy.set(true);
        error.set(None);

        spawn_local(async move {
            let file_name = chosen.name();
            let res = api::upload_file_chunked(&chosen, |done, total| {
                gcode_progress.set(Some(format!("Subiendo G-code ({}/{})...", done, total)));
            })
                .await;

            match res {
                Ok(transfer_id) => {
                    match api::attach_operator_gcode(print_request_id, file_number, &transfer_id).await {
                        Ok(()) => {
                            if let Some(notice) = transfer_notice {
                                notice.set(Some(format!("G-code subido: {}", file_name)));
                            }
                            on_change.run(());
                        }
                        Err(msg) => error.set(Some(format!("Error al asociar G-code: {}", msg))),
                    }
                }
                Err(message) => error.set(Some(format!("No se pudo subir el G-code: {}", message))),
            }
            gcode_progress.set(None);
            gcode_busy.set(false);
        });
    };

    let download_gcode = move |_| {
        let url = format!("{}/download", api::gcode_url(print_request_id, file_number));
        gcode_busy.set(true);
        error.set(None);
        gcode_progress.set(Some("Iniciando descarga...".to_string()));

        spawn_local(async move {
            let res = api::download_file_chunked(&url, |done, total| {
                gcode_progress.set(Some(format!("Descargando ({}/{})...", done, total)));
            })
                .await;

            match res {
                Ok(file_name) => {
                    if let Some(notice) = transfer_notice {
                        notice.set(Some(format!("Descarga finalizada: {}", file_name)));
                    }
                }
                Err(msg) => error.set(Some(format!("Error al descargar G-code: {}", msg))),
            }
            gcode_progress.set(None);
            gcode_busy.set(false);
        });
    };

    let download_stl = move |_| {
        let url = format!("{}/download", api::stl_url(print_request_id, file_number));
        stl_downloading.set(true);
        error.set(None);
        stl_progress.set(Some("Iniciando descarga...".to_string()));

        spawn_local(async move {
            let res = api::download_file_chunked(&url, |done, total| {
                stl_progress.set(Some(format!("Descargando ({}/{})...", done, total)));
            })
                .await;

            match res {
                Ok(file_name) => {
                    if let Some(notice) = transfer_notice {
                        notice.set(Some(format!("Descarga finalizada: {}", file_name)));
                    }
                }
                Err(msg) => error.set(Some(format!("Error al descargar STL: {}", msg))),
            }
            stl_progress.set(None);
            stl_downloading.set(false);
        });
    };

    let estimate = file
        .estimated_minutes
        .map(|minutes| format!(" · {}", calendar::format_duration(minutes.max(0) as u32)))
        .unwrap_or_default();

    let gcode = if file.operator_gcode {
        view! {
            <div class="file-status file-done">
                <span class="file-name">{format!("G-code del operador{}", estimate)}</span>
                <button
                    type="button"
                    class="download"
                    disabled=move || gcode_busy.get()
                    on:click=download_gcode
                >
                    {move || gcode_progress.get().unwrap_or_else(|| "Descargar G-code".to_string())}
                </button>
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
                    <button
                        type="button"
                        class="download"
                        disabled=move || gcode_busy.get()
                        on:click=download_gcode
                    >
                        {move || gcode_progress.get().unwrap_or_else(|| "Descargar".to_string())}
                    </button>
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
                <label class="upload-gcode" class:busy=move || gcode_busy.get()>
                    <input
                        type="file"
                        accept=".gcode,.gco"
                        node_ref=gcode_input
                        on:change=on_gcode_chosen
                        disabled=move || gcode_busy.get()
                    />
                    {move || {
                        if gcode_busy.get() {
                            gcode_progress.get().unwrap_or_else(|| "Procesando G-code…".to_string())
                        } else {
                            "Reemplazar G-code".to_string()
                        }
                    }}
                </label>

                <div class="file-status file-stl">
                    <span class="file-name">{file.file_name}</span>
                    <span>{format::megabytes(file.size_bytes)}</span>
                    <button
                        type="button"
                        class="download download-stl"
                        disabled=move || stl_downloading.get()
                        on:click=download_stl
                    >
                        {move || stl_progress.get().unwrap_or_else(|| "Descargar STL".to_string())}
                    </button>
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
