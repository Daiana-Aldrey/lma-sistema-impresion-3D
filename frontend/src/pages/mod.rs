mod guide;
mod home;
mod request_form;
mod staff;

pub use guide::GuidePage;
pub use home::Home;
pub use request_form::RequestPage;
pub use staff::StaffPage;

use leptos::prelude::*;

pub const FORM_HASH: &str = "#solicitar";
pub const STAFF_HASH: &str = "#laboratorio";
pub const GUIDE_HASH: &str = "#guia";

/// Enlace estándar para volver a la portada.
#[component]
pub fn BackLink() -> impl IntoView {
    view! {
        <a class="back" href="#">
            <svg
                width="16"
                height="16"
                viewBox="0 0 24 24"
                fill="none"
                stroke="currentColor"
                stroke-width="2.2"
                stroke-linecap="round"
                stroke-linejoin="round"
                aria-hidden="true"
            >
                <path d="M19 12H5"></path>
                <path d="m12 19-7-7 7-7"></path>
            </svg>
            "Volver"
        </a>
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Page {
    Home,
    Form,
    Staff,
    Guide,
}

pub fn current_page() -> Page {
    let hash = window().location().hash().unwrap_or_default();
    match hash.as_str() {
        FORM_HASH => Page::Form,
        STAFF_HASH => Page::Staff,
        GUIDE_HASH => Page::Guide,
        _ => Page::Home,
    }
}
