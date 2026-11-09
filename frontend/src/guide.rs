//! Página de guía que explica cada parámetro de impresión del formulario de solicitud.

use leptos::prelude::*;

use crate::FORM_HASH;

/// Una tarjeta de la guía: ícono, título, explicación corta y opciones (chips).
struct Param {
    icon: &'static str,
    title: &'static str,
    text: &'static str,
    options: &'static [&'static str],
}

const PARAMS: &[Param] = &[
    Param {
        icon: "🧵",
        title: "Material",
        text: "El plástico con el que se imprime la pieza.",
        options: &["PLA · fácil", "PETG · resistente", "ABS · técnico", "TPU · flexible"],
    },
    Param {
        icon: "📏",
        title: "Altura de capa",
        text: "El grosor de cada capa. Más fina = más detalle, pero más lento.",
        options: &["0.1 mm · detalle", "0.2 mm · equilibrio", "0.3 mm · rápido"],
    },
    Param {
        icon: "🔲",
        title: "Relleno",
        text: "Qué tan maciza es por dentro. Con 15–20% alcanza para casi todo.",
        options: &["0% · hueca", "100% · maciza"],
    },
    Param {
        icon: "🧩",
        title: "Patrón de relleno",
        text: "La forma de ese relleno interno.",
        options: &["rectilíneo", "giroide", "panal", "concéntrico"],
    },
    Param {
        icon: "🏗️",
        title: "Soportes",
        text: "Apoyos para las partes que quedan al aire. Se retiran al terminar.",
        options: &[],
    },
    Param {
        icon: "🧭",
        title: "Orientación",
        text: "Cómo se apoya al imprimir. Cambia la resistencia y el acabado.",
        options: &[],
    },
    Param {
        icon: "✨",
        title: "Calidad",
        text: "El balance entre detalle y velocidad.",
        options: &["borrador", "normal", "alta"],
    },
];

#[component]
pub fn GuidePage() -> impl IntoView {
    view! {
        <main>
            <a class="back" href=FORM_HASH>"← Volver a la solicitud"</a>
            <section class="intro">
                <h1>"Guía de parámetros"</h1>
                <p>
                    "¿No conocés alguno? Dejalo en blanco y marcá "
                    <strong>"\"No conozco los parámetros no completados\""</strong>
                    ": el laboratorio los define por vos."
                </p>
            </section>

            <div class="guide-grid">
                {PARAMS.iter().map(|param| view! {
                    <article class="guide-card">
                        <span class="guide-icon" aria-hidden="true">{param.icon}</span>
                        <h2>{param.title}</h2>
                        <p>{param.text}</p>
                        {(!param.options.is_empty()).then(|| view! {
                            <div class="chips">
                                {param.options.iter().map(|option| view! {
                                    <span class="chip">{*option}</span>
                                }).collect_view()}
                            </div>
                        })}
                    </article>
                }).collect_view()}
            </div>
        </main>
    }
}
