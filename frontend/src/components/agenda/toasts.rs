//! Sistema de notificaciones flotantes.

use leptos::prelude::*;

use super::types::{ToastKind, ToastNotification};

#[component]
pub fn ToastContainer(toasts: Signal<Vec<ToastNotification>>) -> impl IntoView {
    view! {
        <div class="fixed top-20 right-5 z-50 space-y-2 pointer-events-none">
            {move || {
                toasts
                    .get()
                    .into_iter()
                    .map(|toast| {
                        let bg_color = match toast.kind {
                            ToastKind::Success => "bg-emerald-600",
                            ToastKind::Error => "bg-rose-600",
                            ToastKind::Info => "bg-slate-800",
                        };
                        let icon = match toast.kind {
                            ToastKind::Success => "fa-circle-check",
                            ToastKind::Error => "fa-circle-exclamation",
                            ToastKind::Info => "fa-circle-info",
                        };
                        view! {
                            <div class=format!(
                                "{} text-white text-xs font-semibold px-4 py-2.5 rounded-xl shadow-lg border border-white/10 flex items-center gap-2 toast-anim pointer-events-auto",
                                bg_color,
                            )>
                                <i class=format!("fa-solid {}", icon)></i>
                                <span>{toast.message}</span>
                            </div>
                        }
                    })
                    .collect_view()
            }}
        </div>
    }
}
