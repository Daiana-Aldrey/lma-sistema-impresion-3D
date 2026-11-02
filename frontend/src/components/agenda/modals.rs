//! Modales interactivos para detalles de trabajo, cambio de estado de impresora,
//! registro de nueva impresora y asignación de nuevos trabajos.

use leptos::prelude::*;

use super::types::{Printer, ScheduledJob};

// JOB DETAILS

#[component]
pub fn JobDetailModal<FClose, FReassign, FCancel, FComplete>(
    job: ScheduledJob,
    printers: Vec<Printer>,
    on_close: FClose,
    on_reassign: FReassign,
    on_cancel: FCancel,
    on_complete: FComplete,
) -> impl IntoView
where
    FClose: Fn() + 'static + Copy,
    FReassign: Fn(i64, i64) + 'static + Copy,
    FCancel: Fn(i64) + 'static + Copy,
    FComplete: Fn(i64) + 'static + Copy,
{
    let reassign_id = RwSignal::new(job.printer_id);
    let job_id = job.id;
    let printer_name = printers
        .iter()
        .find(|p| p.id == job.printer_id)
        .map(|p| p.name.clone())
        .unwrap_or_else(|| "Sin asignar".to_string());

    let time_str = format!(
        "{} - {} ({}h)",
        job.start_time_str(),
        job.end_time_str(),
        job.duration
    );

    let (p_label, p_badge_class) = match job.priority.to_lowercase().as_str() {
        p if p.contains("urgente") || p.contains("urgent") => ("Urgente", "bg-rose-500/20 text-rose-300 border-rose-500/30"),
        p if p.contains("alta") || p.contains("high") || p.contains("docente") || p.contains("investiga") || p.contains("uba") => ("Alta", "bg-amber-500/20 text-amber-300 border-amber-500/30"),
        _ => ("Regular", "bg-emerald-500/20 text-emerald-300 border-emerald-500/30"),
    };

    view! {
        <div class="fixed inset-0 bg-slate-900/60 backdrop-blur-sm z-50 flex items-center justify-center p-4">
            <div
                class="bg-white rounded-2xl max-w-lg w-full shadow-2xl overflow-hidden border border-slate-100"
                on:click=move |e| e.stop_propagation()
            >
                // Encabezado del modal
                <div class="bg-slate-900 text-white p-5 flex items-start justify-between">
                    <div>
                        <div class="flex items-center gap-2 mb-1.5">
                            <span class="px-2.5 py-0.5 rounded text-[10px] font-extrabold uppercase tracking-wider bg-fiuba-blue text-white">
                                {job.code.clone()}
                            </span>
                            <span class=format!("px-2 py-0.5 rounded text-[10px] font-bold uppercase tracking-wider border {}", p_badge_class)>
                                {p_label}
                            </span>
                        </div>
                        <h3 class="text-xl font-bold text-white">{job.title.clone()}</h3>
                    </div>
                    <button
                        on:click=move |_| on_close()
                        class="text-slate-400 hover:text-white transition p-1"
                    >
                        <i class="fa-solid fa-xmark text-xl"></i>
                    </button>
                </div>

                // Contenido del modal
                <div class="p-6 space-y-4 text-sm">
                    // Grilla de información
                    <div class="grid grid-cols-2 gap-4 bg-slate-50 p-4 rounded-xl border border-slate-200">
                        <div>
                            <span class="text-xs text-slate-400 block font-medium">"Solicitante"</span>
                            <span class="font-semibold text-slate-800">{job.requester.clone()}</span>
                        </div>
                        <div>
                            <span class="text-xs text-slate-400 block font-medium">"Email de contacto"</span>
                            <span class="font-semibold text-slate-800 truncate block">{job.email.clone()}</span>
                        </div>
                        <div>
                            <span class="text-xs text-slate-400 block font-medium">"Impresora Asignada"</span>
                            <span class="font-semibold text-fiuba-blue">{printer_name}</span>
                        </div>
                        <div>
                            <span class="text-xs text-slate-400 block font-medium">"Horario Programado"</span>
                            <span class="font-semibold text-slate-800">{time_str}</span>
                        </div>
                    </div>

                    // Reasignar Impresora
                    <div class="space-y-1">
                        <label class="block text-xs font-bold text-slate-600 uppercase">
                            "Cambiar Impresora Asignada"
                        </label>
                        <div class="flex gap-2">
                            <select
                                class="flex-1 px-3 py-2 border border-slate-300 rounded-lg text-xs font-medium focus:ring-2 focus:ring-fiuba-blue bg-white"
                                on:change=move |ev| {
                                    if let Ok(val) = event_target_value(&ev).parse::<i64>() {
                                        reassign_id.set(val);
                                    }
                                }
                            >
                                {printers
                                    .iter()
                                    .map(|p| {
                                        let is_sel = p.id == job.printer_id;
                                        view! {
                                            <option value=p.id selected=is_sel>
                                                {p.name.clone()}
                                            </option>
                                        }
                                    })
                                    .collect_view()}
                            </select>
                            <button
                                on:click=move |_| on_reassign(job_id, reassign_id.get())
                                class="px-3 py-2 bg-slate-800 hover:bg-slate-900 text-white text-xs font-semibold rounded-lg transition"
                            >
                                "Reasignar"
                            </button>
                        </div>
                    </div>

                    // Detalles de Archivo & Slicing
                    <div class="space-y-2">
                        <h4 class="text-xs font-bold text-slate-500 uppercase tracking-wider">
                            "Archivos y Laminación (G-Code)"
                        </h4>
                        <div class="flex items-center justify-between p-3 rounded-xl border border-slate-200 bg-white shadow-sm">
                            <div class="flex items-center space-x-3">
                                <div class="w-8 h-8 rounded-lg bg-blue-50 text-fiuba-blue flex items-center justify-center font-bold">
                                    <i class="fa-solid fa-file-code"></i>
                                </div>
                                <div>
                                    <p class="font-medium text-slate-800 text-xs">{job.gcode_name.clone()}</p>
                                    <p class="text-[10px] text-slate-400">"Laminado con PrusaSlicer • Capa 0.2mm"</p>
                                </div>
                            </div>
                            <span class="px-2.5 py-1 bg-emerald-100 text-emerald-800 text-[10px] font-bold rounded-md flex items-center gap-1 border border-emerald-200">
                                <i class="fa-solid fa-check"></i>
                                "G-code Listo"
                            </span>
                        </div>
                    </div>

                    // Observaciones
                    <div>
                        <span class="text-xs text-slate-400 block font-medium mb-1">
                            "Descripción / Notas del Ticket"
                        </span>
                        <p class="text-xs text-slate-600 bg-slate-50 p-3 rounded-lg border border-slate-200 italic">
                            {format!("\"{}\"", job.desc)}
                        </p>
                    </div>
                </div>

                // Acciones de pie de página
                <div class="bg-slate-50 px-6 py-4 border-t border-slate-200 flex items-center justify-between">
                    <button
                        on:click=move |_| on_cancel(job_id)
                        class="px-3.5 py-2 bg-red-50 hover:bg-red-100 text-red-600 rounded-lg text-xs font-semibold border border-red-200 transition"
                    >
                        "Cancelar Trabajo"
                    </button>
                    <div class="flex items-center space-x-2">
                        <button
                            on:click=move |_| on_close()
                            class="px-4 py-2 bg-slate-200 hover:bg-slate-300 text-slate-700 rounded-lg text-xs font-semibold transition"
                        >
                            "Cerrar"
                        </button>
                        <button
                            on:click=move |_| on_complete(job_id)
                            class="px-4 py-2 bg-fiuba-blue hover:bg-fiuba-celeb text-white rounded-lg text-xs font-semibold transition shadow-sm"
                        >
                            "Completar Impresión"
                        </button>
                    </div>
                </div>
            </div>
        </div>
    }
}

// GESTIÓN DE ESTADO DE IMPRESORA

#[component]
pub fn PrinterStatusModal<FClose, FSave, FDelete>(
    printer: Printer,
    on_close: FClose,
    on_save: FSave,
    on_delete: FDelete,
) -> impl IntoView
where
    FClose: Fn() + 'static + Copy,
    FSave: Fn(i64, String) + 'static + Copy,
    FDelete: Fn(i64) + 'static + Copy,
{
    let selected_status = RwSignal::new(printer.status.to_lowercase());
    let printer_id = printer.id;

    view! {
        <div class="fixed inset-0 bg-slate-900/60 backdrop-blur-sm z-50 flex items-center justify-center p-4">
            <div
                class="bg-white rounded-2xl max-w-md w-full shadow-2xl overflow-hidden border border-slate-100"
                on:click=move |e| e.stop_propagation()
            >
                <div class="bg-slate-900 text-white p-5 flex items-center justify-between">
                    <div class="flex items-center space-x-3">
                        <div class="w-9 h-9 rounded-xl bg-fiuba-blue flex items-center justify-center shadow-inner">
                            <i class="fa-solid fa-sliders text-white"></i>
                        </div>
                        <div>
                            <h3 class="text-lg font-bold text-white">{printer.name.clone()}</h3>
                            <p class="text-xs text-slate-400">"Actualizar Estado"</p>
                        </div>
                    </div>
                    <button
                        on:click=move |_| on_close()
                        class="text-slate-400 hover:text-white transition"
                    >
                        <i class="fa-solid fa-xmark text-xl"></i>
                    </button>
                </div>

                <div class="p-6 space-y-4">
                    <div>
                        <label class="block text-xs font-bold text-slate-700 uppercase mb-2">
                            "Seleccionar Nuevo Estado"
                        </label>
                        <div class="space-y-2">
                            // Disponible
                            <label class="flex items-center p-3 rounded-xl border border-slate-200 hover:bg-slate-50 cursor-pointer transition">
                                <input
                                    type="radio"
                                    name="printer-status-opt"
                                    value="available"
                                    checked=move || selected_status.get() == "available"
                                    on:change=move |_| selected_status.set("available".to_string())
                                    class="text-emerald-600 focus:ring-emerald-500"
                                />
                                <span class="ml-3 flex items-center gap-2 text-sm font-semibold text-slate-800">
                                    <span class="w-2.5 h-2.5 rounded-full bg-emerald-500"></span>
                                    "Disponible (Available)"
                                </span>
                            </label>

                            // En Ejecución
                            <label class="flex items-center p-3 rounded-xl border border-slate-200 hover:bg-slate-50 cursor-pointer transition">
                                <input
                                    type="radio"
                                    name="printer-status-opt"
                                    value="busy"
                                    checked=move || selected_status.get() == "busy"
                                    on:change=move |_| selected_status.set("busy".to_string())
                                    class="text-blue-600 focus:ring-blue-500"
                                />
                                <span class="ml-3 flex items-center gap-2 text-sm font-semibold text-slate-800">
                                    <span class="w-2.5 h-2.5 rounded-full bg-blue-500"></span>
                                    "En Ejecución (Busy)"
                                </span>
                            </label>

                            // Mantenimiento
                            <label class="flex items-center p-3 rounded-xl border border-slate-200 hover:bg-slate-50 cursor-pointer transition">
                                <input
                                    type="radio"
                                    name="printer-status-opt"
                                    value="maintenance"
                                    checked=move || selected_status.get() == "maintenance"
                                    on:change=move |_| selected_status.set("maintenance".to_string())
                                    class="text-amber-600 focus:ring-amber-500"
                                />
                                <span class="ml-3 flex items-center gap-2 text-sm font-semibold text-slate-800">
                                    <span class="w-2.5 h-2.5 rounded-full bg-amber-500"></span>
                                    "Mantenimiento (Maintenance)"
                                </span>
                            </label>

                            // Offline
                            <label class="flex items-center p-3 rounded-xl border border-slate-200 hover:bg-slate-50 cursor-pointer transition">
                                <input
                                    type="radio"
                                    name="printer-status-opt"
                                    value="offline"
                                    checked=move || selected_status.get() == "offline"
                                    on:change=move |_| selected_status.set("offline".to_string())
                                    class="text-slate-600 focus:ring-slate-500"
                                />
                                <span class="ml-3 flex items-center gap-2 text-sm font-semibold text-slate-800">
                                    <span class="w-2.5 h-2.5 rounded-full bg-slate-400"></span>
                                    "Offline / Apagada"
                                </span>
                            </label>
                        </div>
                    </div>

                </div>

                <div class="bg-slate-50 px-6 py-4 border-t border-slate-200 flex items-center justify-between">
                    <button
                        type="button"
                        on:click=move |_| on_delete(printer_id)
                        class="px-3 py-2 bg-rose-50 hover:bg-rose-100 text-rose-700 border border-rose-200 rounded-lg text-xs font-semibold transition flex items-center gap-1.5"
                        title="Eliminar esta impresora del sistema"
                    >
                        <i class="fa-solid fa-trash-can"></i>
                        <span>"Eliminar Impresora"</span>
                    </button>

                    <div class="flex items-center space-x-2">
                        <button
                            type="button"
                            on:click=move |_| on_close()
                            class="px-4 py-2 bg-slate-200 hover:bg-slate-300 text-slate-700 rounded-lg text-xs font-semibold transition"
                        >
                            "Cancelar"
                        </button>
                        <button
                            type="button"
                            on:click=move |_| on_save(printer_id, selected_status.get())
                            class="px-4 py-2 bg-fiuba-blue hover:bg-fiuba-celeb text-white rounded-lg text-xs font-semibold transition shadow-sm"
                        >
                            "Guardar Cambios"
                        </button>
                    </div>
                </div>
            </div>
        </div>
    }
}

//  AGREGAR NUEVA IMPRESORA

#[component]
pub fn NewPrinterModal<FClose, FCreate>(
    on_close: FClose,
    on_create: FCreate,
) -> impl IntoView
where
    FClose: Fn() + 'static + Copy,
    FCreate: Fn(String, Option<i64>) + 'static + Copy,
{
    let name_val = RwSignal::new(String::new());
    let cap_val = RwSignal::new(String::new());

    let on_submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let name = name_val.get().trim().to_string();
        if !name.is_empty() {
            let cap = cap_val.get().trim().parse::<i64>().ok();
            on_create(name, cap);
        }
    };

    view! {
        <div class="fixed inset-0 bg-slate-900/60 backdrop-blur-sm z-50 flex items-center justify-center p-4">
            <div
                class="bg-white rounded-2xl max-w-md w-full shadow-2xl overflow-hidden border border-slate-100"
                on:click=move |e| e.stop_propagation()
            >
                <div class="bg-slate-900 text-white p-5 flex items-center justify-between">
                    <h3 class="text-lg font-bold text-white flex items-center gap-2">
                        <i class="fa-solid fa-print text-fiuba-celeb"></i>
                        "Registrar Nueva Impresora"
                    </h3>
                    <button
                        on:click=move |_| on_close()
                        class="text-slate-400 hover:text-white transition"
                    >
                        <i class="fa-solid fa-xmark text-xl"></i>
                    </button>
                </div>

                <form on:submit=on_submit class="p-6 space-y-4">
                    <div>
                        <label class="block text-xs font-bold text-slate-700 uppercase mb-1">
                            "Nombre / Modelo de Impresora"
                        </label>
                        <input
                            type="text"
                            required
                            placeholder="Ej: Ender 3 S1 — 05"
                            bind:value=name_val
                            class="w-full px-3 py-2 border border-slate-300 rounded-lg text-sm focus:outline-none focus:ring-2 focus:ring-fiuba-blue"
                        />
                    </div>

                    <div>
                        <label class="block text-xs font-bold text-slate-700 uppercase mb-1">
                            "Capacidad Máxima (mm³)"
                        </label>
                        <input
                            type="number"
                            placeholder="Ej: 220220250"
                            bind:value=cap_val
                            class="w-full px-3 py-2 border border-slate-300 rounded-lg text-sm focus:outline-none focus:ring-2 focus:ring-fiuba-blue"
                        />
                    </div>

                    <div class="bg-slate-50 p-3 rounded-lg border border-slate-200 text-xs text-slate-600">
                        "Esta acción ejecutará un " <code>"POST /api/v1/printers"</code> " con los parámetros " <code>"name"</code> " y " <code>"max_capacity_mm3"</code> "."
                    </div>

                    <div class="flex justify-end space-x-2 pt-2">
                        <button
                            type="button"
                            on:click=move |_| on_close()
                            class="px-4 py-2 bg-slate-200 hover:bg-slate-300 text-slate-700 rounded-lg text-xs font-semibold transition"
                        >
                            "Cancelar"
                        </button>
                        <button
                            type="submit"
                            class="px-4 py-2 bg-fiuba-blue hover:bg-fiuba-celeb text-white rounded-lg text-xs font-semibold transition shadow-sm"
                        >
                            "Crear Impresora"
                        </button>
                    </div>
                </form>
            </div>
        </div>
    }
}

// =========================================================================
// MODAL 4: ASIGNAR NUEVO TRABAJO (NEW JOB MODAL)
// =========================================================================

#[derive(Debug, Clone)]
pub struct NewJobFormData {
    pub code: String,
    pub title: String,
    pub requester: String,
    pub email: String,
    pub printer_id: i64,
    pub start_time: String,
    pub duration: f64,
    pub priority: String,
}

#[component]
pub fn NewJobModal<FClose, FSubmit>(
    printers: Vec<Printer>,
    on_close: FClose,
    on_submit_job: FSubmit,
) -> impl IntoView
where
    FClose: Fn() + 'static + Copy,
    FSubmit: Fn(NewJobFormData) + 'static + Copy,
{
    let code = RwSignal::new("LMA-188".to_string());
    let title = RwSignal::new(String::new());
    let requester = RwSignal::new(String::new());
    let email = RwSignal::new(String::new());
    let printer_id = RwSignal::new(printers.first().map(|p| p.id).unwrap_or(1));
    let start_time = RwSignal::new("12:00".to_string());
    let duration_str = RwSignal::new("2.0".to_string());
    let priority = RwSignal::new("Regular".to_string());

    let on_submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let dur = duration_str.get().parse::<f64>().unwrap_or(2.0);
        on_submit_job(NewJobFormData {
            code: code.get(),
            title: title.get(),
            requester: requester.get(),
            email: email.get(),
            printer_id: printer_id.get(),
            start_time: start_time.get(),
            duration: dur,
            priority: priority.get(),
        });
    };

    view! {
        <div class="fixed inset-0 bg-slate-900/60 backdrop-blur-sm z-50 flex items-center justify-center p-4">
            <div
                class="bg-white rounded-2xl max-w-lg w-full shadow-2xl overflow-hidden border border-slate-100"
                on:click=move |e| e.stop_propagation()
            >
                <div class="bg-slate-900 text-white p-5 flex items-center justify-between">
                    <h3 class="text-lg font-bold text-white flex items-center gap-2">
                        <i class="fa-solid fa-calendar-plus text-emerald-400"></i>
                        "Asignar Trabajo de Impresión"
                    </h3>
                    <button
                        on:click=move |_| on_close()
                        class="text-slate-400 hover:text-white transition"
                    >
                        <i class="fa-solid fa-xmark text-xl"></i>
                    </button>
                </div>

                <form on:submit=on_submit class="p-6 space-y-4">
                    <div class="grid grid-cols-2 gap-3">
                        <div>
                            <label class="block text-xs font-bold text-slate-700 uppercase mb-1">
                                "Código / Ticket ID"
                            </label>
                            <input
                                type="text"
                                required
                                bind:value=code
                                class="w-full px-3 py-2 border border-slate-300 rounded-lg text-sm focus:outline-none focus:ring-2 focus:ring-fiuba-blue"
                            />
                        </div>
                        <div>
                            <label class="block text-xs font-bold text-slate-700 uppercase mb-1">
                                "Nombre de la Pieza"
                            </label>
                            <input
                                type="text"
                                required
                                placeholder="Ej: Engranaje Helicoidal"
                                bind:value=title
                                class="w-full px-3 py-2 border border-slate-300 rounded-lg text-sm focus:outline-none focus:ring-2 focus:ring-fiuba-blue"
                            />
                        </div>
                    </div>

                    <div class="grid grid-cols-2 gap-3">
                        <div>
                            <label class="block text-xs font-bold text-slate-700 uppercase mb-1">
                                "Solicitante"
                            </label>
                            <input
                                type="text"
                                required
                                placeholder="Ing. Carlos Pérez"
                                bind:value=requester
                                class="w-full px-3 py-2 border border-slate-300 rounded-lg text-sm focus:outline-none focus:ring-2 focus:ring-fiuba-blue"
                            />
                        </div>
                        <div>
                            <label class="block text-xs font-bold text-slate-700 uppercase mb-1">
                                "Email"
                            </label>
                            <input
                                type="email"
                                required
                                placeholder="cperez@fi.uba.ar"
                                bind:value=email
                                class="w-full px-3 py-2 border border-slate-300 rounded-lg text-sm focus:outline-none focus:ring-2 focus:ring-fiuba-blue"
                            />
                        </div>
                    </div>

                    <div class="grid grid-cols-3 gap-3">
                        <div>
                            <label class="block text-xs font-bold text-slate-700 uppercase mb-1">
                                "Impresora"
                            </label>
                            <select
                                class="w-full px-3 py-2 border border-slate-300 rounded-lg text-sm focus:outline-none focus:ring-2 focus:ring-fiuba-blue bg-white"
                                on:change=move |ev| {
                                    if let Ok(val) = event_target_value(&ev).parse::<i64>() {
                                        printer_id.set(val);
                                    }
                                }
                            >
                                {printers
                                    .iter()
                                    .map(|p| {
                                        view! {
                                            <option value=p.id>
                                                {p.name.clone()}
                                            </option>
                                        }
                                    })
                                    .collect_view()}
                            </select>
                        </div>
                        <div>
                            <label class="block text-xs font-bold text-slate-700 uppercase mb-1">
                                "Hora Inicio"
                            </label>
                            <input
                                type="time"
                                required
                                bind:value=start_time
                                class="w-full px-3 py-2 border border-slate-300 rounded-lg text-sm focus:outline-none focus:ring-2 focus:ring-fiuba-blue"
                            />
                        </div>
                        <div>
                            <label class="block text-xs font-bold text-slate-700 uppercase mb-1">
                                "Duración (hs)"
                            </label>
                            <input
                                type="number"
                                step="0.5"
                                min="0.5"
                                max="10"
                                required
                                bind:value=duration_str
                                class="w-full px-3 py-2 border border-slate-300 rounded-lg text-sm focus:outline-none focus:ring-2 focus:ring-fiuba-blue"
                            />
                        </div>
                    </div>

                    <div>
                        <label class="block text-xs font-bold text-slate-700 uppercase mb-1">
                            "Prioridad"
                        </label>
                        <select
                            class="w-full px-3 py-2 border border-slate-300 rounded-lg text-sm focus:outline-none focus:ring-2 focus:ring-fiuba-blue bg-white"
                            on:change=move |ev| priority.set(event_target_value(&ev))
                        >
                            <option value="Regular" selected=move || priority.get() == "Regular">"Regular (Verde)"</option>
                            <option value="Alta" selected=move || priority.get() == "Alta">"Alta (Amarillo)"</option>
                            <option value="Urgente" selected=move || priority.get() == "Urgente">"Urgente (Rojo)"</option>
                        </select>
                    </div>

                    <div class="flex justify-end space-x-2 pt-2">
                        <button
                            type="button"
                            on:click=move |_| on_close()
                            class="px-4 py-2 bg-slate-200 hover:bg-slate-300 text-slate-700 rounded-lg text-xs font-semibold transition"
                        >
                            "Cancelar"
                        </button>
                        <button
                            type="submit"
                            class="px-4 py-2 bg-emerald-600 hover:bg-emerald-700 text-white rounded-lg text-xs font-semibold transition shadow-sm"
                        >
                            "Programar Trabajo"
                        </button>
                    </div>
                </form>
            </div>
        </div>
    }
}
