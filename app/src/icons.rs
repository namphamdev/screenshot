//! The app's icons, drawn for this project on a 24-point grid with a 1.8-point stroke.

use rune::Icon;

macro_rules! icons {
    ($($name:ident = $body:expr;)*) => {
        $(#[allow(dead_code)]
        pub static $name: Icon = Icon {
            name: stringify!($name),
            view: 24.0,
            body: concat!(r#"<g fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">"#, $body, "</g>"),
        };)*
    };
}

icons! {
    AREA = r#"<path d="M4 8V5a1 1 0 0 1 1-1h3M16 4h3a1 1 0 0 1 1 1v3M20 16v3a1 1 0 0 1-1 1h-3M8 20H5a1 1 0 0 1-1-1v-3"/><path d="M12 9v6M9 12h6"/>"#;
    WINDOW = r#"<rect x="3" y="5" width="18" height="14" rx="2"/><path d="M3 9h18"/><circle cx="6" cy="7" r=".4"/><circle cx="8.5" cy="7" r=".4"/>"#;
    DISPLAY = r#"<rect x="3" y="4" width="18" height="12" rx="2"/><path d="M8 20h8M12 16v4"/>"#;
    RECORD = r#"<circle cx="12" cy="12" r="8"/><circle cx="12" cy="12" r="3.5" fill="currentColor"/>"#;
    GIF = r#"<rect x="3" y="6" width="18" height="12" rx="2"/><path d="M10 10H8.5a1.5 1.5 0 0 0-1.5 1.5v1A1.5 1.5 0 0 0 8.5 14H10v-2H9M12.5 10v4M15 14v-4h2.5M15 12h2"/>"#;
    TEXT_SCAN = r#"<path d="M4 8V5a1 1 0 0 1 1-1h3M16 4h3a1 1 0 0 1 1 1v3M20 16v3a1 1 0 0 1-1 1h-3M8 20H5a1 1 0 0 1-1-1v-3"/><path d="M9 9h6M12 9v6"/>"#;
    PIN = r#"<path d="M9 4h6l-1 5 3 3v2H7v-2l3-3z"/><path d="M12 14v6"/>"#;
    SCROLL = r#"<rect x="6" y="3" width="12" height="18" rx="2"/><path d="M12 8v8M9.5 13.5 12 16l2.5-2.5M9.5 10.5 12 8l2.5 2.5"/>"#;
    TIMER = r#"<circle cx="12" cy="13" r="7"/><path d="M12 9v4l2.5 2M10 3h4"/>"#;
    COPY = r#"<rect x="8" y="8" width="12" height="12" rx="2"/><path d="M16 8V6a2 2 0 0 0-2-2H6a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2h2"/>"#;
    SAVE = r#"<path d="M12 4v11M7.5 10.5 12 15l4.5-4.5"/><path d="M5 19h14"/>"#;
    EDIT = r#"<path d="M15 5l4 4L9 19H5v-4z"/><path d="M13 7l4 4"/>"#;
    CLOSE = r#"<path d="M6 6l12 12M18 6 6 18"/>"#;
    TRASH = r#"<path d="M5 7h14M10 7V5h4v2M7 7l1 12h8l1-12"/>"#;
    FOLDER = r#"<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>"#;
    SELECT = r#"<path d="M6 4l12 7-5.5 1.5L10 18z"/>"#;
    ARROW = r#"<path d="M5 19 19 5M10 5h9v9"/>"#;
    LINE = r#"<path d="M5 19 19 5"/>"#;
    RECT = r#"<rect x="4" y="6" width="16" height="12" rx="1.5"/>"#;
    ELLIPSE = r#"<ellipse cx="12" cy="12" rx="8.5" ry="6.5"/>"#;
    PEN = r#"<path d="M4 18c3-1 4-6 7-6s2 5 5 5 3-4 4-6"/>"#;
    HIGHLIGHTER = r#"<path d="M9 15l-3 5h6l1-2"/><path d="M9 15l7-11 4 3-7 11z"/>"#;
    TEXT = r#"<path d="M6 6V5h12v1M12 5v14M9.5 19h5"/>"#;
    COUNTER = r#"<circle cx="12" cy="12" r="8"/><path d="M10.5 9.5 12.5 8v8"/>"#;
    BLUR = r#"<circle cx="7" cy="7" r="1.2" fill="currentColor"/><circle cx="12" cy="7" r="1.2" fill="currentColor"/><circle cx="17" cy="7" r="1.2" fill="currentColor"/><circle cx="7" cy="12" r="1.2" fill="currentColor"/><circle cx="12" cy="12" r="1.2" fill="currentColor"/><circle cx="17" cy="12" r="1.2" fill="currentColor"/><circle cx="7" cy="17" r="1.2" fill="currentColor"/><circle cx="12" cy="17" r="1.2" fill="currentColor"/><circle cx="17" cy="17" r="1.2" fill="currentColor"/>"#;
    PIXELATE = r#"<rect x="4" y="4" width="16" height="16" rx="1.5"/><path d="M4 12h16M12 4v16"/><rect x="4" y="4" width="8" height="8" fill="currentColor" stroke="none" opacity=".45"/><rect x="12" y="12" width="8" height="8" fill="currentColor" stroke="none" opacity=".45"/>"#;
    SPOTLIGHT = r#"<circle cx="12" cy="12" r="4.5"/><path d="M12 3v2M12 19v2M3 12h2M19 12h2M5.6 5.6 7 7M17 17l1.4 1.4M5.6 18.4 7 17M17 7l1.4-1.4"/>"#;
    CROP = r#"<path d="M7 3v14h14M3 7h14v14"/>"#;
    UNDO = r#"<path d="M9 7 5 11l4 4"/><path d="M5 11h9a5 5 0 0 1 0 10h-2"/>"#;
    REDO = r#"<path d="M15 7l4 4-4 4"/><path d="M19 11h-9a5 5 0 0 0 0 10h2"/>"#;
    GEAR = r#"<circle cx="12" cy="12" r="3"/><path d="M12 3v2.5M12 18.5V21M3 12h2.5M18.5 12H21M5.6 5.6l1.8 1.8M16.6 16.6l1.8 1.8M5.6 18.4l1.8-1.8M16.6 7.4l1.8-1.8"/>"#;
    CLOCK = r#"<circle cx="12" cy="12" r="8.5"/><path d="M12 7v5l3 2"/>"#;
    CHECK = r#"<path d="M5 12.5 10 17l9-10"/>"#;
    PAUSE = r#"<path d="M9 6v12M15 6v12"/>"#;
    STOP = r#"<rect x="6.5" y="6.5" width="11" height="11" rx="2" fill="currentColor"/>"#;
    PLAY = r#"<path d="M8 5.5v13l10-6.5z" fill="currentColor"/>"#;
    EYE_OFF = r#"<path d="M3 3l18 18M10.6 6.1A9.6 9.6 0 0 1 12 6c5 0 8.5 6 8.5 6a15 15 0 0 1-2.6 3.3M6.6 7.6C4.6 9.1 3.5 12 3.5 12S7 18 12 18a8 8 0 0 0 3.6-.9"/><path d="M9.9 10a3 3 0 0 0 4.1 4.1"/>"#;
    BACKGROUND = r#"<rect x="3" y="3" width="18" height="18" rx="3"/><rect x="7" y="7" width="10" height="10" rx="1.5"/>"#;
    DRAG = r#"<path d="M12 3v18M3 12h18M9 6l3-3 3 3M9 18l3 3 3-3M6 9l-3 3 3 3M18 9l3 3-3 3"/>"#;
    CAMERA = r#"<path d="M4 8a2 2 0 0 1 2-2h2l1.5-2h5L16 6h2a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2z"/><circle cx="12" cy="12.5" r="3.5"/>"#;
    OPEN = r#"<path d="M14 4h6v6M20 4l-9 9"/><path d="M18 14v4a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4"/>"#;
    MINUS = r#"<path d="M6 12h12"/>"#;
    PLUS = r#"<path d="M12 6v12M6 12h12"/>"#;
    SCISSORS = r#"<circle cx="6.5" cy="7" r="2.5"/><circle cx="6.5" cy="17" r="2.5"/><path d="M8.7 8.3 19 16M8.7 15.7 19 8"/>"#;
    SPLIT = r#"<path d="M12 3v18"/><path d="M8 8l-4 4 4 4M16 8l4 4-4 4"/>"#;
    MARK_IN = r#"<path d="M9 4H6v16h3"/><path d="M12 12h8M16 8l4 4-4 4"/>"#;
    MARK_OUT = r#"<path d="M15 4h3v16h-3"/><path d="M12 12H4M8 8l-4 4 4 4"/>"#;
    RESTORE = r#"<path d="M4 12a8 8 0 1 0 2.3-5.6"/><path d="M4 4v4h4"/>"#;
    FILM = r#"<rect x="3" y="5" width="18" height="14" rx="2"/><path d="M7 5v14M17 5v14M3 9h4M3 15h4M17 9h4M17 15h4"/>"#;
}
