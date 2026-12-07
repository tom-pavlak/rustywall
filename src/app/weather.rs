use chrono::{DateTime, Local, Utc};
use leptos::prelude::*;

use crate::{
    settings::{TemperatureUnit, WeatherProvider},
    weather::{Forecast, Sky, Snapshot},
};

use super::icons::{Icon, icon as line_icon};

pub(super) fn panel(
    snapshot: &Snapshot,
    now: DateTime<Local>,
    unit: TemperatureUnit,
) -> Option<impl IntoView + use<>> {
    weather_panel(snapshot, now, unit, false)
}

pub(super) fn compact_panel(
    snapshot: &Snapshot,
    now: DateTime<Local>,
    unit: TemperatureUnit,
) -> Option<impl IntoView + use<>> {
    weather_panel(snapshot, now, unit, true)
}

fn weather_panel(
    snapshot: &Snapshot,
    now: DateTime<Local>,
    unit: TemperatureUnit,
    compact: bool,
) -> Option<impl IntoView + use<>> {
    let fixture;
    let (forecast, note) = match snapshot {
        Snapshot::Unavailable | Snapshot::Loading | Snapshot::Failed(_) => return None,
        Snapshot::Fixture => {
            fixture = Forecast::fixture(now);
            (&fixture, Some("Sample weather"))
        }
        Snapshot::Ready { forecast, stale } => {
            (forecast.as_ref(), stale.then_some("Cached weather"))
        }
    };
    let credit = (forecast.provider == WeatherProvider::OpenMeteo).then_some("Open-Meteo");
    let now = now.with_timezone(&Utc);
    let current = forecast.current(now);
    let detail = note.map(str::to_owned).or_else(|| {
        let reading = current.as_ref().filter(|_| !compact)?;
        reading
            .feels_like
            .map(|temperature| format!("Feels like {}°", unit.value(temperature)))
            .or_else(|| reading.estimated.then(|| "Forecast estimate".to_owned()))
    });
    let today = forecast.today(now);
    let today_range = forecast
        .days
        .iter()
        .find(|day| day.date == today)
        .map(|day| {
            format!(
                "Today: {}° / {}°",
                unit.value(day.low),
                unit.value(day.high)
            )
        });
    let days: Vec<_> = forecast
        .days
        .iter()
        .filter(|day| day.date > today)
        .take(if compact { 0 } else { 5 })
        .collect();
    if current.is_none() && today_range.is_none() && days.is_empty() {
        return None;
    }

    let current_icon = compact
        .then(|| current.as_ref()?.condition.map(Sky::from_summary))
        .flatten();

    Some(view! {
        <section class="weather" aria-label="Weather">
            {(current.is_some() || detail.is_some() || today_range.is_some() || credit.is_some()).then(|| view! {
                <div class="weather-current">
                    {current_icon.and_then(icon)}
                    {current.as_ref().map(|reading| view! {
                        <strong class="weather-reading">{format!("{}°{}", unit.value(reading.temperature), match unit {
                            TemperatureUnit::Fahrenheit => "F",
                            TemperatureUnit::Celsius => "C",
                        })}</strong>
                    })}
                    <div class="weather-current-detail">
                        {current.as_ref().map(|reading| {
                            let summary = reading.condition.unwrap_or("Conditions unavailable");
                            let summary = summary.to_owned();
                            let title = summary.clone();
                            view! {
                                <span class="weather-summary" title=title>{summary}</span>
                            }
                        })}
                        {detail.map(|detail| view! { <small class="weather-note">{detail}</small> })}
                        {today_range.map(|range| view! { <small class="weather-note">{range}</small> })}
                        {credit.map(|credit| view! { <small class="weather-note">{credit}</small> })}
                    </div>
                </div>
            })}
            {(!days.is_empty()).then(|| view! {
                <ul class="weather-days" aria-label="Daily forecast">
                    {days.into_iter().map(|day| {
                        let low = unit.value(day.low);
                        let high = unit.value(day.high);
                        let label = format!("{}, {}, low {low} and high {high} degrees {}", day.date.format("%A"), day.summary, unit.name());
                        view! {
                            <li class="weather-period" title=label.clone() aria-label=label>
                                <time datetime=day.date.to_string()>{day.date.format("%a").to_string()}</time>
                                <span class="weather-range">
                                    <span>{format!("{low}°")}</span>
                                    <span aria-hidden="true">"/"</span>
                                    <strong>{format!("{high}°")}</strong>
                                </span>
                                {icon(day.sky)}
                            </li>
                        }
                    }).collect_view()}
                </ul>
            })}
        </section>
    })
}

fn icon(sky: Sky) -> Option<impl IntoView> {
    let symbol = match sky {
        Sky::Sun => {
            return Some(
                view! {
                    <span class="weather-icon" aria-hidden="true">{line_icon(Icon::Sun)}</span>
                }
                .into_any(),
            );
        }
        Sky::PartlyCloudy => "⛅︎",
        Sky::Cloudy => "☁︎",
        Sky::Rain => "☂︎",
        Sky::Snow => "❄︎",
        Sky::Thunder => "⚡︎",
        Sky::Fog => "≋",
        Sky::Wind => "〰︎",
        Sky::Unknown => return None,
    };
    Some(view! { <span class="weather-icon" aria-hidden="true">{symbol}</span> }.into_any())
}
