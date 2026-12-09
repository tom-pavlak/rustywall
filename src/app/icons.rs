use leptos::prelude::*;

pub enum Icon {
    Sun,
    Utensils,
    Reset,
    Calendar,
    Appearance,
    Timer,
    Sidebar,
    Text,
    Chevron,
    Back,
    Plus,
    Pencil,
    Trash,
    Display,
    Home,
    Agenda,
    Star,
    Chores,
}

pub fn icon(icon: Icon) -> impl IntoView {
    let (fill, stroke) = if matches!(icon, Icon::Star) {
        ("#f4bc48", "#91560c")
    } else {
        ("none", "currentColor")
    };
    let (shape, detail) = match icon {
        Icon::Sun => (
            "M12 2v2m0 16v2M2 12h2m16 0h2M5 5l1.5 1.5m11 11L19 19M5 19l1.5-1.5m11-11L19 5",
            Some(view! { <circle cx="12" cy="12" r="4"/> }),
        ),
        Icon::Utensils => (
            "M4 3v6a3 3 0 0 0 6 0V3M7 3v18M20 21V3c-3 1-5 4-5 8v3h5",
            None,
        ),
        Icon::Reset => ("M3 5v5h5M3.6 9A8 8 0 1 1 4 16", None),
        Icon::Calendar => (
            "M7 3v4m10-4v4M4 10h16M6 5h12a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2m2 9h.01m4 0h.01m4 0h.01M8 17h.01m4 0h.01",
            None,
        ),
        Icon::Appearance => (
            "M12 3a9 9 0 0 0 0 18h1.2a1.8 1.8 0 0 0 1.5-2.8l-.5-.8a1.5 1.5 0 0 1 1.2-2.4H18a3 3 0 0 0 3-3 9 9 0 0 0-9-9M7.7 9h.01M12 7h.01m4.3 2h.01M7 13.5h.01",
            None,
        ),
        Icon::Timer => (
            "M9 3h6m-3 8v4m0-8a7.5 7.5 0 1 1 0 15 7.5 7.5 0 0 1 0-15",
            None,
        ),
        Icon::Sidebar => (
            "M5 5h14a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2m10 0v14",
            None,
        ),
        Icon::Text => ("M4 7h16M4 12h12m-12 5h8", None),
        Icon::Home => ("M3 11 12 4l9 7m-2-1v10h-5v-6h-4v6H5V10", None),
        Icon::Display => (
            "M4 4h16a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2m5 14v3h6v-3",
            None,
        ),
        Icon::Star => (
            "m12 3 2.7 5.6 6.2.9-4.5 4.4 1.1 6.2L12 17.2l-5.5 2.9 1.1-6.2L3.1 9.5l6.2-.9z",
            None,
        ),
        Icon::Chores => (
            "m3 6 2 2 3-4m-5 8 2 2 3-4m-5 8 2 2 3-4m3-10h10m-10 6h10m-10 6h10",
            None,
        ),
        Icon::Agenda => ("M3 4h7v6H3zm11 0h7v6h-7zM3 14h7v6H3zm11 0h7v6h-7z", None),
        Icon::Back => ("M19 12H5m7-7-7 7 7 7", None),
        Icon::Plus => ("M12 5v14M5 12h14", None),
        Icon::Pencil => ("m4 16-1 5 5-1L21 7l-4-4zM14 6l4 4", None),
        Icon::Trash => ("M4 7h16m-11 0V4h6v3M6 7l1 13h10l1-13M10 10v7m4-7v7", None),
        Icon::Chevron => ("m6 9 6 6 6-6", None),
    };
    view! {
        <svg class="line-icon" viewBox="0 0 24 24" fill=fill stroke=stroke
            stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"
            aria-hidden="true" focusable="false">
            {detail}
            <path d=shape/>
        </svg>
    }
}
