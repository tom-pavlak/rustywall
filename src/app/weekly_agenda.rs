use chrono::{Days, NaiveDate};
use leptos::prelude::*;

use crate::{
    calendar::{DAYS_PER_WEEK, Day, Event, Week},
    display_names::Mappings,
};

use super::{
    event_color_style,
    meals::{SchoolMenu, agenda_meals},
    sidebar,
};

pub(super) fn view(
    weeks: &[Week],
    anchor: NaiveDate,
    today: NaiveDate,
    schools: &[SchoolMenu<'_>],
    names: &Mappings,
) -> impl IntoView + use<> {
    let mut days = weeks.iter().flatten().skip_while(|day| day.date < anchor);
    let daily = days
        .by_ref()
        .take(DAYS_PER_WEEK)
        .map(|day| daily_card(day, today, schools, names, None))
        .collect_view();
    let preview_days: Vec<_> = days.take(DAYS_PER_WEEK).collect();
    let preview = next_week(&preview_days, anchor + Days::new(DAYS_PER_WEEK as u64));
    view! {
        <section class="weekly-agenda" aria-label="Weekly agenda" tabindex="-1">
            {daily}
            {preview}
        </section>
    }
}

pub(super) fn daily_card(
    day: &Day,
    today: NaiveDate,
    schools: &[SchoolMenu<'_>],
    names: &Mappings,
    title: Option<&'static str>,
) -> impl IntoView + use<> {
    let date = day.date;
    let weekday = date.format("%A").to_string();
    let weekday_label = weekday.clone();
    let current = date == today;
    let heading = if let Some(title) = title {
        view! {
            <div class="tablet-day-heading">
                <h2>{title}</h2>
                <time datetime=date.to_string() aria-current=current.then_some("date")>
                    {date.format("%A · %b %-d").to_string()}
                </time>
            </div>
        }
        .into_any()
    } else {
        view! {
            <div class="weekly-agenda-date-label">
                <h2 aria-label=weekday_label>
                    <span class="weekly-agenda-weekday">{weekday}</span>
                    <span class="weekly-agenda-weekday-short">{date.format("%a").to_string()}</span>
                </h2>
                <span aria-hidden="true">"·"</span>
                <time datetime=date.to_string() aria-current=current.then_some("date")>
                    {date.format("%b %-d").to_string()}
                </time>
            </div>
            {current.then(|| view! { <span class="weekly-agenda-today-label">"Today"</span> })}
        }
        .into_any()
    };
    let events = (!day.events.is_empty()).then(|| {
        view! {
            <ol class="weekly-agenda-events" role="list">
                {day.events.iter().map(daily_event).collect_view()}
            </ol>
        }
    });
    card(
        heading,
        events,
        agenda_meals(schools, date, names),
        current,
        false,
    )
}

fn next_week(days: &[&Day], first: NaiveDate) -> impl IntoView + use<> {
    let last = first + Days::new((DAYS_PER_WEEK - 1) as u64);
    let range = format!("{}–{}", first.format("%b %-d"), last.format("%b %-d"));
    let groups: Vec<_> = days
        .iter()
        .filter_map(|day| {
            let date = day.date;
            let rows: Vec<_> = day.events.iter()
                .filter(|event| event.span.is_none_or(|span| date == span.first.max(first)))
                .map(|event| sidebar::event_row(event, false))
                .collect();
            (!rows.is_empty()).then(|| view! {
                <section class="agenda-date" data-agenda-date>
                    <h3><time datetime=date.to_string()>{date.format("%a · %b %-d").to_string()}</time></h3>
                    <ul class="agenda-events">{rows}</ul>
                </section>
            })
        })
        .collect();
    let events = (!groups.is_empty()).then(|| {
        view! {
            <div class="weekly-agenda-events agenda-dates">{groups}</div>
        }
    });
    card(
        view! { <h2>"Next week"</h2><span>{range}</span> },
        events,
        None::<AnyView>,
        false,
        true,
    )
}

fn card(
    heading: impl IntoView,
    events: Option<impl IntoView>,
    meals: Option<impl IntoView>,
    today: bool,
    preview: bool,
) -> impl IntoView {
    let has_meals = meals.is_some();
    view! {
        <section class="weekly-agenda-card" class:weekly-agenda-today=today class:weekly-agenda-preview=preview
            class:weekly-agenda-with-meals=has_meals>
            <header class="weekly-agenda-heading">{heading}</header>
            <div class="weekly-agenda-body">
                {if let Some(events) = events {
                    view! {
                        {events}
                        <p class="weekly-agenda-more" hidden></p>
                    }.into_any()
                } else {
                    view! { <p class="weekly-agenda-empty">"No events"</p> }.into_any()
                }}
            </div>
            {meals}
        </section>
    }
}

fn daily_event(event: &Event) -> impl IntoView + use<> {
    let class = format!("weekly-agenda-event {}", event.category.class());
    view! {
        <li class=class style=event_color_style(event.color.as_ref())>
            <span>{event.name().to_owned()}</span>
            {event.start.map(|time| view! {
                <time class="weekly-agenda-when" datetime=time.format("%H:%M").to_string()>
                    {time.format("%-I:%M %p").to_string()}
                </time>
            })}
        </li>
    }
}
