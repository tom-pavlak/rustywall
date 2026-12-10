use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Local, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

use crate::chores::{Household, MemberView, Transaction, TransactionKind as Kind, new_id, title};

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Settings {
    pub enabled: bool,
    pub catalog: Vec<Reward>,
    pub goals: BTreeMap<String, String>,
    pub family: Option<FamilyGoal>,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Reward {
    pub id: String,
    pub title: String,
    pub emoji: Option<String>,
    pub cost: u32,
    pub eligible: Option<Vec<String>>,
    pub enabled: bool,
}

impl Reward {
    fn allows(&self, member: &str) -> bool {
        self.enabled
            && self
                .eligible
                .as_ref()
                .is_none_or(|ids| ids.iter().any(|id| id == member))
    }
}

#[derive(Clone, Deserialize, Serialize)]
pub struct FamilyGoal {
    pub title: String,
    pub emoji: Option<String>,
    pub target: u32,
    // The ledger is append-only. Positions, including those for legacy entries,
    // are stable across saves and restarts.
    start: usize,
    achieved_at_amount: Option<i64>,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Redemption {
    pub reward: String,
    pub title: String,
    pub emoji: Option<String>,
    pub cost: u32,
    request: String,
}

#[derive(Serialize)]
pub struct FamilyView {
    pub title: String,
    pub emoji: Option<String>,
    pub target: u32,
    pub earned: i64,
    pub achieved: bool,
}

#[derive(Serialize)]
pub struct PersonalGoal {
    pub member: String,
    pub name: String,
    pub color: String,
    pub balance: i64,
    pub reward: Reward,
}

#[derive(Serialize)]
pub struct Goals {
    pub family: Option<FamilyView>,
    pub personal: Vec<PersonalGoal>,
}

impl Goals {
    pub fn count(&self) -> usize {
        self.personal.len() + usize::from(self.family.is_some())
    }
}

#[derive(Serialize)]
pub struct View {
    version: String,
    members: Vec<MemberView>,
    catalog: Vec<Reward>,
    goals: Goals,
    recent: BTreeMap<String, Vec<RecentRedemption>>,
    versions: BTreeMap<String, usize>,
}

#[derive(Serialize)]
struct RecentRedemption {
    title: String,
    emoji: Option<String>,
    cost: u32,
    day: NaiveDate,
    reversed: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    SelectGoal,
    ClearGoal,
    Redeem,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Command {
    action: Action,
    member: String,
    #[serde(default)]
    reward: String,
    request: Option<String>,
    version: Option<usize>,
    cost: Option<u32>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum AdminAction {
    Reward,
    RemoveReward,
    SaveFamily,
    ReplaceFamily,
    ClearFamily,
    Award,
    RemoveStars,
    Reverse,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Admin {
    action: Option<AdminAction>,
    id: String,
    title: String,
    emoji: String,
    value: Option<i64>,
    eligibility: String,
    eligible: String,
    enabled: Option<String>,
    member: String,
    original: Option<usize>,
    remove_from_family_goal: Option<String>,
}

pub(crate) struct HistoryEntry<'a> {
    pub index: usize,
    pub transaction: &'a Transaction,
    pub reversed: bool,
}

impl Household {
    pub fn rewards_enabled(&self) -> bool {
        self.enabled && self.stars && self.rewards.enabled
    }

    pub fn has_reward_goals(&self) -> bool {
        self.rewards_enabled() && (self.rewards.family.is_some() || !self.rewards.goals.is_empty())
    }

    pub(crate) fn has_unfinished_family_goal(&self) -> bool {
        self.rewards_enabled()
            && self
                .rewards
                .family
                .as_ref()
                .is_some_and(|goal| goal.achieved_at_amount.is_none())
    }

    fn family_earned(&self, goal: &FamilyGoal) -> i64 {
        self.transactions
            .iter()
            .enumerate()
            .skip(goal.start)
            .filter(|(index, tx)| tx.qualifies && tx.original.unwrap_or(*index) >= goal.start)
            .fold(0, |earned, (_, tx)| (earned + tx.amount).max(0))
    }

    pub(crate) fn update_family_goal(&mut self) {
        if let Some(goal) = &self.rewards.family {
            if goal.achieved_at_amount.is_none() {
                let earned = self.family_earned(goal);
                if earned >= i64::from(goal.target) {
                    self.rewards.family.as_mut().unwrap().achieved_at_amount = Some(earned);
                }
            }
        }
    }

    pub fn family_view(&self) -> Option<FamilyView> {
        let goal = self.rewards.family.as_ref()?;
        Some(FamilyView {
            title: goal.title.clone(),
            emoji: goal.emoji.clone(),
            target: goal.target,
            earned: goal
                .achieved_at_amount
                .unwrap_or_else(|| self.family_earned(goal))
                .max(0),
            achieved: goal.achieved_at_amount.is_some(),
        })
    }

    pub fn reward_goals(&self) -> Option<Goals> {
        self.has_reward_goals()
            .then(|| self.goals_for(&self.member_views()))
    }

    fn goals_for(&self, members: &[MemberView]) -> Goals {
        let personal = members
            .iter()
            .filter_map(|member| {
                let id = &member.member.id;
                let goal = self.rewards.goals.get(id)?;
                let reward = self
                    .rewards
                    .catalog
                    .iter()
                    .find(|reward| &reward.id == goal && reward.allows(id))?;
                Some(PersonalGoal {
                    member: id.clone(),
                    name: member.member.name.clone(),
                    color: member.member.color.clone(),
                    balance: member.balance.unwrap_or(0),
                    reward: reward.clone(),
                })
            })
            .collect();
        Goals {
            family: self.family_view(),
            personal,
        }
    }

    pub fn rewards_view(&self, today: NaiveDate) -> Option<View> {
        if !self.rewards_enabled() {
            return None;
        }
        let members = self.member_views();
        let mut recent: BTreeMap<String, Vec<RecentRedemption>> = BTreeMap::new();
        let mut versions = BTreeMap::new();
        let mut reversed = BTreeSet::new();
        for (index, tx) in self.transactions.iter().enumerate().rev() {
            versions.entry(tx.member.clone()).or_insert(index + 1);
            if let Some(original) = tx.original {
                if matches!(tx.kind, Kind::RedemptionReversal) {
                    reversed.insert(original);
                }
            }
            if let Some(reward) = &tx.redemption {
                let member_history = recent.entry(tx.member.clone()).or_default();
                if member_history.len() < 4 {
                    member_history.push(RecentRedemption {
                        title: reward.title.clone(),
                        emoji: reward.emoji.clone(),
                        cost: reward.cost,
                        day: tx.at.with_timezone(&Local).date_naive(),
                        reversed: reversed.contains(&index),
                    });
                }
            }
        }
        Some(View {
            version: self.tag(today),
            goals: self.goals_for(&members),
            members,
            catalog: self
                .rewards
                .catalog
                .iter()
                .filter(|reward| reward.enabled)
                .cloned()
                .collect(),
            recent,
            versions,
        })
    }

    pub fn reward_command(
        &mut self,
        command: Command,
        now: DateTime<Utc>,
    ) -> Result<bool, &'static str> {
        if !self.rewards_enabled() {
            return Err("Rewards are disabled.");
        }
        if !self
            .members
            .iter()
            .any(|member| member.id == command.member)
        {
            return Err("Choose a household member.");
        }
        if matches!(command.action, Action::ClearGoal) {
            return Ok(self.rewards.goals.remove(&command.member).is_some());
        }
        let request = if matches!(command.action, Action::Redeem) {
            let request = command
                .request
                .as_deref()
                .filter(|id| {
                    (16..=64).contains(&id.len())
                        && id
                            .bytes()
                            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
                })
                .ok_or("Open a new redemption confirmation.")?;
            if let Some(tx) = self.transactions.iter().find(|tx| {
                tx.redemption
                    .as_ref()
                    .is_some_and(|redemption| redemption.request == request)
            }) {
                if tx.member == command.member
                    && tx.redemption.as_ref().unwrap().reward == command.reward
                {
                    return Ok(false);
                }
                return Err("Open a new redemption confirmation.");
            }
            Some(request)
        } else {
            None
        };
        let reward = self
            .rewards
            .catalog
            .iter()
            .find(|reward| reward.id == command.reward && reward.allows(&command.member))
            .ok_or("This reward is no longer available.")?;
        let Some(request) = request else {
            if self.rewards.goals.get(&command.member) == Some(&reward.id) {
                return Ok(false);
            }
            self.rewards.goals.insert(command.member, reward.id.clone());
            return Ok(true);
        };
        let mut balance = 0_i64;
        let mut version = 0;
        for (index, tx) in self
            .transactions
            .iter()
            .enumerate()
            .filter(|(_, tx)| tx.member == command.member)
        {
            balance += tx.amount;
            version = index + 1;
        }
        if command.cost != Some(reward.cost) || command.version != Some(version) {
            return Err("The balance or reward cost changed. Review it and try again.");
        }
        if balance < i64::from(reward.cost) {
            return Err("There are not enough stars for this reward.");
        }
        self.transactions.push(Transaction {
            member: command.member.clone(),
            occurrence: String::new(),
            amount: -i64::from(reward.cost),
            kind: Kind::Redemption,
            at: now,
            original: None,
            qualifies: false,
            reason: None,
            redemption: Some(Redemption {
                reward: reward.id.clone(),
                title: reward.title.clone(),
                emoji: reward.emoji.clone(),
                cost: reward.cost,
                request: request.into(),
            }),
        });
        if self.rewards.goals.get(&command.member) == Some(&reward.id) {
            self.rewards.goals.remove(&command.member);
        }
        Ok(true)
    }

    pub(crate) fn reward_history(&self) -> Vec<HistoryEntry<'_>> {
        let mut reversals = BTreeSet::new();
        let mut history = Vec::new();
        for (index, tx) in self.transactions.iter().enumerate().rev() {
            match tx.kind {
                Kind::AwardReversal | Kind::RedemptionReversal => reversals.extend(tx.original),
                Kind::Award | Kind::Redemption | Kind::Adjustment => {
                    history.push(HistoryEntry {
                        index,
                        transaction: tx,
                        reversed: reversals.contains(&index),
                    });
                    if history.len() == 12 {
                        break;
                    }
                }
                _ => {}
            }
        }
        history
    }

    pub(crate) fn administer_rewards(
        &mut self,
        form: Admin,
        now: DateTime<Utc>,
    ) -> Result<(), &'static str> {
        let action = form.action.ok_or("Choose a household action.")?;
        if !self.enabled || !self.stars {
            return Err("Stars are disabled.");
        }
        if !self.rewards.enabled
            && !matches!(
                action,
                AdminAction::Award | AdminAction::RemoveStars | AdminAction::Reverse
            )
        {
            return Err("Rewards are disabled.");
        }
        match action {
            AdminAction::Reward => {
                let eligible = match form.eligibility.as_str() {
                    "" | "everyone" => None,
                    "specific" => {
                        let mut ids: Vec<String> = serde_json::from_str(&form.eligible)
                            .map_err(|_| "Choose eligible members.")?;
                        if ids.is_empty()
                            || ids
                                .iter()
                                .any(|id| !self.members.iter().any(|member| &member.id == id))
                        {
                            return Err("Choose at least one current household member.");
                        }
                        ids.sort_unstable();
                        ids.dedup();
                        Some(ids)
                    }
                    _ => return Err("Choose who can redeem this reward."),
                };
                let reward = Reward {
                    id: if form.id.is_empty() {
                        new_id()?
                    } else {
                        form.id.clone()
                    },
                    title: title(&form.title, 120)?,
                    emoji: optional_text(&form.emoji, 16)?,
                    cost: positive(form.value)?,
                    enabled: form.enabled.is_some(),
                    eligible,
                };
                if form.id.is_empty() {
                    self.rewards.catalog.push(reward);
                } else {
                    *self
                        .rewards
                        .catalog
                        .iter_mut()
                        .find(|item| item.id == form.id)
                        .ok_or("This reward was removed.")? = reward;
                }
                self.clear_invalid_goals();
            }
            AdminAction::RemoveReward => {
                self.rewards.catalog.retain(|reward| reward.id != form.id);
                self.clear_invalid_goals();
            }
            AdminAction::SaveFamily | AdminAction::ReplaceFamily => {
                let start_and_achievement = self
                    .rewards
                    .family
                    .as_ref()
                    .filter(|_| matches!(form.action, Some(AdminAction::SaveFamily)))
                    .map(|goal| (goal.start, goal.achieved_at_amount))
                    .unwrap_or((self.transactions.len(), None));
                self.rewards.family = Some(FamilyGoal {
                    title: title(&form.title, 120)?,
                    emoji: optional_text(&form.emoji, 16)?,
                    target: positive(form.value)?,
                    start: start_and_achievement.0,
                    achieved_at_amount: start_and_achievement.1,
                });
            }
            AdminAction::ClearFamily => self.rewards.family = None,
            AdminAction::Award | AdminAction::RemoveStars => {
                if !self.members.iter().any(|member| member.id == form.member) {
                    return Err("Choose a household member.");
                }
                let award = matches!(action, AdminAction::Award);
                let remove_from_family_goal =
                    !award && form.remove_from_family_goal.as_deref() == Some("1");
                if remove_from_family_goal && !self.has_unfinished_family_goal() {
                    return Err(
                        "The family goal is no longer open. Uncheck the family goal option to remove personal stars.",
                    );
                }
                let amount = i64::from(positive(form.value)?);
                self.transactions.push(Transaction {
                    member: form.member,
                    amount: if award { amount } else { -amount },
                    kind: if award { Kind::Award } else { Kind::Adjustment },
                    at: now,
                    occurrence: String::new(),
                    original: None,
                    redemption: None,
                    qualifies: award || remove_from_family_goal,
                    reason: None,
                });
            }
            AdminAction::Reverse => {
                let original = form
                    .original
                    .ok_or("Choose an award or redemption to reverse.")?;
                let source = self
                    .transactions
                    .get(original)
                    .ok_or("That transaction was not found.")?;
                let kind = match source.kind {
                    Kind::Award => Kind::AwardReversal,
                    Kind::Redemption => Kind::RedemptionReversal,
                    _ => return Err("Only awards and redemptions can be reversed here."),
                };
                if self.transactions[original + 1..]
                    .iter()
                    .any(|tx| tx.original == Some(original))
                {
                    return Err("That transaction was already reversed.");
                }
                self.transactions.push(Transaction {
                    member: source.member.clone(),
                    amount: -source.amount,
                    kind,
                    at: now,
                    occurrence: String::new(),
                    original: Some(original),
                    redemption: None,
                    qualifies: source.qualifies,
                    reason: None,
                });
            }
        }
        self.update_family_goal();
        self.rewards_edited();
        Ok(())
    }

    fn clear_invalid_goals(&mut self) {
        self.rewards.goals.retain(|member, goal| {
            self.rewards
                .catalog
                .iter()
                .any(|reward| &reward.id == goal && reward.allows(member))
        });
    }
}

fn positive(value: Option<i64>) -> Result<u32, &'static str> {
    value
        .and_then(|value| u32::try_from(value).ok())
        .filter(|value| *value > 0)
        .ok_or("Enter a positive whole number of stars.")
}

fn optional_text(value: &str, limit: usize) -> Result<Option<String>, &'static str> {
    if value.trim().is_empty() {
        return Ok(None);
    }
    title(value, limit).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chores::{Definition, Member, Repeat, Store};
    use chrono::TimeZone;
    use serde_json::{Value, json};

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 7, 16, 0, 0).unwrap()
    }

    fn household() -> Household {
        let mut data = Household::default();
        data.set_options(true, true, true);
        data.members = ["Lucy", "Julia", "Charlie", "Avery"]
            .into_iter()
            .map(|name| Member {
                id: name.to_lowercase(),
                name: name.into(),
                color: "#9671b0".into(),
            })
            .collect();
        data
    }

    fn edit(data: &mut Household, form: Value) -> Result<(), &'static str> {
        data.administer_rewards(serde_json::from_value(form).unwrap(), now())
    }

    fn command(data: &mut Household, form: Value) -> Result<bool, &'static str> {
        data.reward_command(serde_json::from_value(form).unwrap(), now())
    }

    fn balance(data: &Household, index: usize) -> i64 {
        data.member_views()[index].balance.unwrap()
    }

    fn reward(data: &mut Household, name: &str, cost: u32, eligible: Option<&str>) -> String {
        edit(data, json!({ "action": "reward", "title": name, "emoji": "🍦",
            "value": cost, "enabled": "1",
            "eligibility": if eligible.is_some() { "specific" } else { "everyone" },
            "eligible": serde_json::to_string(&eligible.into_iter().collect::<Vec<_>>()).unwrap()
        })).unwrap();
        data.rewards.catalog.last().unwrap().id.clone()
    }

    fn redeem(data: &mut Household, reward: &str, request: &str, cost: u32) -> Value {
        let version = data
            .transactions
            .iter()
            .rposition(|tx| tx.member == "lucy")
            .map_or(0, |index| index + 1);
        json!({ "action": "redeem", "reward": reward, "member": "lucy", "request": request,
            "version": version, "cost": cost })
    }

    #[test]
    fn reward_spending_and_goals_survive_retries_reversals_edits_and_restarts() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("chores.json");
        let mut store = Store::open(path.clone()).unwrap();
        store.data = household();
        let data = &mut store.data;
        let ice_cream = reward(data, "Ice cream outing", 15, Some("lucy"));
        let movie = reward(data, "Pick the movie", 5, None);
        assert!(
            command(
                data,
                json!({"action":"select_goal","member":"julia","reward":ice_cream})
            )
            .is_err()
        );
        assert!(
            command(
                data,
                json!({"action":"select_goal","member":"lucy","reward":ice_cream})
            )
            .unwrap()
        );
        let too_expensive = redeem(data, &ice_cream, "insufficient-0001", 15);
        assert!(command(data, too_expensive).is_err());
        assert_eq!(balance(data, 0), 0);

        edit(data, json!({"action":"award","member":"lucy","value":30})).unwrap();
        assert_eq!(data.reward_goals().unwrap().personal[0].balance, 30);
        let spend = redeem(data, &movie, "movie-spend-0001", 5);
        let another_device = redeem(data, &movie, "other-client-001", 5);
        assert!(command(data, spend.clone()).unwrap());
        assert!(!command(data, spend.clone()).unwrap());
        assert!(command(data, another_device).is_err());
        assert_eq!(balance(data, 0), 25);
        assert_eq!(data.reward_goals().unwrap().personal[0].balance, 25);
        let repeat = redeem(data, &movie, "repeat-movie-001", 5);
        assert!(command(data, repeat).unwrap());
        assert_eq!(balance(data, 0), 20);
        let goal_spend = redeem(data, &ice_cream, "goal-redeemed-01", 15);
        assert!(command(data, goal_spend).unwrap());
        assert!(data.rewards.goals.is_empty());
        assert_eq!(balance(data, 0), 5);
        command(
            data,
            json!({"action":"select_goal","member":"lucy","reward":ice_cream}),
        )
        .unwrap();
        edit(
            data,
            json!({"action":"reward","id":ice_cream,"title":"Frozen yogurt","value":18,
            "eligible":"[\"lucy\"]","eligibility":"specific","enabled":"1"}),
        )
        .unwrap();
        assert_eq!(
            data.reward_goals().unwrap().personal[0].reward.title,
            "Frozen yogurt"
        );
        assert_eq!(data.reward_goals().unwrap().personal[0].reward.cost, 18);
        edit(data, json!({"action":"reward","id":movie,"title":"Family film","value":8,"eligibility":"everyone","enabled":"1"})).unwrap();

        store.persist().unwrap().sync_all().unwrap();
        let mut reopened = Store::open(path).unwrap();
        let data = &mut reopened.data;
        assert_eq!(data.rewards.goals["lucy"], ice_cream);
        assert!(!command(data, spend).unwrap());
        let historical = data.transactions[1].redemption.as_ref().unwrap();
        assert_eq!((&*historical.title, historical.cost), ("Pick the movie", 5));
        edit(data, json!({"action":"reverse","original":1})).unwrap();
        assert!(edit(data, json!({"action":"reverse","original":1})).is_err());
        assert_eq!(balance(data, 0), 10);
        assert!(command(data, json!({"action":"clear_goal","member":"lucy"})).unwrap());
        command(
            data,
            json!({"action":"select_goal","member":"lucy","reward":ice_cream}),
        )
        .unwrap();
        edit(
            data,
            json!({"action":"reward","id":ice_cream,"title":"Frozen yogurt","value":18,
            "eligibility":"specific","eligible":"[\"julia\"]","enabled":"1"}),
        )
        .unwrap();
        assert!(data.rewards.goals.is_empty());

        command(
            data,
            json!({"action":"select_goal","member":"lucy","reward":movie}),
        )
        .unwrap();
        edit(data, json!({"action":"reward","id":movie,"title":"Family film","value":8,"eligibility":"everyone"})).unwrap();
        assert!(data.rewards.goals.is_empty());
        edit(data, json!({"action":"reward","id":movie,"title":"Family film","value":8,"eligibility":"everyone","enabled":"1"})).unwrap();
        command(
            data,
            json!({"action":"select_goal","member":"lucy","reward":movie}),
        )
        .unwrap();
        edit(data, json!({"action":"remove_reward","id":movie})).unwrap();
        assert!(data.rewards.goals.is_empty());
    }

    fn chore(data: &mut Household, name: &str, member: &str, action: &str) {
        let instant = now().with_timezone(&Local);
        let entries = data.view(instant.date_naive()).unwrap().entries;
        let entry = entries.iter().find(|entry| entry.title == name).unwrap();
        data.act(
            serde_json::from_value(json!({"action": action, "member": member,
            "occurrence": entry.id, "version": entry.version}))
            .unwrap(),
            instant,
        )
        .unwrap();
    }

    #[test]
    fn removing_stars_from_a_family_goal_stops_at_zero() {
        let mut data = household();
        let removal = json!({
            "action": "remove_stars", "member": "lucy", "value": 8,
            "remove_from_family_goal": "1"
        });
        assert!(edit(&mut data, removal.clone()).is_err());
        assert!(data.transactions.is_empty());

        edit(
            &mut data,
            json!({"action":"save_family","title":"Family outing","value":10}),
        )
        .unwrap();
        edit(
            &mut data,
            json!({"action":"award","member":"lucy","value":5}),
        )
        .unwrap();
        edit(&mut data, removal.clone()).unwrap();
        assert_eq!(balance(&data, 0), -3);
        assert_eq!(data.family_view().unwrap().earned, 0);

        edit(
            &mut data,
            json!({"action":"award","member":"julia","value":2}),
        )
        .unwrap();
        assert_eq!(data.family_view().unwrap().earned, 2);
        edit(
            &mut data,
            json!({"action":"award","member":"julia","value":8}),
        )
        .unwrap();
        assert!(data.family_view().unwrap().achieved);
        assert!(edit(&mut data, removal).is_err());
        assert_eq!(balance(&data, 0), -3);
        assert_eq!(data.family_view().unwrap().earned, 10);
    }

    #[test]
    fn family_goal_uses_ledger_boundary_and_remains_achieved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("chores.json");
        let mut store = Store::open(path.clone()).unwrap();
        store.data = household();
        let data = &mut store.data;
        for (name, member, stars) in [
            ("Legacy chore", "lucy", 6),
            ("Set table", "lucy", 5),
            ("Wash dishes", "julia", 6),
        ] {
            data.definitions.push(Definition {
                id: name.into(),
                title: name.into(),
                assigned: Some(member.into()),
                repeat: Repeat::Daily,
                days: 0,
                stars,
                enabled: true,
            });
        }
        chore(data, "Legacy chore", "lucy", "complete");
        edit(data, json!({"action":"award","member":"lucy","value":4})).unwrap();
        let old_award = data.transactions.len() - 1;
        // Older household files have neither ledger references nor participation flags.
        let mut old = serde_json::to_value(&*data).unwrap();
        for record in old["records"].as_object_mut().unwrap().values_mut() {
            record["complete"].as_object_mut().unwrap().remove("award");
        }
        old["transactions"][0]
            .as_object_mut()
            .unwrap()
            .remove("qualifies");
        old["transactions"][old_award]["reason"] = json!("Helped carry groceries");
        old["transactions"][old_award]["qualifies"] = json!(false);
        *data = serde_json::from_value(old).unwrap();
        edit(data, json!({"action":"award","member":"lucy","value":3})).unwrap();
        let before_goal = data.transactions.len() - 1;
        edit(
            data,
            json!({"action":"save_family","title":"Family outing","value":50}),
        )
        .unwrap();
        assert_eq!(data.family_view().unwrap().earned, 0);
        assert!(data.rewards.catalog.is_empty());
        edit(data, json!({"action":"reverse","original":old_award})).unwrap();
        edit(data, json!({"action":"reverse","original":before_goal})).unwrap();
        assert_eq!(data.family_view().unwrap().earned, 0);
        chore(data, "Set table", "lucy", "complete");
        chore(data, "Wash dishes", "julia", "complete");
        assert_eq!((balance(data, 0), balance(data, 1)), (11, 6));
        edit(data, json!({"action":"award","member":"lucy","value":7})).unwrap();
        let award = data.transactions.len() - 1;
        edit(data, json!({"action":"award","member":"lucy","value":2})).unwrap();
        edit(
            data,
            json!({"action":"remove_stars","member":"lucy","value":10}),
        )
        .unwrap();
        assert_eq!(data.family_view().unwrap().earned, 20);
        let ice_cream = reward(data, "Ice cream", 10, None);
        let spend = redeem(data, &ice_cream, "family-spend-001", 10);
        command(data, spend).unwrap();
        assert_eq!(data.family_view().unwrap().earned, 20);
        chore(data, "Legacy chore", "lucy", "undo");
        assert_eq!(data.family_view().unwrap().earned, 20);
        assert_eq!(balance(data, 0), -6);
        let unaffordable = redeem(data, &ice_cream, "cannot-spend-001", 10);
        assert!(command(data, unaffordable).is_err());
        chore(data, "Wash dishes", "julia", "undo");
        assert_eq!(data.family_view().unwrap().earned, 14);
        edit(data, json!({"action":"reverse","original":award})).unwrap();
        assert!(edit(data, json!({"action":"reverse","original":award})).is_err());
        assert_eq!(data.family_view().unwrap().earned, 7);

        edit(
            data,
            json!({"action":"save_family","title":"Family movie","value":12}),
        )
        .unwrap();
        assert_eq!(data.family_view().unwrap().earned, 7);
        edit(
            data,
            json!({"action":"replace_family","title":"Ice cream outing","value":6}),
        )
        .unwrap();
        assert_eq!(data.family_view().unwrap().earned, 0);
        chore(data, "Set table", "lucy", "undo");
        assert_eq!(data.family_view().unwrap().earned, 0);
        chore(data, "Wash dishes", "julia", "complete");
        assert!(data.family_view().unwrap().achieved);
        chore(data, "Wash dishes", "julia", "undo");
        assert_eq!(balance(data, 1), 0);
        assert_eq!(data.family_view().unwrap().earned, 6);
        assert!(data.family_view().unwrap().achieved);
        edit(data, json!({"action":"award","member":"lucy","value":5})).unwrap();
        let latest_award = data.transactions.len() - 1;
        edit(data, json!({"action":"reverse","original":latest_award})).unwrap();
        assert_eq!(data.family_view().unwrap().earned, 6);
        data.set_options(true, true, false);
        assert!(data.rewards_view(now().date_naive()).is_none());
        data.set_options(true, false, true);
        assert!(data.reward_goals().is_none());
        data.set_options(true, true, true);
        store.persist().unwrap().sync_all().unwrap();
        let reopened = Store::open(path).unwrap();
        assert!(reopened.data.family_view().unwrap().achieved);
        assert_eq!(reopened.data.family_view().unwrap().earned, 6);
        assert_eq!(
            reopened.data.transactions[old_award].reason.as_deref(),
            Some("Helped carry groceries")
        );
    }
}
