//! Componente un trabajo de impresión en la agenda.

use leptos::prelude::*;

use super::types::ScheduledJob;

const START_HOUR: f64 = 8.0;
const SLOT_HEIGHT: f64 = 80.0; // 80px por hora (40px cada 30 minutos)

#[component]
pub fn JobCard<FSelect, FDragStart>(
    job: ScheduledJob,
    on_select: FSelect,
    on_drag_start: FDragStart,
) -> impl IntoView
where
    FSelect: Fn(ScheduledJob) + 'static + Copy,
    FDragStart: Fn(i64) + 'static + Copy,
{
    let top_px = (job.start_hour - START_HOUR) * SLOT_HEIGHT + 2.0;
    let height_px = (job.duration * SLOT_HEIGHT - 4.0).max(36.0);

    let start_time = job.start_time_str();
    let end_time = job.end_time_str();
    let job_id = job.id;
    let job_for_click = job.clone();
    let color_classes = job.color_bg.clone();

    // Extrae apellido o nombre corto para vista compacta
    let short_requester = job
        .requester
        .split_whitespace()
        .nth(1)
        .unwrap_or(&job.requester)
        .to_string();

    let (priority_label, priority_badge_class) = match job.priority.to_lowercase().as_str() {
        p if p.contains("urgente") || p.contains("urgent") => ("Urgente", "bg-rose-200/90 text-rose-900 border-rose-300"),
        p if p.contains("alta") || p.contains("high") || p.contains("docente") || p.contains("investiga") || p.contains("uba") => ("Alta", "bg-amber-200/90 text-amber-900 border-amber-300"),
        _ => ("Regular", "bg-emerald-200/90 text-emerald-900 border-emerald-300"),
    };

    view! {
        <div
            class=format!(
                "job-card absolute left-1 right-1 rounded-xl p-2.5 border-l-4 shadow-sm cursor-pointer z-10 flex flex-col justify-between overflow-hidden {}",
                color_classes,
            )
            style=format!("top: {top_px}px; height: {height_px}px;")
            draggable="true"
            on:dragstart=move |_| on_drag_start(job_id)
            on:click=move |_| on_select(job_for_click.clone())
        >
            <div>
                <div class="flex items-center justify-between text-[11px] font-bold opacity-90 mb-0.5">
                    <div class="flex items-center gap-1.5 min-w-0">
                        <span class="truncate">{job.code}</span>
                        <span class=format!("text-[9px] font-bold px-1.5 py-0.2 rounded border uppercase shrink-0 {}", priority_badge_class)>
                            {priority_label}
                        </span>
                    </div>
                    <span class="text-[10px] bg-white/60 px-1.5 py-0.5 rounded flex items-center gap-1 shrink-0">
                        <i class="fa-solid fa-clock text-[9px]"></i>
                        {format!("{}h", job.duration)}
                    </span>
                </div>
                <h4 class="font-bold text-xs truncate leading-tight text-slate-900">{job.title}</h4>
            </div>

            <div class="text-[10px] font-medium opacity-80 mt-1 flex items-center justify-between">
                <span>{format!("{} - {}", start_time, end_time)}</span>
                <span class="truncate max-w-[80px] hidden sm:inline">{short_requester}</span>
            </div>
        </div>
    }
}
