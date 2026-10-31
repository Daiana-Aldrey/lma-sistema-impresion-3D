
pub mod api;
pub mod console_drawer;
pub mod job_card;
pub mod modals;
pub mod toasts;
pub mod types;
pub mod week_view;

use leptos::prelude::*;
use leptos::task::spawn_local;

use self::api::{
    assign_job_color, fetch_backend_jobs, fetch_backend_printers, initial_mock_jobs, initial_mock_printers,
    send_cancel_job, send_complete_job, send_create_printer, send_delete_printer, send_printer_status,
    send_reassign_job,
};
use self::job_card::JobCard;
use self::modals::{JobDetailModal, NewJobFormData, NewJobModal, NewPrinterModal, PrinterStatusModal};
use self::toasts::ToastContainer;
pub use self::types::{ApiLogEntry, Printer, ScheduledJob, ToastKind, ToastNotification, ViewMode};
use self::week_view::WeekView;
use crate::calendar::{CalendarDate, clock_label, js_sys, now_minutes};

const START_HOUR: f64 = 8.0;
const END_HOUR: f64 = 18.0;
const SLOT_HEIGHT: f64 = 80.0; // 80px por cada hora 

#[component]
pub fn PrinterAgenda() -> impl IntoView {
    // Fecha actual por defecto
    let current_date = RwSignal::new(CalendarDate::today());
    let view_mode = RwSignal::new(ViewMode::Day);

    // Listas principales de datos
    let printers = RwSignal::new(initial_mock_printers());
    let jobs = RwSignal::new(initial_mock_jobs());

    // Estado de modales y selecciones
    let selected_job = RwSignal::new(Option::<ScheduledJob>::None);
    let selected_printer_for_status = RwSignal::new(Option::<Printer>::None);
    let show_new_printer_modal = RwSignal::new(false);
    let show_new_job_modal = RwSignal::new(false);

    let is_refreshing = RwSignal::new(false);
    let toasts = RwSignal::new(Vec::<ToastNotification>::new());
    let api_logs = RwSignal::new(Vec::<ApiLogEntry>::new());

    // Drag and Drop
    let dragged_job_id = RwSignal::new(Option::<i64>::None);
    let drag_over_slot = RwSignal::new(Option::<(i64, f64)>::None);

    // Helper para registrar llamadas en la consola HTTP
    let log_api_call = move |endpoint: &str, status: u16, message: &str| {
        api_logs.update(|list| {
            list.push(ApiLogEntry {
                time: clock_label(),
                endpoint: endpoint.to_string(),
                status,
                message: message.to_string(),
            });
        });
    };

    // Helper para notificaciones
    let show_toast = move |message: &str, kind: ToastKind| {
        let toast_id = js_sys::Math::random() as u64;
        toasts.update(|list| {
            list.push(ToastNotification {
                id: toast_id,
                message: message.to_string(),
                kind,
            });
        });

        // Eliminar después de 3 segundos
        set_timeout(
            move || {
                toasts.update(|list| list.retain(|t| t.id != toast_id));
            },
            std::time::Duration::from_secs(3),
        );
    };

    // Función de sincronización con el servidor Rust
    let sync_api_data = move || {
        is_refreshing.set(true);
        spawn_local(async move {
            match fetch_backend_printers().await {
                Ok(data) if !data.is_empty() => {
                    printers.set(data);
                    log_api_call(
                        "GET /api/v1/printers",
                        200,
                        "Lista de impresoras actualizada desde backend.",
                    );
                }
                Ok(_) => {
                    log_api_call(
                        "GET /api/v1/printers",
                        200,
                        "Servidor activo. Manteniendo datos locales.",
                    );
                }
                Err(err) => {
                    log_api_call(
                        "GET /api/v1/printers",
                        0,
                        &format!("Servidor local offline: {err}. Usando simulación local."),
                    );
                }
            }

            // Sincronizar trabajos
            match fetch_backend_jobs().await {
                Ok(data) if !data.is_empty() => {
                    jobs.set(data);
                    log_api_call(
                        "GET /api/v1/scheduler/jobs",
                        200,
                        "Trabajos sincronizados con API Rust.",
                    );
                    show_toast("Datos sincronizados con API Rust", ToastKind::Success);
                }
                _ => {
                    log_api_call(
                        "GET /api/v1/scheduler/jobs",
                        200,
                        "Simulación local activa.",
                    );
                    show_toast("Datos sincronizados (Modo Local)", ToastKind::Info);
                }
            }

            is_refreshing.set(false);
        });
    };

    
    Effect::new(move |_| {
        sync_api_data();
    });

    // Horario actual para la línea roja indicadora
    let current_time_decimal = move || (now_minutes() as f64) / 60.0;

    let active_printers_count = move || {
        printers.get().iter().filter(|p| p.is_active()).count()
    };

    view! {
        <div class="space-y-4">
            // BARRA DE CONTROLES SUPERIOR 
            <div class="bg-white rounded-xl p-4 border border-slate-200 shadow-sm flex flex-col md:flex-row md:items-center justify-between gap-4">
                // Navegación de Fecha y Métricas de Estado
                <div class="flex items-center space-x-3 flex-wrap gap-y-2">
                    <div class="inline-flex rounded-lg border border-slate-200 bg-slate-50 p-1">
                        <button
                            on:click=move |_| {
                                current_date.update(|d| *d = d.add_days(-1));
                                show_toast("Fecha actualizada", ToastKind::Info);
                            }
                            title="Día anterior"
                            class="px-2.5 py-1 text-slate-600 hover:text-fiuba-blue hover:bg-white rounded-md transition text-sm font-medium"
                        >
                            <i class="fa-solid fa-chevron-left"></i>
                        </button>
                        <button
                            on:click=move |_| {
                                current_date.set(CalendarDate::new(2026, 9, 16).unwrap_or_else(CalendarDate::today));
                                show_toast("Mostrando fecha actual", ToastKind::Info);
                            }
                            title="Ir a hoy"
                            class="px-3 py-1 text-slate-700 hover:text-fiuba-blue hover:bg-white rounded-md transition text-sm font-semibold"
                        >
                            "Hoy"
                        </button>
                        <button
                            on:click=move |_| {
                                current_date.update(|d| *d = d.add_days(1));
                                show_toast("Fecha actualizada", ToastKind::Info);
                            }
                            title="Día siguiente"
                            class="px-2.5 py-1 text-slate-600 hover:text-fiuba-blue hover:bg-white rounded-md transition text-sm font-medium"
                        >
                            <i class="fa-solid fa-chevron-right"></i>
                        </button>
                    </div>

                    <span class="text-base font-bold text-slate-800 px-1">
                        {move || current_date.get().long_label()}
                    </span>

                    // Badges de Estado e Impresoras
                    <div class="hidden lg:flex items-center space-x-2 pl-2">
                        <div class="bg-slate-100 border border-slate-200 rounded-full px-3 py-1 flex items-center gap-2 text-xs">
                            <span class="w-2 h-2 rounded-full bg-emerald-500 animate-pulse"></span>
                            <span class="font-semibold text-emerald-700">"Laboratorio operativo"</span>
                        </div>
                        <div class="bg-slate-100 border border-slate-200 rounded-full px-3 py-1 flex items-center gap-1.5 text-xs text-slate-600">
                            <i class="fa-solid fa-print text-fiuba-blue"></i>
                            <span>
                                "Impresoras activas: "
                                <strong class="text-slate-800">
                                    {move || format!("{}/{}", active_printers_count(), printers.get().len())}
                                </strong>
                            </span>
                        </div>
                    </div>
                </div>

                // Controles de Vista & Acciones
                <div class="flex items-center space-x-3 flex-wrap gap-y-2">
                    // Selector Día / Semana
                    <div class="bg-slate-100 p-1 rounded-lg flex text-xs font-semibold border border-slate-200">
                        <button
                            on:click=move |_| view_mode.set(ViewMode::Day)
                            class=move || {
                                if view_mode.get() == ViewMode::Day {
                                    "px-3 py-1.5 rounded-md bg-white text-fiuba-blue shadow-sm font-semibold"
                                } else {
                                    "px-3 py-1.5 rounded-md text-slate-600 hover:text-slate-900"
                                }
                            }
                        >
                            "Día"
                        </button>
                        <button
                            on:click=move |_| view_mode.set(ViewMode::Week)
                            class=move || {
                                if view_mode.get() == ViewMode::Week {
                                    "px-3 py-1.5 rounded-md bg-white text-fiuba-blue shadow-sm font-semibold"
                                } else {
                                    "px-3 py-1.5 rounded-md text-slate-600 hover:text-slate-900"
                                }
                            }
                        >
                            "Semana"
                        </button>
                    </div>

                    // Botón Refrescar API
                    <button
                        on:click=move |_| sync_api_data()
                        class="px-3 py-1.5 bg-slate-100 hover:bg-slate-200 text-slate-700 rounded-lg text-xs font-semibold border border-slate-200 transition flex items-center gap-1.5"
                        title="Consultar /api/v1/scheduler/status"
                    >
                        <i
                            class=move || {
                                format!(
                                    "fa-solid fa-rotate text-slate-500 {}",
                                    if is_refreshing.get() { "fa-spin" } else { "" },
                                )
                            }
                        ></i>
                        <span>"Actualizar datos API"</span>
                    </button>

                    // Acciones principales: Nueva Impresora al lado de Asignar Trabajo
                    <div class="flex items-center gap-2">
                        <button
                            on:click=move |_| show_new_printer_modal.set(true)
                            class="px-3 py-1.5 bg-fiuba-blue hover:bg-fiuba-celeb text-white rounded-lg text-xs font-semibold transition shadow-sm flex items-center gap-1.5"
                        >
                            <i class="fa-solid fa-plus"></i>
                            <span>"Nueva Impresora"</span>
                        </button>

                        <button
                            on:click=move |_| show_new_job_modal.set(true)
                            class="px-3 py-1.5 bg-emerald-600 hover:bg-emerald-700 text-white rounded-lg text-xs font-semibold transition shadow-sm flex items-center gap-1.5"
                        >
                            <i class="fa-solid fa-calendar-plus"></i>
                            <span>"Asignar Trabajo"</span>
                        </button>
                    </div>
                </div>
            </div>

            // PRIORIDADES (Regular: Verde, Alta: Amarillo, Urgente: Rojo)
            <div class="flex items-center justify-end text-xs text-slate-500 bg-white px-4 py-2 rounded-xl border border-slate-200 shadow-sm">
                <div class="flex items-center space-x-3">
                    <span class="font-semibold text-slate-700">"Prioridad Trabajo:"</span>
                    <span class="px-2.5 py-0.5 rounded-full bg-emerald-100 text-emerald-800 font-semibold border border-emerald-300 flex items-center gap-1.5">
                        <span class="w-1.5 h-1.5 rounded-full bg-emerald-500"></span>
                        "Regular"
                    </span>
                    <span class="px-2.5 py-0.5 rounded-full bg-amber-100 text-amber-800 font-semibold border border-amber-300 flex items-center gap-1.5">
                        <span class="w-1.5 h-1.5 rounded-full bg-amber-500"></span>
                        "Alta"
                    </span>
                    <span class="px-2.5 py-0.5 rounded-full bg-rose-100 text-rose-800 font-semibold border border-rose-300 flex items-center gap-1.5">
                        <span class="w-1.5 h-1.5 rounded-full bg-rose-500"></span>
                        "Urgente"
                    </span>
                </div>
            </div>

            // GRILLA DE LA AGENDA 
            <div class="bg-white rounded-xl border border-slate-200 shadow-sm overflow-hidden flex flex-col w-full">
                {move || match view_mode.get() {
                    ViewMode::Week => {
                        view! {
                            <WeekView
                                current_date=current_date.into()
                                printers=printers.into()
                                jobs=jobs.into()
                            />
                        }
                            .into_any()
                    }
                    ViewMode::Day => {
                        let printer_list = printers.get();
                        let printer_count = printer_list.len().max(1);

                        // Hasta 9 impresoras se visualizan completas sin barra horizontal en escritorios estándar.
                        // A partir de más de 9 impresoras (o si la pantalla es < 1080px), se activa el scroll horizontal.
                        let (grid_style, total_min_width_style) = if printer_count <= 9 {
                            let col_min = 112;
                            let min_total = 64 + (printer_count * col_min);
                            (
                                format!("grid-template-columns: repeat({}, minmax(0, 1fr)); width: 100%;", printer_count),
                                format!("min-width: {}px;", min_total),
                            )
                        } else {
                            let col_min = 130;
                            let min_grid = printer_count * col_min;
                            let min_total = 64 + min_grid;
                            (
                                format!("grid-template-columns: repeat({}, minmax({col_min}px, 1fr)); min-width: {}px;", printer_count, min_grid),
                                format!("min-width: {}px;", min_total),
                            )
                        };

                        let now_dec = current_time_decimal();
                        let is_within_schedule = now_dec >= START_HOUR && now_dec <= END_HOUR;
                        let time_line_top = (now_dec - START_HOUR) * SLOT_HEIGHT;
                        let time_label = format!(
                            "{:02}:{:02}",
                            now_dec.floor() as u32,
                            ((now_dec - now_dec.floor()) * 60.0).round() as u32,
                        );

                        view! {
                            <div class="relative w-full overflow-x-auto">
                                <div class="w-full" style=total_min_width_style>
                                    // Encabezados de Columna (Impresoras)
                                    <div class="flex border-b border-slate-200 bg-slate-50/90 sticky top-0 z-20 backdrop-blur-sm w-full">
                                        // Columna Eje Horario Vacío 
                                        <div class="w-16 shrink-0 border-r border-slate-200 p-2 text-center text-[10px] font-bold text-slate-400 uppercase tracking-wider bg-slate-100 sticky left-0 z-30 flex items-center justify-center">
                                            "HORA"
                                        </div>

                                        // Columnas por Impresora 
                                        <div class="flex-1 grid divide-x divide-slate-200" style=grid_style.clone()>
                                            {printer_list
                                                .into_iter()
                                                .map(|p| {
                                                    let p_for_click = p.clone();
                                                    let printer_name = p.name.clone(); 
                                                    let status_badge = match p.status.to_lowercase().as_str() {
                                                        "available" => view! {
                                                            <span class="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-full text-[10px] font-medium bg-emerald-50 text-emerald-700 border border-emerald-200 truncate">
                                                                <span class="w-1.5 h-1.5 rounded-full bg-emerald-500 shrink-0"></span>
                                                                <span class="truncate">"Disp."</span>
                                                            </span>
                                                        }.into_any(),
                                                        "busy" => view! {
                                                            <span class="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-full text-[10px] font-medium bg-blue-50 text-blue-700 border border-blue-200 truncate">
                                                                <span class="w-1.5 h-1.5 rounded-full bg-blue-500 animate-pulse shrink-0"></span>
                                                                <span class="truncate">"Ejecución"</span>
                                                            </span>
                                                        }.into_any(),
                                                        "maintenance" => view! {
                                                            <span class="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-full text-[10px] font-medium bg-amber-50 text-amber-700 border border-amber-200 truncate">
                                                                <span class="w-1.5 h-1.5 rounded-full bg-amber-500 shrink-0"></span>
                                                                <span class="truncate">"Mantenim."</span>
                                                            </span>
                                                        }.into_any(),
                                                        _ => view! {
                                                            <span class="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-full text-[10px] font-medium bg-slate-100 text-slate-600 border border-slate-200 truncate">
                                                                <span class="w-1.5 h-1.5 rounded-full bg-slate-400 shrink-0"></span>
                                                                <span class="truncate">"Offline"</span>
                                                            </span>
                                                        }.into_any(),
                                                    };

                                                    view! {
                                                        <div
                                                            on:click=move |_| selected_printer_for_status.set(Some(p_for_click.clone()))
                                                            class="p-2 bg-white hover:bg-slate-50 transition cursor-pointer select-none group min-w-0 flex flex-col justify-between"
                                                            title=printer_name.clone()
                                                        >
                                                            <div class="flex items-center justify-between gap-1 min-w-0">
                                                                <h3 class="font-bold text-xs text-slate-800 group-hover:text-fiuba-blue transition truncate">
                                                                    {printer_name.clone()}
                                                                </h3>
                                                                <i class="fa-solid fa-gear text-slate-300 group-hover:text-fiuba-blue text-[10px] shrink-0"></i>
                                                            </div>
                                                            <div class="mt-1 flex items-center justify-between text-[10px] gap-1 min-w-0">
                                                                {status_badge}
                                                            </div>
                                                        </div>
                                                    }
                                                })
                                                .collect_view()}
                                        </div>
                                    </div>

                                    // Cuerpo del Timeline
                                    <div class="relative flex w-full">
                                        // Eje Vertical de Horarios (08:00 a 18:00)
                                        <div class="w-16 shrink-0 border-r border-slate-200 bg-slate-50 select-none text-[11px] text-slate-400 font-medium sticky left-0 z-10">
                                            {(8..=18)
                                                .map(|hour| {
                                                    let time_str = format!("{:02}:00", hour);
                                                    let half_str = format!("{:02}:30", hour);
                                                    view! {
                                                        <div class="timeline-hour-slot border-b border-slate-200/60 pr-2 pt-2 text-right relative">
                                                            <span>{time_str}</span>
                                                            <span class="absolute right-2 top-[40px] text-[9px] text-slate-300 font-normal">
                                                                {half_str}
                                                            </span>
                                                        </div>
                                                    }
                                                })
                                                .collect_view()}
                                        </div>

                                        // Grilla Principal y Bloques de Trabajo
                                        <div class="flex-1 relative bg-white grid divide-x divide-slate-200" style=grid_style>
                                            // Línea Indicadora de Tiempo Actual
                                            <div
                                                class=format!(
                                                    "time-indicator-line absolute left-0 right-0 z-20 border-t-2 border-red-500 pointer-events-none flex items-center {}",
                                                    if is_within_schedule { "" } else { "hidden" }
                                                )
                                                style=format!("top: {}px;", time_line_top)
                                            >
                                                <span class="bg-red-500 text-white text-[10px] font-bold px-1.5 py-0.5 rounded-r shadow-sm -mt-2.5 flex items-center gap-1">
                                                    <span class="w-1.5 h-1.5 rounded-full bg-white animate-ping"></span>
                                                    <span>{time_label}</span>
                                                </span>
                                            </div>

                                            // Columnas de impresoras
                                            {printers
                                                .get()
                                                .into_iter()
                                                .map(|printer| {
                                                    let printer_id = printer.id;
                                                    let printer_jobs = move || {
                                                        jobs.get()
                                                            .into_iter()
                                                            .filter(|j| j.printer_id == printer_id)
                                                            .collect::<Vec<_>>()
                                                    };

                                                    view! {
                                                        <div class="relative h-full select-none min-h-[880px] min-w-0">
                                                            // Horas de la columna
                                                            {(8..=18)
                                                                .map(|hour| {
                                                                    let hour_f = hour as f64;
                                                                    let is_drag_over = move || {
                                                                        drag_over_slot.get() == Some((printer_id, hour_f))
                                                                    };

                                                                    view! {
                                                                        <div
                                                                            class=move || {
                                                                                format!(
                                                                                    "timeline-hour-slot border-b border-slate-100 w-full relative transition-colors {}",
                                                                                    if is_drag_over() { "slot-drag-target" } else { "" },
                                                                                )
                                                                            }
                                                                            on:dragover=move |ev| {
                                                                                ev.prevent_default();
                                                                                drag_over_slot.set(Some((printer_id, hour_f)));
                                                                            }
                                                                            on:dragleave=move |_| {
                                                                                if drag_over_slot.get() == Some((printer_id, hour_f)) {
                                                                                    drag_over_slot.set(None);
                                                                                }
                                                                            }
                                                                            on:drop=move |ev| {
                                                                                ev.prevent_default();
                                                                                drag_over_slot.set(None);
                                                                                if let Some(job_id) = dragged_job_id.get() {
                                                                                    jobs.update(|list| {
                                                                                        if let Some(j) = list.iter_mut().find(|j| j.id == job_id) {
                                                                                            j.printer_id = printer_id;
                                                                                            j.start_hour = hour_f;
                                                                                        }
                                                                                    });
                                                                                    show_toast("Trabajo reasignado mediante arrastre", ToastKind::Success);
                                                                                    log_api_call(
                                                                                        &format!("PATCH /api/v1/scheduler/jobs/{job_id}"),
                                                                                        200,
                                                                                        "Reasignación de impresora y horario guardada.",
                                                                                    );
                                                                                    let start_str = format!("2026-09-16T{:02}:00", hour);
                                                                                    spawn_local(async move {
                                                                                        let _ = send_reassign_job(job_id, printer_id, &start_str).await;
                                                                                    });
                                                                                }
                                                                            }
                                                                        >
                                                                            <div class="absolute top-[40px] left-0 right-0 border-b border-dashed border-slate-100"></div>
                                                                        </div>
                                                                    }
                                                                })
                                                                .collect_view()}

                                                            // Tarjetas de trabajos en esta impresora
                                                            {move || {
                                                                printer_jobs()
                                                                    .into_iter()
                                                                    .map(|job| {
                                                                        view! {
                                                                            <JobCard
                                                                                job=job
                                                                                on_select=move |selected| selected_job.set(Some(selected))
                                                                                on_drag_start=move |id| dragged_job_id.set(Some(id))
                                                                            />
                                                                        }
                                                                    })
                                                                    .collect_view()
                                                            }}
                                                        </div>
                                                    }
                                                })
                                                .collect_view()}
                                        </div>
                                    </div>
                                </div>
                            </div>
                        }
                            .into_any()
                    }
                }}
            </div>

            // MODALES INTERACTIVOS 
            // Modal de Detalles de Trabajo
            {move || {
                selected_job.get().map(|job| {
                    view! {
                        <JobDetailModal
                            job=job
                            printers=printers.get()
                            on_close=move || selected_job.set(None)
                            on_reassign=move |job_id, new_printer_id| {
                                jobs.update(|list| {
                                    if let Some(j) = list.iter_mut().find(|j| j.id == job_id) {
                                        j.printer_id = new_printer_id;
                                    }
                                });
                                selected_job.set(None);
                                show_toast("Trabajo reasignado a otra impresora", ToastKind::Success);
                                log_api_call(
                                    &format!("PATCH /api/v1/scheduler/jobs/{job_id}"),
                                    200,
                                    "Reasignación de impresora guardada.",
                                );
                                spawn_local(async move {
                                    let _ = send_reassign_job(job_id, new_printer_id, "2026-09-16T10:00").await;
                                });
                            }
                            on_cancel=move |job_id| {
                                jobs.update(|list| list.retain(|j| j.id != job_id));
                                selected_job.set(None);
                                show_toast("Trabajo cancelado", ToastKind::Info);
                                log_api_call(
                                    &format!("DELETE /api/v1/scheduler/jobs/{job_id}"),
                                    200,
                                    "Trabajo removido de la agenda.",
                                );
                                spawn_local(async move {
                                    let _ = send_cancel_job(job_id).await;
                                });
                            }
                            on_complete=move |job_id| {
                                if let Some(target_job) = jobs.get().iter().find(|j| j.id == job_id).cloned() {
                                    printers.update(|p_list| {
                                        if let Some(p) = p_list.iter_mut().find(|p| p.id == target_job.printer_id) {
                                            p.status = "available".to_string();
                                        }
                                    });
                                }
                                jobs.update(|list| list.retain(|j| j.id != job_id));
                                selected_job.set(None);
                                show_toast("Impresión marcada como completada", ToastKind::Success);
                                log_api_call(
                                    &format!("POST /api/v1/scheduler/jobs/{job_id}/complete"),
                                    200,
                                    "Impresión finalizada.",
                                );
                                spawn_local(async move {
                                    let _ = send_complete_job(job_id).await;
                                });
                            }
                        />
                    }
                })
            }}

            // Modal de Estado de Impresora
            {move || {
                selected_printer_for_status.get().map(|printer| {
                    view! {
                        <PrinterStatusModal
                            printer=printer
                            on_close=move || selected_printer_for_status.set(None)
                            on_save=move |printer_id, new_status| {
                                printers.update(|list| {
                                    if let Some(p) = list.iter_mut().find(|p| p.id == printer_id) {
                                        p.status = new_status.clone();
                                    }
                                });
                                selected_printer_for_status.set(None);
                                show_toast("Estado de impresora actualizado", ToastKind::Success);
                                log_api_call(
                                    &format!("PATCH /api/v1/printers/{printer_id}/status"),
                                    200,
                                    &format!("Estado cambiado a '{new_status}'"),
                                );
                                spawn_local(async move {
                                    let _ = send_printer_status(printer_id, &new_status).await;
                                });
                            }
                            on_delete=move |printer_id| {
                                printers.update(|list| {
                                    list.retain(|p| p.id != printer_id);
                                });
                                jobs.update(|list| {
                                    list.retain(|j| j.printer_id != printer_id);
                                });
                                selected_printer_for_status.set(None);
                                show_toast("Impresora eliminada", ToastKind::Success);
                                log_api_call(
                                    &format!("DELETE /api/v1/printers/{printer_id}"),
                                    200,
                                    "Impresora eliminada del cronograma.",
                                );
                                spawn_local(async move {
                                    let _ = send_delete_printer(printer_id).await;
                                });
                            }
                        />
                    }
                })
            }}

            // Modal de Registrar Nueva Impresora
            {move || {
                if show_new_printer_modal.get() {
                    view! {
                        <NewPrinterModal
                            on_close=move || show_new_printer_modal.set(false)
                            on_create=move |name, cap| {
                                let new_id = (printers.get().len() + 1) as i64;
                                let cap_str = cap.map(|c| format!("{c} mm³")).unwrap_or_else(|| "220x220x250 mm".to_string());
                                printers.update(|list| {
                                    list.push(Printer {
                                        id: new_id,
                                        name: name.clone(),
                                        status: "available".to_string(),
                                        max_capacity: cap_str,
                                    });
                                });
                                show_new_printer_modal.set(false);
                                show_toast(&format!("Impresora '{name}' agregada con éxito"), ToastKind::Success);
                                log_api_call(
                                    "POST /api/v1/printers",
                                    201,
                                    &format!("Impresora '{name}' creada."),
                                );
                                spawn_local(async move {
                                    let _ = send_create_printer(&name, cap).await;
                                });
                            }
                        />
                    }
                        .into_any()
                } else {
                    view! { <span></span> }.into_any()
                }
            }}

            // Modal de Asignar Trabajo
            {move || {
                if show_new_job_modal.get() {
                    view! {
                        <NewJobModal
                            printers=printers.get()
                            on_close=move || show_new_job_modal.set(false)
                            on_submit_job=move |form_data: NewJobFormData| {
                                let parts: Vec<&str> = form_data.start_time.split(':').collect();
                                let h = parts.first().and_then(|v| v.parse::<f64>().ok()).unwrap_or(12.0);
                                let m = parts.get(1).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
                                let start_hour = h + (m / 60.0);

                                let color_bg = assign_job_color(&form_data.priority);

                                let new_job = ScheduledJob {
                                    id: js_sys::Date::now() as i64,
                                    code: form_data.code.clone(),
                                    title: form_data.title.clone(),
                                    printer_id: form_data.printer_id,
                                    start_hour,
                                    duration: form_data.duration,
                                    requester: form_data.requester.clone(),
                                    email: form_data.email.clone(),
                                    priority: form_data.priority.clone(),
                                    gcode_name: format!("{}.gcode", form_data.title.to_lowercase().replace(' ', "_")),
                                    desc: "Trabajo asignado mediante la agenda interactiva del laboratorio.".to_string(),
                                    color_bg,
                                };

                                printers.update(|list| {
                                    if let Some(p) = list.iter_mut().find(|p| p.id == form_data.printer_id) {
                                        p.status = "busy".to_string();
                                    }
                                });

                                jobs.update(|list| list.push(new_job));
                                show_new_job_modal.set(false);
                                show_toast(&format!("Trabajo {} programado", form_data.code), ToastKind::Success);
                                log_api_call(
                                    "POST /api/v1/print-requests",
                                    201,
                                    &format!("Trabajo {} encolado y agendado.", form_data.code),
                                );
                            }
                        />
                    }
                        .into_any()
                } else {
                    view! { <span></span> }.into_any()
                }
            }}

            // Contenedor de Notificaciones Toast
            <ToastContainer toasts=toasts.into() />
        </div>
    }
}