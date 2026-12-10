use leptos::prelude::*;

use crate::{
    chores::{Household, TransactionKind},
    rewards::{FamilyView, Goals, Reward},
};

use super::{
    chores::{chore_stars, star_value},
    icons::{Icon, icon},
    settings::{add_item, disclosure},
    sidebar,
};

const EDIT: &str = "/remote/household/rewards";

pub(super) fn wall(goals: &Goals, limit: usize) -> impl IntoView + use<> {
    let total = goals.count();
    let family = goals.family.as_ref().filter(|_| limit > 0).map(family_row);
    let personal = goals
        .personal
        .iter()
        .take(limit.saturating_sub(usize::from(family.is_some())))
        .map(|goal| {
            goal_row(
                Some((goal.name.as_str(), goal.color.as_str())),
                goal.balance,
                goal.reward.cost,
                goal.reward.title.as_str(),
                goal.reward.emoji.as_deref(),
                goal.balance >= i64::from(goal.reward.cost),
            )
        })
        .collect_view();
    sidebar::module(
        "rewards",
        "Reward goals",
        total,
        total.min(limit),
        view! {
            <div class="agenda-dates chore-wall-groups">{family}{personal}</div>
        },
    )
}

pub(super) fn family_row(goal: &FamilyView) -> impl IntoView + use<> {
    goal_row(
        None,
        goal.earned,
        goal.target,
        &goal.title,
        goal.emoji.as_deref(),
        goal.achieved,
    )
}

fn goal_row(
    member: Option<(&str, &str)>,
    balance: i64,
    target: u32,
    title: &str,
    emoji: Option<&str>,
    ready: bool,
) -> impl IntoView + use<> {
    let value = if ready {
        i64::from(target)
    } else {
        balance.clamp(0, i64::from(target))
    };
    let color = member.map(|(_, color)| format!("--member-color:{color};--goal-color:{color}"));
    let heading = member.map_or("Family goal", |(name, _)| name).to_owned();
    let progress_label = member.map_or_else(
        || "Family goal progress".to_owned(),
        |(name, _)| format!("{name}'s goal progress"),
    );
    let name = reward_name(title, emoji);
    let status = ready.then_some(if member.is_some() {
        "Ready to redeem"
    } else {
        "Achieved"
    });
    view! {
        <section class="chore-wall-group reward-wall-goal" data-agenda-row style=color>
            <h3 class="chore-wall-heading">
                <span class="chore-wall-person">
                    {member.is_some().then(|| view! { <span class="chore-member-dot" aria-hidden="true"></span> })}
                    <span>{heading}</span>
                </span>
                {goal_stars(balance, target)}
            </h3>
            <p class="reward-wall-title">{name}</p>
            <progress class="reward-progress" aria-label=progress_label value=value.to_string() max=target.to_string()></progress>
            {status.map(|text| view! { <p class="reward-wall-status">{text}</p> })}
        </section>
    }
}

fn goal_stars(balance: i64, target: u32) -> impl IntoView {
    star_value(
        format!("{balance} / {target}"),
        format!("{balance} of {target} stars"),
        true,
    )
}

pub(super) fn editors(household: &Household) -> impl IntoView + use<> {
    let members = household.member_views();
    let manage = (!members.is_empty()).then(|| {
        let members = serde_json::to_string(&members).expect("member views serialize");
        view! {
            <button type="button" class="remote-manage-stars" data-manage-stars=members aria-haspopup="dialog"
                data-unfinished-family-goal=household.has_unfinished_family_goal().then_some("")>
                <span class="settings-row-identity">
                    <span class="chore-stars">{icon(Icon::Star)}</span>
                    "Manage stars"
                </span>
                <span class="settings-chevron" aria-hidden="true">{icon(Icon::Chevron)}</span>
            </button>
        }
    });
    let rewards = household
        .rewards_enabled()
        .then(|| reward_editors(household));
    view! {
        <section class="settings-group">
            <h3>"Rewards & stars"</h3>
            <div class="settings-list remote-household-list">
                {manage}
                {rewards}
            </div>
        </section>
    }
}

fn reward_editors(household: &Household) -> impl IntoView + use<> {
    let family = household.family_view();
    let catalog = household
        .rewards
        .catalog
        .iter()
        .map(|reward| {
            let name = reward_name(&reward.title, reward.emoji.as_deref());
            let cost = chore_stars(i64::from(reward.cost), false);
            let mut eligibility = reward.eligible.as_ref().map_or_else(
                || "Everyone".to_owned(),
                |eligible| {
                    household
                        .members
                        .iter()
                        .filter(|member| eligible.contains(&member.id))
                        .map(|member| member.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                },
            );
            if eligibility.is_empty() {
                eligibility = "No eligible members".into();
            }
            if !reward.enabled {
                eligibility.push_str(" · Disabled");
            }
            disclosure(
                "settings-disclosure",
                view! {
                    <span class="settings-row-text">
                        <span class="settings-row-title">{name}</span>
                        <span class="settings-detail">{eligibility}</span>
                    </span>
                    {cost}
                },
                reward_form(household, Some(reward)),
            )
        })
        .collect_view();
    let family_form = family_form(family.as_ref());
    let family_detail = if let Some(goal) = family {
        let name = reward_name(&goal.title, goal.emoji.as_deref());
        disclosure(
            "settings-disclosure",
            view! {
                <span class="settings-row-text">
                    <span class="settings-row-title">"Family goal"</span>
                    <span class="settings-record-meta settings-detail">
                        <span>{name}</span>
                        {goal.achieved.then_some("Achieved")}
                        {(!goal.achieved).then(|| goal_stars(goal.earned, goal.target))}
                    </span>
                </span>
            },
            family_form,
        )
    } else {
        add_item("Add family goal", family_form, None, false)
    };
    view! {
        {family_detail}
        {catalog}
        {add_item("Add reward", reward_form(household, None), None, false)}
    }
}

pub(super) fn recent_activity(household: &Household) -> Option<AnyView> {
    let history = household.reward_history();
    if history.is_empty() {
        return None;
    }
    let rows = history.into_iter().map(|entry| {
        let transaction = entry.transaction;
        let member = household.members.iter().find(|member| member.id == transaction.member)
            .map_or("Former member", |member| &member.name).to_owned();
        let day = transaction.at.with_timezone(&chrono::Local).format("%b %-d, %Y").to_string();
        let label = match transaction.kind {
            TransactionKind::Award => "Star award".to_owned(),
            TransactionKind::Adjustment => if transaction.amount < 0 { "Stars removed" } else { "Stars added" }.to_owned(),
            _ => transaction.redemption.as_ref().map_or_else(|| "Reward redeemed".to_owned(),
                |reward| format!("Redeemed {}", reward_name(&reward.title, reward.emoji.as_deref()))),
        };
        let amount = transaction.amount;
        let reduced_family_goal = transaction.qualifies && amount < 0
            && matches!(transaction.kind, TransactionKind::Adjustment);
        let units = if amount.unsigned_abs() == 1 { "star" } else { "stars" };
        view! {
            <div class="settings-group reward-history-row">
                <div class="settings-row-text">
                    <span class="settings-row-title">{label}</span>
                    <span class="settings-record-meta settings-detail">
                        <span>{member}</span>{star_value(format!("{amount:+}"), format!("{amount} {units}"), false)}
                        <span>{day}</span>{entry.reversed.then_some("Reversed")}
                    </span>
                    {reduced_family_goal.then(|| view! { <span class="settings-detail">"Also applied to the family goal"</span> })}
                </div>
                {(!entry.reversed && !matches!(transaction.kind, TransactionKind::Adjustment)).then(|| view! {
                    <form method="post" action=EDIT>
                        <input type="hidden" name="original" value=entry.index.to_string()/>
                        <button type="submit" name="action" value="reverse" class="settings-secondary"
                            data-confirm="Reverse this transaction? The original star amount will be restored or removed.">
                            "Reverse"
                        </button>
                    </form>
                })}
            </div>
        }
    }).collect_view();
    Some(disclosure(
        "settings-disclosure remote-household-activity",
        "Recent activity",
        view! { <div class="settings-list">{rows}</div> },
    ))
}

fn reward_form(household: &Household, reward: Option<&Reward>) -> impl IntoView + use<> {
    let id = reward.map(|reward| reward.id.clone());
    let name = reward
        .map(|reward| reward.title.clone())
        .unwrap_or_default();
    let emoji = reward
        .and_then(|reward| reward.emoji.clone())
        .unwrap_or_default();
    let amount = reward
        .map(|reward| reward.cost.to_string())
        .unwrap_or_default();
    let enabled = reward.is_none_or(|reward| reward.enabled);
    let eligible = reward.and_then(|reward| reward.eligible.as_ref());
    let members = household
        .members
        .iter()
        .map(|member| {
            view! {
                <label class="settings-checkbox">
                    <input type="checkbox" name="reward_member" value=member.id.clone()
                        checked=eligible.is_some_and(|ids| ids.contains(&member.id))/>
                    {member.name.clone()}
                </label>
            }
        })
        .collect_view();
    view! {
        <form class="settings-form reward-editor" method="post" action=EDIT>
            <input type="hidden" name="id" value=id.clone()/>
            {name_fields("Reward name", name, emoji)}
            {amount_field("Star cost", amount)}
            <label class="settings-field"><span>"Available to"</span>
                <select name="eligibility">
                    <option value="everyone" selected=eligible.is_none()>"Everyone"</option>
                    <option value="specific" selected=eligible.is_some()>"Specific members"</option>
                </select>
            </label>
            <div class="reward-eligibility" role="group" aria-label="Eligible members">{members}</div>
            {if id.is_some() {
                view! { <label class="settings-checkbox"><input type="checkbox" role="switch" name="enabled" value="1" checked=enabled/>"Enabled"</label> }.into_any()
            } else {
                view! { <input type="hidden" name="enabled" value="1"/> }.into_any()
            }}
            <div class="settings-actions">
                <button type="submit" name="action" value="reward">{if id.is_some() { "Save reward" } else { "Add reward" }}</button>
                <button type="button" data-editor-cancel>"Cancel"</button>
                {id.is_some().then(|| view! {
                    <button type="submit" class="settings-destructive" name="action" value="remove_reward"
                        formnovalidate data-confirm="Remove this reward and clear any personal goals for it?">"Remove"</button>
                })}
            </div>
        </form>
    }
}

fn family_form(goal: Option<&FamilyView>) -> impl IntoView + use<> {
    let editing = goal.is_some();
    let unfinished = goal.is_some_and(|goal| !goal.achieved);
    let name = goal.map(|goal| goal.title.clone()).unwrap_or_default();
    let emoji = goal.and_then(|goal| goal.emoji.clone()).unwrap_or_default();
    let amount = goal.map(|goal| goal.target.to_string()).unwrap_or_default();
    view! {
        <form class="settings-form" method="post" action=EDIT>
            {name_fields("Goal name", name, emoji)}
            {amount_field("Target stars", amount)}
            <div class="settings-actions">
                <button type="submit" name="action" value="save_family">{if editing { "Save goal" } else { "Create goal" }}</button>
                <button type="button" data-editor-cancel>"Cancel"</button>
                {editing.then(|| view! {
                    <button type="submit" class="settings-secondary" name="action" value="replace_family"
                        data-confirm=unfinished.then_some("Replace this unfinished goal? The new goal will start at zero.")>
                        "Start new goal"
                    </button>
                    <button type="submit" class="settings-destructive" name="action" value="clear_family" formnovalidate
                        data-confirm=unfinished.then_some("Clear this unfinished family goal?")>
                        "Clear goal"
                    </button>
                })}
            </div>
        </form>
    }
}

pub(super) fn manage_stars_dialog() -> impl IntoView {
    view! {
        <dialog class="remote-stars-dialog" aria-labelledby="manage-stars-title" data-stars-dialog>
            <h2 id="manage-stars-title" tabindex="-1" autofocus>"Manage stars"</h2>
            <form class="settings-form" method="post" action=EDIT>
                <div class="remote-members" role="group" aria-label="Household member" data-stars-members></div>
                <input type="hidden" name="member"/>
                {amount_field("Stars", String::new())}
                <label class="settings-checkbox" data-stars-family-option hidden>
                    <input type="checkbox" name="remove_from_family_goal" value="1" disabled/>
                    "Also remove stars from the family goal"
                </label>
                <p class="remote-household-error" role="alert" data-stars-error hidden></p>
                <div class="remote-stars-actions">
                    <button type="submit" name="action" value="award">"Award stars"</button>
                    <button type="submit" name="action" value="remove_stars" class="settings-secondary">"Remove stars"</button>
                    <button type="button" data-stars-cancel>"Cancel"</button>
                </div>
            </form>
        </dialog>
    }
}

fn name_fields(label: &'static str, name: String, emoji: String) -> impl IntoView {
    view! {
        <label class="settings-field"><span>{label}</span><input name="title" value=name maxlength="120" required/></label>
        <label class="settings-field"><span>"Emoji (optional)"</span><input name="emoji" value=emoji maxlength="16"/></label>
    }
}

fn amount_field(label: &'static str, amount: String) -> impl IntoView {
    view! {
        <label class="settings-field"><span>{label}</span>
            <input type="number" inputmode="numeric" name="value" min="1" max="4294967295" step="1" value=amount required/>
        </label>
    }
}

fn reward_name(title: &str, emoji: Option<&str>) -> String {
    emoji.map_or_else(|| title.to_owned(), |emoji| format!("{emoji} {title}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewards::PersonalGoal;

    #[test]
    fn wall_goal_cards_cap_progress_and_keep_sidebar_overflow() {
        let goals = Goals {
            family: Some(FamilyView {
                title: "Ice cream outing".into(),
                emoji: Some("🍦".into()),
                target: 50,
                earned: 63,
                achieved: true,
            }),
            personal: ["Lucy", "Julia", "Adelaide", "Sam"]
                .into_iter()
                .enumerate()
                .map(|(index, name)| PersonalGoal {
                    member: name.to_lowercase(),
                    name: name.into(),
                    color: "#9671b0".into(),
                    balance: if index == 0 { -4 } else { 12_345_678 },
                    reward: Reward {
                        id: "movie".into(),
                        title: "Choose a movie for the whole household on Friday evening".into(),
                        emoji: None,
                        cost: 30,
                        eligible: None,
                        enabled: true,
                    },
                })
                .collect(),
        };
        let clipped = wall(&goals, 2).to_html();
        assert!(clipped.contains("Ice cream outing") && clipped.contains("Lucy"));
        assert_eq!(clipped.matches("data-agenda-row").count(), 2);
        assert!(clipped.contains("+3 more") && !clipped.contains("Julia"));
        assert!(clipped.contains("Achieved") && clipped.contains(r#"value="50" max="50""#));
        assert!(clipped.contains(r#"value="0" max="30""#));
        let (_, progress) = clipped
            .split_once(r#"aria-label="63 of 50 stars""#)
            .unwrap();
        assert!(progress.split_once("<svg").unwrap().0.contains("63 / 50"));
        let full = wall(&goals, 80).to_html();
        assert_eq!(full.matches("data-agenda-row").count(), 5);
        assert!(full.contains("Ready to redeem") && full.contains("12345678"));
        assert!(!full.contains("<button") && !full.contains("Recently redeemed"));
    }
}
