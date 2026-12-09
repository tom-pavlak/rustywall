use leptos::prelude::*;

use super::icons::{Icon, icon};

pub(crate) fn page() -> impl IntoView {
    view! {
        <!DOCTYPE html>
        <html lang="en">
            <head>
                <meta charset="utf-8"/>
                <meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover, interactive-widget=resizes-content"/>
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
                    <div class="remote-content">
                        <div class="remote-display-controls" data-display-controls>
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
                        </div>
                        {chores_screen(true, true)}
                        {rewards_screen(true, true)}
                        {star_template()}
                        <section class="remote-household settings" data-household-screen hidden>
                            <div class="remote-chores-heading">
                                <h1 data-household-title tabindex="-1">"Manage household"</h1>
                                <button class="settings-button" type="button" data-manage-done>"Done"</button>
                            </div>
                            <p class="settings-detail" data-household-status role="status"></p>
                            <form class="settings-form" method="post" action="/remote/household/unlock" data-parent-pin hidden>
                                <label class="settings-field"><span>"Parent PIN"</span>
                                    <input type="password" name="pin" inputmode="numeric" autocomplete="off" pattern="[0-9]{4,8}" maxlength="8" required/>
                                </label>
                                <div><button type="submit">"Unlock"</button></div>
                            </form>
                            <p class="remote-household-error" data-household-error role="alert" hidden></p>
                            <button type="button" data-household-reload hidden>"Reload editors"</button>
                            <div data-household-editors hidden></div>
                            {super::rewards::manage_stars_dialog()}
                        </section>
                        <p class="remote-feedback" data-feedback role="alert" hidden></p>
                        <noscript><p class="remote-feedback">"Enable JavaScript to control the display."</p></noscript>
                        <footer class="app-version">{concat!("RustyWall v", env!("CARGO_PKG_VERSION"))}</footer>
                    </div>
                    <nav class="remote-destinations" data-destinations aria-label="Remote" hidden>
                        <button type="button" data-destination="display" aria-current="page">{icon(Icon::Display)}"Display"</button>
                        <button type="button" data-destination="chores">{icon(Icon::Chores)}"Chores"</button>
                        <button type="button" data-destination="rewards" hidden>{icon(Icon::Star)}"Rewards"</button>
                    </nav>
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

pub(super) fn chores_screen(manage: bool, hidden: bool) -> impl IntoView {
    view! {
        <section class="remote-chores" data-chores-screen hidden=hidden>
            {screen_heading("Chores", manage)}
            {manage.then(members)}
            <p class="remote-chore-loading" data-chore-loading role="status">"Loading chores…"</p>
            <section class="remote-chore-card" data-mine-card hidden>
                <div class="remote-chore-card-heading">
                    {chore_card_title("My chores", manage)}
                    <p data-progress-label aria-live="polite"></p>
                </div>
                <div class="remote-chore-list-card" data-my-chores></div>
            </section>
            <section class="remote-chore-card" data-available-card hidden>
                {chore_card_title("Available chores", manage)}
                <div class="remote-chore-list-card" data-available-chores></div>
            </section>
        </section>
    }
}

pub(super) fn rewards_screen(manage: bool, hidden: bool) -> impl IntoView {
    view! {
        <section class="remote-chores remote-rewards" data-rewards-screen hidden=hidden>
            {screen_heading("Rewards", manage)}
            <p class="remote-feedback" data-rewards-feedback role="status" hidden></p>
            <div class="remote-rewards-content" data-rewards-content></div>
            <dialog class="remote-redeem-dialog" data-redeem-dialog aria-labelledby="redeem-title" aria-describedby="redeem-details">
                <h2 id="redeem-title"></h2>
                <p id="redeem-details"></p>
                <p class="remote-feedback" data-redeem-error role="alert" hidden></p>
                <div class="remote-reward-actions">
                    <button type="button" class="remote-chore-action" data-redeem-cancel>"Cancel"</button>
                    <button type="button" class="remote-chore-action" data-redeem-confirm>"Redeem"</button>
                </div>
            </dialog>
        </section>
    }
}

fn screen_heading(title: &'static str, manage: bool) -> impl IntoView {
    if manage {
        view! {
            <div class="remote-chores-heading" data-members-after>
                <h1>{title}</h1>
                <button class="remote-manage" type="button" data-manage disabled>"Manage"</button>
            </div>
        }
        .into_any()
    } else {
        view! { <h2 class="tablet-household-panel-title">{title}</h2> }.into_any()
    }
}

fn chore_card_title(title: &'static str, manage: bool) -> impl IntoView {
    if manage {
        view! { <h2>{title}</h2> }.into_any()
    } else {
        view! { <h3>{title}</h3> }.into_any()
    }
}

pub(super) fn members() -> impl IntoView {
    view! { <div class="remote-members" data-members role="group" aria-label="Household member"></div> }
}

pub(super) fn star_template() -> impl IntoView {
    view! { <template data-star-icon>{icon(Icon::Star)}</template> }
}
