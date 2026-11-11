mod guide;
mod home;
mod request_form;
mod staff;

pub use guide::GuidePage;
pub use home::Home;
pub use request_form::RequestPage;
pub use staff::StaffPage;

use leptos::prelude::window;

pub const FORM_HASH: &str = "#solicitar";
pub const STAFF_HASH: &str = "#laboratorio";
pub const GUIDE_HASH: &str = "#guia";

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
