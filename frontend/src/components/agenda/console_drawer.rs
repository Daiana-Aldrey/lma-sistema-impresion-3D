#![allow(dead_code)]

use leptos::prelude::*;

use super::types::ApiLogEntry;

#[component]
pub fn ApiConsoleDrawer<FToggle>(
    logs: Signal<Vec<ApiLogEntry>>,
    is_open: Signal<bool>,
    on_toggle: FToggle,
) -> impl IntoView
where
    FToggle: Fn() + 'static + Copy,
{
    view! {
        <div
            class=move || {
                format!(
                    "fixed bottom-4 right-4 bg-slate-900 text-slate-200 w-96 max-w-[calc(100vw-2rem)] rounded-xl shadow-2xl border border-slate-800 z-40 overflow-hidden transition-all duration-200 {}",
                    if is_open.get() { "block" } else { "hidden" },
                )
            }
        >
            <div class="bg-slate-950 px-4 py-2.5 flex items-center justify-between border-b border-slate-800">
                <span class="text-xs font-bold text-emerald-400 flex items-center gap-1.5">
                    <i class="fa-solid fa-terminal"></i>
                    "Log de Solicitudes HTTP (127.0.0.1:8080)"
                </span>
                <button
                    on:click=move |_| on_toggle()
                    class="text-slate-400 hover:text-white text-xs p-1"
                >
                    <i class="fa-solid fa-chevron-down"></i>
                </button>
            </div>

            <div class="p-3 font-mono text-[11px] h-48 overflow-y-auto space-y-1.5">
                <p class="text-slate-500">"[INFO] Escuchando peticiones HTTP del servidor Rust LMA..."</p>
                {move || {
                    logs.get()
                        .iter()
                        .rev()
                        .map(|entry| {
                            let color = if entry.status >= 200 && entry.status < 300 {
                                "text-emerald-400"
                            } else {
                                "text-amber-400"
                            };
                            view! {
                                <div class="border-b border-slate-800 pb-1">
                                    <span class="text-slate-500">{format!("[{}] ", entry.time)}</span>
                                    <span class=format!("{color} font-bold")>{entry.endpoint.clone()}</span>
                                    <span class="text-slate-300">{format!(" -> HTTP {}", entry.status)}</span>
                                    <p class="text-slate-400 text-[10px] pl-2">{entry.message.clone()}</p>
                                </div>
                            }
                        })
                        .collect_view()
                }}
            </div>
        </div>
    }
}
