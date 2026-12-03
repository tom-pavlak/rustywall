use leptos::prelude::*;

use super::icons::{Icon, icon};

pub(crate) fn page() -> impl IntoView {
    view! {
        <!DOCTYPE html>
        <html lang="en">
            <head>
                <meta charset="utf-8"/>
                <meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover"/>
                <meta name="color-scheme" content="light dark"/>
                <title>"RustyWall Remote"</title>
                <link rel="icon" type="image/svg+xml" href="/remote/icon.svg"/>
                <link rel="apple-touch-icon" sizes="192x192" href="/remote/icon-192.png"/>
                <meta name="apple-mobile-web-app-title" content="RustyWall Remote"/>
                <link rel="manifest" href="/remote/manifest.webmanifest"/>
                <link rel="stylesheet" href="/remote/style.css"/>
                <script defer src="/remote/app.js"></script>
            </head>
            <body>
                <main class="remote">
                    <header class="remote-header">
                        <div class="remote-brand">
                            <img src="/remote/icon.svg" width="28" height="28" alt=""/>
                            <span>"RustyWall"</span>
                        </div>
                        <p class="remote-status" data-status role="status">"Connecting"</p>
                    </header>
                    <section class="remote-display">
                        <div class="remote-display-icon">{icon(Icon::Display)}</div>
                        <h1>"Wall display"</h1>
                        <p data-display-description></p>
                    </section>
                    <section class="remote-modes" aria-labelledby="mode-label">
                        <h2 id="mode-label">"Display mode"</h2>
                        <div class="remote-mode-buttons">
                            {mode_button("calendar", "Calendar", Icon::Calendar)}
                            {mode_button("agenda", "Agenda", Icon::Agenda)}
                        </div>
                    </section>
                    <section class="remote-period" aria-label="Date navigation">
                        <div class="remote-period-row">
                            <button type="button" class="remote-arrow remote-previous" data-command="previous"
                                aria-label="Previous week" disabled>
                                {icon(Icon::Chevron)}
                            </button>
                            <div class="remote-range" aria-live="polite" aria-atomic="true">
                                <p data-range>"—"</p>
                                <p data-period></p>
                            </div>
                            <button type="button" class="remote-arrow remote-next" data-command="next"
                                aria-label="Next week" disabled>
                                {icon(Icon::Chevron)}
                            </button>
                        </div>
                        <button type="button" class="remote-today" data-command="today" disabled>
                            "Return to today"
                        </button>
                    </section>
                    <p class="remote-feedback" data-feedback role="alert" hidden></p>
                    <noscript><p class="remote-feedback">"Enable JavaScript to control the display."</p></noscript>
                    <footer class="app-version">{concat!("RustyWall v", env!("CARGO_PKG_VERSION"))}</footer>
                </main>
            </body>
        </html>
    }
}

fn mode_button(command: &'static str, name: &'static str, symbol: Icon) -> impl IntoView {
    view! {
        <button type="button" class="remote-mode" data-command=command aria-pressed="false" disabled>
            {icon(symbol)}
            <span>{name}</span>
            <small aria-hidden="true">"✓ Active"</small>
        </button>
    }
}
