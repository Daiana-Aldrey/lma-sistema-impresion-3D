//! Opciones de los parámetros de impresión, compartidas por el formulario del solicitante
//! y el editor del laboratorio.

use leptos::prelude::*;

/// Valores de las listas de parámetros (valor que espera el backend, texto a mostrar).
/// Son los mismos que acepta print_request.rs.
pub const MATERIAL_OPTIONS: &[(&str, &str)] = &[
    ("PLA", "PLA"),
    ("PETG", "PETG"),
    ("ABS", "ABS"),
    ("TPU", "TPU"),
];
pub const QUALITY_OPTIONS: &[(&str, &str)] = &[
    ("borrador", "Borrador"),
    ("normal", "Normal"),
    ("alta", "Alta"),
];
pub const PATTERN_OPTIONS: &[(&str, &str)] = &[
    ("rectilíneo", "Rectilíneo"),
    ("giroide", "Giroide"),
    ("panal", "Panal"),
    ("concéntrico", "Concéntrico"),
];
pub const SUPPORT_OPTIONS: &[(&str, &str)] = &[("si", "Sí"), ("no", "No")];

#[component]
pub fn ChoiceOptions(
    options: &'static [(&'static str, &'static str)],
    value: RwSignal<String>,
) -> impl IntoView {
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
