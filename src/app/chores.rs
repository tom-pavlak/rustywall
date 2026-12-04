use leptos::prelude::*;

use crate::chores::{Definition, Entry, Household, Member, Repeat, View, WEEKDAYS};

use super::{
    icons::{Icon, icon},
    settings::{add_item, color_control, disclosure},
    sidebar,
};

pub(super) fn settings(household: &Household) -> impl IntoView + use<> {
    let has_pin = household.parent_pin.is_some();
    view! {
        <div class="household-settings">
            <form class="settings-form" method="post" action="/settings/chores">
                <div class="settings-group">
                    <label class="settings-checkbox"><input type="checkbox" role="switch" name="enable" value="1" checked=household.enabled/>"Enable chores"</label>
                    <label class="settings-checkbox"><input type="checkbox" role="switch" name="earn_stars" value="1" checked=household.stars/>"Enable stars"</label>
                    <label class="settings-checkbox rewards-option"><input type="checkbox" role="switch" name="enable_rewards" value="1" checked=household.rewards.enabled/>"Enable rewards"</label>
                </div>
                <div><button type="submit" name="action" value="options">"Save options"</button></div>
            </form>
            {disclosure("settings-disclosure", view! {
                <span class="settings-row-text">
                    <span class="settings-row-title">"Parent PIN"</span>
                    <span class="settings-detail">{if has_pin { "Enabled" } else { "Off" }}</span>
                </span>
                <span>"Configure"</span>
            }, view! {
                <p class="settings-detail">"A PIN is optional. Without one, anyone with access to the remote can manage chores."</p>
                <form class="settings-form" method="post" action="/settings/chores">
                    <label class="settings-field"><span>"New PIN (4–8 digits)"</span>
                        <input type="password" name="pin" inputmode="numeric" autocomplete="new-password" pattern="[0-9]{4,8}" maxlength="8" required/>
                    </label>
                    <div><button type="submit" name="action" value="set_pin">"Save PIN"</button></div>
                </form>
                {has_pin.then(|| view! {
                    <form method="post" action="/settings/chores">
                        <button type="submit" class="settings-destructive" name="action" value="remove_pin"
                            data-confirm="Remove the PIN and allow anyone with remote access to manage chores?">"Remove PIN"</button>
                    </form>
                })}
            })}
            <p class="settings-detail">"Manage household members, chores, and rewards from " <a href="/remote#chores">"the remote"</a>"."</p>
        </div>
    }
}

pub(crate) fn editors(household: &Household) -> impl IntoView + use<> {
    let members = household
        .members
        .iter()
        .enumerate()
        .map(|(index, member)| {
            let name = member.name.clone();
            let color = format!("--swatch:{}", member.color);
            let form = member_form(Some(member), index > 0, index + 1 < household.members.len());
            disclosure(
                "settings-disclosure",
                view! {
                    <span class="settings-row-identity settings-row-title">
                        <span class="settings-row-color" style=color aria-hidden="true"></span>{name}
                    </span>
                },
                form,
            )
        })
        .collect_view();
    let chore_forms = household
        .definitions
        .iter()
        .map(|def| {
            let name = def.title.clone();
            let assigned = def
                .assigned
                .as_deref()
                .and_then(|id| household.members.iter().find(|member| member.id == id))
                .map_or("Anyone", |member| member.name.as_str());
            let schedule = format!("{assigned} · {}", def.repeat.label());
            let stars =
                (household.stars && def.stars > 0).then(|| chore_stars(i64::from(def.stars), true));
            disclosure(
                "settings-disclosure",
                view! {
                    <span class="settings-row-text">
                        <span class="settings-row-title">{name}</span>
                        <span class="settings-record-meta settings-detail">
                            <span>{schedule}</span>
                            {stars}
                            {(!def.enabled).then(|| view! { <span>"· Disabled"</span> })}
                        </span>
                    </span>
                },
                chore_form(household, Some(def)),
            )
        })
        .collect_view();
    view! {
        <div class="household-settings">
            {(household.rewards_enabled() || (household.stars && !household.members.is_empty()))
                .then(|| super::rewards::editors(household))}
            <section class="settings-group">
                <h3>"Household members"</h3>
                <div class="settings-list remote-household-list">
                    {members}
                    {add_item("Add member", member_form(None, false, false), None, false)}
                </div>
            </section>
            <section class="settings-group">
                <h3>"Chores"</h3>
                <div class="settings-list remote-household-list">
                    {chore_forms}
                    {add_item("Add chore", chore_form(household, None), None, false)}
                </div>
            </section>
            {household.stars.then(|| super::rewards::recent_activity(household)).flatten()}
        </div>
    }
}

fn member_form(member: Option<&Member>, up: bool, down: bool) -> impl IntoView + use<> {
    let id = member.map(|member| member.id.clone());
    let name = member.map(|member| member.name.clone()).unwrap_or_default();
    let color = member
        .map(|member| member.color.clone())
        .unwrap_or_else(|| "#d5a934".into());
    view! {
        <form class="settings-form" method="post" action="/remote/household">
            <input type="hidden" name="id" value=id.clone()/>
            <div class="settings-field-grid">
                <label class="settings-field"><span>"Name"</span><input name="title" value=name required maxlength="60"/></label>
                <label class="settings-field"><span>"Color"</span>{color_control(Some("color"), color, "Member color", None)}</label>
            </div>
            <div class="settings-actions">
                <button type="submit" name="action" value="member">{if id.is_some() { "Save member" } else { "Add member" }}</button>
                <button type="button" data-editor-cancel>"Cancel"</button>
                {id.is_some().then(|| view! {
                    <button type="submit" class="settings-secondary" name="action" value="member_up" disabled=!up formnovalidate>"Move up"</button>
                    <button type="submit" class="settings-secondary" name="action" value="member_down" disabled=!down formnovalidate>"Move down"</button>
                    <button type="submit" class="settings-destructive" name="action" value="remove_member"
                        data-confirm="Remove this member? Their chores and unfinished claims become available to anyone. Their completion history is kept." formnovalidate>{icon(Icon::Trash)}"Remove"</button>
                })}
            </div>
        </form>
    }
}

fn chore_form(household: &Household, def: Option<&Definition>) -> impl IntoView + use<> {
    let id = def.map(|def| def.id.clone());
    let title = def.map(|def| def.title.clone()).unwrap_or_default();
    let repeat = def.map_or(Repeat::Once, |def| def.repeat);
    let days = def.map_or(0, |def| def.days);
    let assigned = def.and_then(|def| def.assigned.as_deref());
    let selected = household.members.iter().map(|member| {
        let current = assigned == Some(member.id.as_str());
        view! { <option value=member.id.clone() selected=current>{member.name.clone()}</option> }
    }).collect_view();
    let weekdays = WEEKDAYS
        .into_iter()
        .enumerate()
        .map(|(index, (field, label))| {
            view! { <label class="settings-checkbox"><input type="checkbox" name=field value="1"
            checked=days & (1 << index) != 0/>{label}</label> }
        })
        .collect_view();
    let earned = household
        .stars
        .then(|| def.map_or(0, |def| def.stars).to_string());
    let enabled = def.is_none_or(|def| def.enabled);
    view! {
        <form class="settings-form settings-chore-form" method="post" action="/remote/household">
            <input type="hidden" name="id" value=id.clone()/>
            <label class="settings-field"><span>"Chore name"</span><input name="title" value=title required maxlength="120"/></label>
            <div class="settings-field-grid">
                <label class="settings-field"><span>"Assigned to"</span><select name="assigned"><option value="" selected=assigned.is_none()>"Anyone"</option>{selected}</select></label>
                <label class="settings-field"><span>"Repeats"</span><select name="repeat">
                    {Repeat::ALL.into_iter().map(|choice| view! {
                        <option value=choice.key() selected=choice == repeat>{choice.label()}</option>
                    }).collect_view()}
                </select><small class="settings-detail">"One-time chores stay open until completed. Recurring chores renew on schedule."</small></label>
                {earned.map(|value| view! { <label class="settings-field"><span>"Stars earned"</span><input type="number" name="value" value=value min="0" max="4294967295" step="1" required/></label> })}
            </div>
            <fieldset class="settings-chore-days">
                <legend>"Weekdays"</legend>
                <div>{weekdays}</div>
            </fieldset>
            {if id.is_some() {
                view! { <label class="settings-checkbox"><input type="checkbox" role="switch" name="chore_enabled" value="1" checked=enabled/>"Enabled"</label> }.into_any()
            } else {
                view! { <input type="hidden" name="chore_enabled" value="1"/> }.into_any()
            }}
            <div class="settings-actions">
                <button type="submit" name="action" value="chore">{if id.is_some() { "Save chore" } else { "Add chore" }}</button>
                <button type="button" data-editor-cancel>"Cancel"</button>
                {id.is_some().then(|| view! { <button type="submit" class="settings-destructive" name="action" value="remove_chore"
                    data-confirm="Remove this chore? Completion history and earned stars are kept." formnovalidate>{icon(Icon::Trash)}"Remove"</button> })}
            </div>
        </form>
    }
}

pub(super) fn wall(household: &View, limit: usize) -> impl IntoView + use<> {
    let mut total = 0;
    let mut shown = 0;
    let members = household
        .members
        .iter()
        .filter_map(|member| {
            let entries: Vec<_> = household
                .entries
                .iter()
                .filter(|entry| entry.owner.as_ref() == Some(&member.member.id))
                .collect();
            let balance = member.balance;
            let balance_only = entries.is_empty();
            if balance_only && balance.is_none() {
                return None;
            }
            total += entries.len().max(1);
            if shown == limit {
                return None;
            }
            let rows: Vec<_> = entries
                .into_iter()
                .take(limit - shown)
                .map(|entry| wall_row(entry, false))
                .collect();
            shown += rows.len().max(1);
            let color = format!("--member-color:{}", member.member.color);
            let name = member.member.name.clone();
            Some(view! {
                <section class="agenda-date chore-wall-group" data-agenda-date>
                    <h3 class="chore-wall-heading" data-agenda-row=balance_only.then_some("")>
                        <span class="chore-wall-person">
                            <span class="chore-member-dot" style=color aria-hidden="true"></span>
                            <span>{name}</span>
                        </span>
                        {balance.map(|amount| chore_stars(amount, false))}
                    </h3>
                    {(!balance_only).then(|| view! { <ul class="agenda-events">{rows}</ul> })}
                </section>
            })
        })
        .collect_view();
    let available: Vec<_> = household
        .entries
        .iter()
        .filter(|entry| entry.owner.is_none())
        .collect();
    total += available.len();
    let extras: Vec<_> = available
        .into_iter()
        .take(limit - shown)
        .map(|entry| wall_row(entry, true))
        .collect();
    shown += extras.len();
    let body = if total == 0 {
        view! { <p class="agenda-empty">"No chores today"</p> }.into_any()
    } else {
        view! {
            <div class="agenda-dates chore-wall-groups">
                {members}
                {(!extras.is_empty()).then(|| view! {
                    <section class="agenda-date chore-wall-group" data-agenda-date>
                        <h3 class="chore-wall-available">"Available chores"</h3>
                        <ul class="agenda-events">{extras}</ul>
                    </section>
                })}
            </div>
        }
        .into_any()
    };
    sidebar::module("chores", "Chores", total, shown, body)
}

fn wall_row(entry: &Entry, available: bool) -> impl IntoView + use<> {
    let done = entry.done;
    let title = entry.title.clone();
    let stars = entry.stars.filter(|&amount| !done && amount > 0);
    view! {
        <li class="chore-wall-row" class:chore-wall-assigned=!available class:chore-wall-done=done data-agenda-row>
            {(!available).then(|| view! {
                <span class="chore-check" data-done=done.then_some("") role="img" aria-label=if done { "Complete" } else { "Incomplete" }></span>
            })}
            <span class="chore-wall-title" class:chore-title-done=done>{title}</span>
            {stars.map(|amount| chore_stars(i64::from(amount), true))}
        </li>
    }
}

pub(super) fn chore_stars(amount: i64, reward: bool) -> impl IntoView {
    let prefix = if reward { "Earn " } else { "" };
    let label = format!(
        "{prefix}{amount} {}",
        if amount == 1 { "star" } else { "stars" }
    );
    let value = if reward {
        format!("+{amount}")
    } else {
        amount.to_string()
    };
    star_value(value, label, !reward)
}

pub(super) fn star_value(value: String, label: String, scale: bool) -> impl IntoView {
    let fit = scale.then(|| format!("--balance-width:{}", 1.4 + value.len() as f64 * 0.65));
    view! {
        <span class="chore-stars" style=fit role="img" aria-label=label>{value}{icon(Icon::Star)}</span>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chores::MemberView;

    #[test]
    fn wall_preserves_grouping_and_overflow_for_dense_households() {
        for (member_count, stars, all_done) in
            [(2, true, false), (4, true, false), (4, false, true)]
        {
            let members: Vec<_> = (0..member_count)
                .map(|index| MemberView {
                    member: Member {
                        id: format!("member-{index}"),
                        name: format!("Household member {index}"),
                        color: "#7b53a9".into(),
                    },
                    balance: stars.then_some(1_234_567_890),
                })
                .collect();
            let mut entries = Vec::new();
            for (index, member) in members.iter().enumerate() {
                for item in 0..8 {
                    entries.push(Entry {
                        id: format!("{index}-{item}"),
                        title: if item == 7 {
                            "Organize the recycling, rinse out containers, and put the bins by the driveway".into()
                        } else {
                            format!("Chore {item}")
                        },
                        owner: Some(member.member.id.clone()),
                        claimed: item == 7,
                        done: all_done || item < 3,
                        repeat: [Repeat::Daily, Repeat::Weekly, Repeat::Once][item % 3],
                        stars: (stars && item % 2 == 1).then_some(3),
                        version: "1".into(),
                    });
                }
            }
            if !all_done {
                entries.extend((0..5).map(|item| Entry {
                    id: format!("available-{item}"),
                    title: format!("Available chore {item}"),
                    owner: None,
                    claimed: false,
                    done: false,
                    repeat: Repeat::Once,
                    stars: (item > 0).then_some(2),
                    version: "1".into(),
                }));
            }
            let total = entries.len();
            let household = View {
                version: "fixture".into(),
                members,
                stars,
                entries,
            };
            let html = wall(&household, total).to_html();
            assert_eq!(
                html.matches("class=\"chore-check\"").count(),
                member_count * 8
            );
            assert_eq!(
                html.matches("aria-label=\"Complete\"").count(),
                member_count * if all_done { 8 } else { 3 }
            );
            assert_eq!(html.contains("Available chores"), !all_done);
            assert_eq!(html.contains("aria-label=\"Earn 3 stars\""), stars);
            assert_eq!(html.contains("1234567890"), stars);
            assert!(!html.contains("Earn 0 stars") && !html.contains("data-chore-action"));

            let clipped = wall(&household, 10).to_html();
            assert_eq!(clipped.matches("data-agenda-row").count(), 10);
            assert!(clipped.contains(&format!("+{} more", total - 10)));
        }
    }
}
