use chrono::NaiveDate;
use leptos::prelude::*;

use crate::{
    display_names::Mappings,
    feed::Source,
    meals::{Kind, Menus, is_school_day, school_days},
};

use super::icons::{Icon, icon};

fn menu(source: Option<&Source>, date: NaiveDate, names: &Mappings) -> Option<String> {
    let source = source?;
    let events = source.data()?.events.get(&date)?;
    let mut menus = Vec::new();
    for title in events
        .iter()
        .filter(|event| !event.untitled)
        .map(|event| names.resolve(&source.id, &event.title))
    {
        if !title.trim().is_empty() && !menus.contains(&title) {
            menus.push(title);
        }
    }
    (!menus.is_empty()).then(|| menus.join(" · "))
}

pub(super) struct SchoolMenu<'a> {
    name: String,
    breakfast: Option<&'a Source>,
    lunch: Option<&'a Source>,
    label: &'static str,
}

pub(super) fn school_menus<'a>(menus: &'a Menus<'_>) -> Vec<SchoolMenu<'a>> {
    menus
        .schools
        .iter()
        .enumerate()
        .filter(|(_, school)| school.shown())
        .map(|(index, school)| SchoolMenu {
            name: school.title(index),
            breakfast: menus.source(school.breakfast.as_ref()),
            lunch: menus.source(school.lunch.as_ref()),
            label: match (&school.breakfast, &school.lunch) {
                (Some(_), None) => Kind::Breakfast.school_label(),
                (None, Some(_)) => Kind::Lunch.school_label(),
                _ => "School meals",
            },
        })
        .collect()
}

struct DayMenu {
    breakfast: Option<String>,
    lunch: Option<String>,
}

impl SchoolMenu<'_> {
    fn on(&self, date: NaiveDate, names: &Mappings) -> DayMenu {
        DayMenu {
            breakfast: menu(self.breakfast, date, names),
            lunch: menu(self.lunch, date, names),
        }
    }
}

type Week = [(NaiveDate, DayMenu); 5];

pub(super) fn footer(
    schools: &[SchoolMenu<'_>],
    start: NaiveDate,
    today: NaiveDate,
    names: &Mappings,
) -> Option<impl IntoView + use<>> {
    let first = schools.first()?;
    let dates = school_days(start);
    let mut weeks: Vec<_> = schools
        .iter()
        .map(|school| {
            (
                school.name.clone(),
                dates.map(|date| (date, school.on(date, names))),
            )
        })
        .collect();
    let single = weeks.len() == 1;
    let label = if single { first.label } else { "School meals" };
    weeks.retain(|(_, week)| {
        week.iter()
            .any(|(_, meals)| meals.breakfast.is_some() || meals.lunch.is_some())
    });
    let has_menus = !weeks.is_empty();
    let multiple = !single && has_menus;
    let first_column = format!(
        "--school-menu-first-column:{}",
        weekday_column(start, dates[0])
    );
    Some(view! {
        <footer class="school-meals" class:school-meals-multiple=multiple aria-label=label>
            <div class="school-menu-content" style=first_column>
                {if !has_menus {
                    view! { <p class="school-meals-empty">"No school menus for these dates."</p> }.into_any()
                } else if single {
                    week_list(weeks.pop().unwrap().1, start, Some(today)).into_any()
                } else {
                    view! {
                        <ul class="school-menu-week school-menu-weekdays" role="list">
                            {dates.into_iter().map(|date| view! {
                                <li style=format!("grid-column:{}", weekday_column(start, date))>{weekday(date, today)}</li>
                            }).collect_view()}
                        </ul>
                        {weeks.into_iter().map(|(name, week)| view! {
                            <section class="school-menu-school">
                                <h2>{name}</h2>
                                {week_list(week, start, None)}
                            </section>
                        }).collect_view()}
                        <p class="school-meals-empty school-menu-overflow" hidden></p>
                    }.into_any()
                }}
            </div>
        </footer>
    })
}

fn weekday_column(start: NaiveDate, date: NaiveDate) -> i64 {
    (date - start).num_days() + 1
}

fn week_list(week: Week, start: NaiveDate, today: Option<NaiveDate>) -> impl IntoView {
    view! {
        <ul class="school-menu-week" role="list">
            {week.into_iter().map(|(date, meals)| view! {
                <li class="school-menu-day" style=format!("grid-column:{}", weekday_column(start, date))
                    aria-label=today.is_none().then(|| date.format("%A, %b %-d").to_string())>
                    {today.map(|today| weekday(date, today))}
                    {meals.breakfast.map(|name| meal(Kind::Breakfast, name, None))}
                    {meals.lunch.map(|name| meal(Kind::Lunch, name, None))}
                </li>
            }).collect_view()}
        </ul>
    }
}

fn weekday(date: NaiveDate, today: NaiveDate) -> impl IntoView {
    view! {
        <time datetime=date.to_string() aria-current=(date == today).then_some("date")>
            {date.format("%A · %b %-d").to_string()}
        </time>
    }
}

pub(super) fn agenda_meals(
    schools: &[SchoolMenu<'_>],
    date: NaiveDate,
    names: &Mappings,
) -> Option<impl IntoView + use<>> {
    if !is_school_day(date) {
        return None;
    }
    let multiple = schools.len() > 1;
    let mut breakfast = Vec::new();
    let mut lunch = Vec::new();
    for school in schools {
        let day = school.on(date, names);
        if let Some(name) = day.breakfast {
            breakfast.push(meal(
                Kind::Breakfast,
                name,
                multiple.then(|| school.name.clone()),
            ));
        }
        if let Some(name) = day.lunch {
            lunch.push(meal(
                Kind::Lunch,
                name,
                multiple.then(|| school.name.clone()),
            ));
        }
    }
    (!breakfast.is_empty() || !lunch.is_empty()).then(|| view! {
        <section class="weekly-agenda-meals" aria-label="School meals">{breakfast}{lunch}</section>
    })
}

pub(super) fn meal(kind: Kind, name: String, school: Option<String>) -> impl IntoView {
    let glyph = match kind {
        Kind::Breakfast => Icon::Sun,
        Kind::Lunch => Icon::Utensils,
    };
    view! {
        <div class="school-menu-entry" data-meal=kind.key()>
            {icon(glyph)}
            <span class="school-menu-name">
                <span class="school-menu-category">{kind.label()}" "</span>
                {school.map(|school| format!("{school}: "))}
                {name}
            </span>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::{
        feed::{Snapshot, SourceId},
        ics,
        meals::School,
    };

    #[test]
    fn meals_use_the_weekdays_of_the_displayed_dates() {
        let date = |day| NaiveDate::from_ymd_opt(2026, 11, day).unwrap();
        let ics = br"BEGIN:VCALENDAR
VERSION:2.0
BEGIN:VEVENT
UID:first
DTSTART;VALUE=DATE:20261120
SUMMARY:Friday title
DESCRIPTION:Ignored description
END:VEVENT
BEGIN:VEVENT
UID:second
DTSTART;VALUE=DATE:20261123
SUMMARY:Monday\, first line\n<script> & second line
DESCRIPTION:Ignored description
END:VEVENT
BEGIN:VEVENT
UID:untitled
DTSTART;VALUE=DATE:20261125
END:VEVENT
BEGIN:VEVENT
UID:third
DTSTART;VALUE=DATE:20261130
SUMMARY:Later breakfast
END:VEVENT
END:VCALENDAR
";
        let december = |day| NaiveDate::from_ymd_opt(2026, 12, day).unwrap();
        let snapshot = Snapshot::loaded(Arc::new(ics::parse(ics, date(15), december(7)).unwrap()));
        let id = SourceId::Ics("breakfast".into());
        let schools = [School {
            id: "school".into(),
            name: "Lakeside".into(),
            enabled: true,
            breakfast: Some(id.clone()),
            lunch: None,
        }];
        let feeds = [Source {
            id,
            fallback_name: None,
            label: None,
            custom_color: None,
            snapshot,
        }];
        let meals = Menus {
            schools: &schools,
            feeds: &feeds,
            ..Menus::default()
        };
        let wall = |start, today| {
            footer(&school_menus(&meals), start, today, &Mappings::default())
                .unwrap()
                .to_html()
        };
        let friday = wall(date(15), date(20));
        assert!(friday.contains("Friday · Nov 20</time>"));
        assert_eq!(friday.matches(r#"aria-current="date""#).count(), 1);
        assert!(friday.contains("Friday title"));
        let column = |html: &str, date: &str| {
            let (attributes, _) = html
                .split(r#"<li class="school-menu-day""#)
                .skip(1)
                .filter_map(|cell| cell.split_once('>'))
                .find(|(_, body)| body.contains(&format!(r#"<time datetime="{date}""#)))
                .unwrap();
            attributes.trim().to_owned()
        };
        assert!(column(&friday, "2026-11-16").contains("grid-column:2"));
        assert!(!friday.contains("Lakeside"));
        assert!(!friday.contains("Ignored description"));
        assert!(!friday.contains("Monday, first line"));

        let saturday = wall(date(15), date(21));
        assert!(saturday.contains("Friday title"));
        assert!(!saturday.contains("Monday, first line"));
        assert!(!saturday.contains(r#"aria-current="date""#));

        for (start, day) in [(21, 21), (22, 22), (22, 23)] {
            let upcoming = wall(date(start), date(day));
            assert_eq!(upcoming.matches("<time ").count(), 5);
            assert!(upcoming.contains("Monday · Nov 23</time>"));
            assert_eq!(
                upcoming.matches(r#"aria-current="date""#).count(),
                usize::from(day == 23)
            );
            assert!(upcoming.contains("Monday, first line\n&lt;script&gt; &amp; second line"));
            assert!(!upcoming.contains("<script> & second line"));
            assert!(!upcoming.contains("Friday title"));
            assert!(!upcoming.contains("Busy"));
            assert_eq!(upcoming.matches(r#"data-meal="breakfast""#).count(), 1);
            assert!(!upcoming.contains(r#"data-meal="lunch""#));
        }
        let rolling = wall(date(25), date(25));
        assert_eq!(rolling.matches("<time ").count(), 5);
        assert!(rolling.contains("Wednesday · Nov 25</time>"));
        assert!(rolling.contains("Monday · Nov 30</time>"));
        assert!(rolling.contains("Tuesday · Dec 1</time>"));
        assert!(rolling.contains("Later breakfast"));
        assert!(column(&rolling, "2026-11-25").contains("grid-column:1"));
        assert!(column(&rolling, "2026-11-30").contains("grid-column:6"));
        assert!(!rolling.contains("Monday, first line"));
        assert!(!rolling.contains("Saturday") && !rolling.contains("Sunday"));
        assert!(wall(december(6), december(6)).contains("No school menus for these dates."));

        let second = School {
            id: "other".into(),
            name: "Middle School".into(),
            ..schools[0].clone()
        };
        let both = [schools[0].clone(), second];
        let holiday = footer(
            &school_menus(&Menus {
                schools: &both,
                feeds: &feeds,
                ..Menus::default()
            }),
            december(6),
            december(6),
            &Mappings::default(),
        )
        .unwrap()
        .to_html();
        assert_eq!(
            holiday.matches("No school menus for these dates.").count(),
            1
        );
        assert!(!holiday.contains("Lakeside") && !holiday.contains("Middle School"));
    }
}
