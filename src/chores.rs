use std::{collections::BTreeMap, fs::File, io, path::PathBuf};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Datelike, Local, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

use crate::{
    calendar::{hex_color, week_start},
    config_file,
};

pub const WEEKDAYS: [(&str, &str); 7] = [
    ("sun", "Sun"),
    ("mon", "Mon"),
    ("tue", "Tue"),
    ("wed", "Wed"),
    ("thu", "Thu"),
    ("fri", "Fri"),
    ("sat", "Sat"),
];

#[derive(Clone)]
pub struct Store {
    path: PathBuf,
    pub data: Household,
}

impl Store {
    pub fn open(path: PathBuf) -> io::Result<Self> {
        Ok(Self {
            data: config_file::read(&path)?,
            path,
        })
    }

    pub fn persist(&mut self) -> io::Result<File> {
        self.data.revision += 1;
        config_file::save(&self.path, &self.data)
    }
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Household {
    pub enabled: bool,
    // Preserve the legacy preference until a per-view sidebar preference is saved.
    #[serde(rename = "sidebar", skip_serializing_if = "std::ops::Not::not")]
    pub legacy_sidebar: bool,
    pub stars: bool,
    pub rewards: crate::rewards::Settings,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_pin: Option<crate::household::ParentPin>,
    pub members: Vec<Member>,
    pub definitions: Vec<Definition>,
    records: BTreeMap<String, Record>,
    pub(crate) transactions: Vec<Transaction>,
    revision: u64,
    rules_revision: u64,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Member {
    pub id: String,
    pub name: String,
    pub color: String,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Definition {
    pub id: String,
    pub title: String,
    pub assigned: Option<String>,
    pub repeat: Repeat,
    pub days: u8,
    pub stars: u32,
    pub enabled: bool,
}

#[derive(Clone, Copy, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Repeat {
    #[default]
    Once,
    Daily,
    Selected,
    Weekly,
}

impl Repeat {
    pub const ALL: [Self; 4] = [Self::Once, Self::Daily, Self::Selected, Self::Weekly];

    pub fn key(self) -> &'static str {
        match self {
            Self::Once => "once",
            Self::Daily => "daily",
            Self::Selected => "selected",
            Self::Weekly => "weekly",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Once => "One-time",
            Self::Daily => "Daily",
            Self::Selected => "Selected days",
            Self::Weekly => "Weekly",
        }
    }
}

impl Definition {
    fn occurrence(&self, today: NaiveDate) -> Option<String> {
        if !self.enabled {
            return None;
        }
        let period = match self.repeat {
            Repeat::Once => "once".into(),
            Repeat::Daily => format!("day-{today}"),
            Repeat::Selected if self.days & (1 << today.weekday().num_days_from_sunday()) != 0 => {
                format!("day-{today}")
            }
            Repeat::Selected => return None,
            Repeat::Weekly => format!("week-{}", week_start(today)),
        };
        Some(format!("{}:{period}", self.id))
    }
}

#[derive(Clone, Default, Deserialize, Serialize)]
struct Record {
    claim: Option<String>,
    complete: Option<Completion>,
    version: u64,
}

#[derive(Clone, Deserialize, Serialize)]
struct Completion {
    member: String,
    day: NaiveDate,
    awarded: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    award: Option<usize>,
}

#[derive(Clone, Deserialize, Serialize)]
pub(crate) struct Transaction {
    pub member: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub occurrence: String,
    pub amount: i64,
    pub kind: TransactionKind,
    pub at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original: Option<usize>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub qualifies: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redemption: Option<crate::rewards::Redemption>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum TransactionKind {
    Completion,
    Undo,
    Award,
    AwardReversal,
    Redemption,
    RedemptionReversal,
    Adjustment,
}

#[derive(Clone, Serialize)]
pub struct View {
    pub version: String,
    pub stars: bool,
    pub members: Vec<MemberView>,
    pub entries: Vec<Entry>,
}

#[derive(Clone, Serialize)]
pub struct MemberView {
    #[serde(flatten)]
    pub member: Member,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub balance: Option<i64>,
}

#[derive(Clone, Serialize)]
pub struct Entry {
    pub id: String,
    pub title: String,
    pub owner: Option<String>,
    pub claimed: bool,
    pub done: bool,
    pub repeat: Repeat,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stars: Option<u32>,
    pub version: String,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Claim,
    Release,
    Complete,
    Undo,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Command {
    action: Action,
    member: String,
    occurrence: String,
    version: String,
}

impl Household {
    pub fn available(&self) -> bool {
        self.enabled && !self.members.is_empty()
    }

    pub fn tag(&self, today: NaiveDate) -> String {
        format!("{}:{today}", self.revision)
    }

    pub fn view(&self, today: NaiveDate) -> Option<View> {
        if !self.enabled {
            return None;
        }
        if self.members.is_empty() {
            return Some(View {
                version: self.tag(today),
                stars: self.stars,
                members: Vec::new(),
                entries: Vec::new(),
            });
        }
        let members = self.member_views();
        let entries = self
            .definitions
            .iter()
            .filter_map(|definition| {
                let id = definition.occurrence(today)?;
                self.entry(definition, id, today)
            })
            .collect();
        Some(View {
            version: self.tag(today),
            stars: self.stars,
            members,
            entries,
        })
    }

    pub(crate) fn member_views(&self) -> Vec<MemberView> {
        let mut balances = BTreeMap::new();
        if self.stars {
            for transaction in &self.transactions {
                *balances.entry(transaction.member.as_str()).or_insert(0_i64) += transaction.amount;
            }
        }
        self.members
            .iter()
            .cloned()
            .map(|member| MemberView {
                balance: self
                    .stars
                    .then(|| balances.get(member.id.as_str()).copied().unwrap_or(0)),
                member,
            })
            .collect()
    }

    fn entry(&self, definition: &Definition, id: String, today: NaiveDate) -> Option<Entry> {
        let record = self.records.get(&id);
        let completion = record.and_then(|record| record.complete.as_ref());
        if definition.repeat == Repeat::Once && completion.is_some_and(|done| done.day != today) {
            return None;
        }
        let claim = record.and_then(|record| record.claim.as_ref());
        let owner = completion
            .map(|done| &done.member)
            .or(definition.assigned.as_ref())
            .or(claim);
        if owner.is_some_and(|id| !self.members.iter().any(|member| &member.id == id)) {
            return None;
        }
        Some(Entry {
            id,
            title: definition.title.clone(),
            owner: owner.cloned(),
            claimed: definition.assigned.is_none() && claim.is_some(),
            done: completion.is_some(),
            repeat: definition.repeat,
            stars: (self.stars && definition.stars > 0).then_some(definition.stars),
            version: format!(
                "{}:{}",
                self.rules_revision,
                record.map_or(0, |record| record.version),
            ),
        })
    }

    pub fn act(&mut self, command: Command, now: DateTime<Local>) -> Result<(), &'static str> {
        if !self.available()
            || !self
                .members
                .iter()
                .any(|member| member.id == command.member)
        {
            return Err("Choose an active household member.");
        }
        let conflict = "This chore changed. Review the updated list and try again.";
        let today = now.date_naive();
        let (definition_id, _) = command.occurrence.split_once(':').ok_or(conflict)?;
        let definition = self
            .definitions
            .iter()
            .find(|def| def.id == definition_id)
            .ok_or(conflict)?;
        if definition.occurrence(today).as_ref() != Some(&command.occurrence) {
            return Err(conflict);
        }
        let entry = self
            .entry(definition, command.occurrence.clone(), today)
            .ok_or(conflict)?;
        if entry.version != command.version {
            return Err(conflict);
        }
        let is_owner = entry.owner.as_ref() == Some(&command.member);
        let record = self.records.entry(command.occurrence.clone()).or_default();
        let transaction = match command.action {
            Action::Claim if entry.owner.is_none() && !entry.done => {
                record.claim = Some(command.member.clone());
                None
            }
            Action::Release if is_owner && entry.claimed && !entry.done => {
                record.claim = None;
                None
            }
            Action::Complete if is_owner && !entry.done => {
                let awarded = if self.stars { definition.stars } else { 0 };
                record.complete = Some(Completion {
                    member: command.member.clone(),
                    day: today,
                    awarded,
                    award: Some(self.transactions.len()),
                });
                Some((
                    TransactionKind::Completion,
                    i64::from(awarded),
                    None,
                    awarded > 0,
                ))
            }
            Action::Undo if is_owner && entry.done => {
                let completion = record.complete.take().ok_or(conflict)?;
                Some((
                    TransactionKind::Undo,
                    -i64::from(completion.awarded),
                    completion.award,
                    completion.award.is_some() && completion.awarded > 0,
                ))
            }
            _ => return Err(conflict),
        };
        record.version += 1;
        if let Some((kind, amount, original, qualifies)) = transaction {
            self.transactions.push(Transaction {
                member: command.member,
                occurrence: command.occurrence,
                amount,
                kind,
                at: now.to_utc(),
                original,
                qualifies,
                redemption: None,
                reason: None,
            });
            self.update_family_goal();
        }
        Ok(())
    }

    pub fn set_options(&mut self, enabled: bool, stars: bool, rewards: bool) {
        self.enabled = enabled;
        self.stars = stars;
        self.rewards.enabled = rewards;
        self.rules_revision += 1;
    }

    pub fn editor_tag(&self) -> String {
        format!("\"{}\"", self.rules_revision)
    }

    pub(crate) fn rewards_edited(&mut self) {
        self.rules_revision += 1;
    }

    pub fn administer(&mut self, form: Admin) -> Result<(), &'static str> {
        match form.action {
            AdminAction::Member => {
                let name = title(&form.title, 60)?;
                let color = hex_color(&form.color).ok_or("Choose a member color.")?;
                if form.id.is_empty() {
                    self.members.push(Member {
                        id: new_id()?,
                        name,
                        color,
                    });
                } else {
                    let member = self
                        .members
                        .iter_mut()
                        .find(|member| member.id == form.id)
                        .ok_or("Member not found.")?;
                    member.name = name;
                    member.color = color;
                }
            }
            AdminAction::MemberUp | AdminAction::MemberDown | AdminAction::RemoveMember => {
                let index = self
                    .members
                    .iter()
                    .position(|member| member.id == form.id)
                    .ok_or("Member not found.")?;
                match form.action {
                    AdminAction::MemberUp => self.members.swap(index, index.saturating_sub(1)),
                    AdminAction::MemberDown => {
                        let next = (index + 1).min(self.members.len() - 1);
                        self.members.swap(index, next);
                    }
                    _ => {
                        self.members.remove(index);
                        self.rewards.goals.remove(&form.id);
                        for reward in &mut self.rewards.catalog {
                            if let Some(members) = &mut reward.eligible {
                                members.retain(|id| id != &form.id);
                            }
                        }
                        for def in &mut self.definitions {
                            if def.assigned.as_ref() == Some(&form.id) {
                                def.assigned = None;
                            }
                        }
                        for record in self.records.values_mut() {
                            if record.claim.as_ref() == Some(&form.id) && record.complete.is_none()
                            {
                                record.claim = None;
                                record.version += 1;
                            }
                        }
                    }
                }
            }
            AdminAction::Chore => {
                let title = title(&form.title, 120)?;
                let assigned = (!form.assigned.is_empty()).then_some(form.assigned);
                if assigned
                    .as_ref()
                    .is_some_and(|id| !self.members.iter().any(|member| &member.id == id))
                {
                    return Err("Choose a household member or Anyone.");
                }
                let days = [
                    form.sun, form.mon, form.tue, form.wed, form.thu, form.fri, form.sat,
                ]
                .into_iter()
                .enumerate()
                .fold(0, |mask, (i, day)| mask | (u8::from(day.is_some()) << i));
                if form.repeat == Repeat::Selected && days == 0 {
                    return Err("Choose at least one weekday.");
                }
                let enabled = form.chore_enabled.is_some();
                let stars = if self.stars { form.value } else { None };
                if form.id.is_empty() {
                    self.definitions.push(Definition {
                        id: new_id()?,
                        title,
                        assigned,
                        repeat: form.repeat,
                        days,
                        stars: stars.unwrap_or(0),
                        enabled,
                    });
                } else {
                    let def = self
                        .definitions
                        .iter_mut()
                        .find(|def| def.id == form.id)
                        .ok_or("Chore not found.")?;
                    if def.assigned != assigned {
                        let prefix = format!("{}:", def.id);
                        for (id, record) in self.records.range_mut(prefix.clone()..) {
                            if !id.starts_with(&prefix) {
                                break;
                            }
                            if record.claim.is_some() && record.complete.is_none() {
                                record.claim = None;
                                record.version += 1;
                            }
                        }
                    }
                    *def = Definition {
                        id: form.id,
                        title,
                        assigned,
                        repeat: form.repeat,
                        days,
                        stars: stars.unwrap_or(def.stars),
                        enabled,
                    };
                }
            }
            AdminAction::RemoveChore => {
                let index = self
                    .definitions
                    .iter()
                    .position(|def| def.id == form.id)
                    .ok_or("Chore not found.")?;
                self.definitions.remove(index);
            }
        }
        // Settings changes can alter ownership or rewards without editing an occurrence.
        self.rules_revision += 1;
        Ok(())
    }
}

pub(crate) fn title(value: &str, limit: usize) -> Result<String, &'static str> {
    let value = value.trim();
    if value.is_empty() || value.chars().count() > limit || value.chars().any(char::is_control) {
        return Err("Enter a name on one line within the character limit.");
    }
    Ok(value.into())
}

pub(crate) fn new_id() -> Result<String, &'static str> {
    let mut bytes = [0; 12];
    getrandom::fill(&mut bytes).map_err(|_| "Could not create a household record.")?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum AdminAction {
    Member,
    MemberUp,
    MemberDown,
    RemoveMember,
    Chore,
    RemoveChore,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Admin {
    action: AdminAction,
    #[serde(default)]
    id: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    color: String,
    #[serde(default)]
    assigned: String,
    #[serde(default)]
    repeat: Repeat,
    value: Option<u32>,
    chore_enabled: Option<String>,
    sun: Option<String>,
    mon: Option<String>,
    tue: Option<String>,
    wed: Option<String>,
    thu: Option<String>,
    fri: Option<String>,
    sat: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Days, TimeZone};

    fn date(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, day).unwrap()
    }

    fn noon(day: u32) -> DateTime<Local> {
        let date = date(day);
        Local
            .from_local_datetime(&date.and_hms_opt(12, 0, 0).unwrap())
            .single()
            .unwrap()
    }

    fn definitions() -> Household {
        Household {
            enabled: true,
            stars: true,
            members: [("first", "Alex", "#c69824"), ("second", "Sam", "#9671b0")]
                .into_iter()
                .map(|(id, name, color)| Member {
                    id: id.into(),
                    name: name.into(),
                    color: color.into(),
                })
                .collect(),
            definitions: [
                ("bed", Some("first"), Repeat::Daily, 0),
                ("bag", Some("second"), Repeat::Selected, 0b0111110),
                ("week", None, Repeat::Weekly, 0),
                ("fold", None, Repeat::Once, 0),
            ]
            .into_iter()
            .map(|(id, assigned, repeat, days)| Definition {
                id: id.into(),
                title: id.into(),
                assigned: assigned.map(str::to_owned),
                repeat,
                days,
                stars: if id == "bed" { 0 } else { 5 },
                enabled: true,
            })
            .collect(),
            ..Household::default()
        }
    }

    fn entry(household: &Household, id: &str, day: u32) -> Entry {
        household
            .view(date(day))
            .unwrap()
            .entries
            .into_iter()
            .find(|entry| entry.id.starts_with(&format!("{id}:")))
            .unwrap()
    }

    fn command(entry: &Entry, member: &str, action: Action) -> Command {
        Command {
            action,
            member: member.into(),
            occurrence: entry.id.clone(),
            version: entry.version.clone(),
        }
    }

    #[test]
    fn current_periods_preserve_one_time_claims_without_accumulating_missed_occurrences() {
        let mut household = definitions();
        let saturday = date(5);
        let sunday = saturday + Days::new(1);
        let day = entry(&household, "bed", 5);
        let week = entry(&household, "week", 5);
        let once = entry(&household, "fold", 5);
        assert!(household.definitions[1].occurrence(saturday).is_none());
        assert!(household.definitions[1].occurrence(sunday).is_none());
        assert!(household.definitions[1].occurrence(date(7)).is_some());

        household
            .act(command(&day, "first", Action::Complete), noon(5))
            .unwrap();
        household
            .act(command(&week, "second", Action::Claim), noon(5))
            .unwrap();
        household
            .act(command(&once, "first", Action::Claim), noon(5))
            .unwrap();
        assert_eq!(
            household.view(saturday).unwrap().members[0].balance,
            Some(0)
        );
        assert!(
            household
                .act(command(&week, "second", Action::Complete), noon(6))
                .is_err()
        );

        let current_day = entry(&household, "bed", 12);
        assert_ne!(current_day.id, day.id);
        assert!(!current_day.done);
        assert_ne!(entry(&household, "week", 12).id, week.id);
        assert!(entry(&household, "week", 12).owner.is_none());
        let claimed_once = entry(&household, "fold", 12);
        assert_eq!(claimed_once.owner.as_deref(), Some("first"));
        household
            .act(command(&claimed_once, "first", Action::Release), noon(12))
            .unwrap();
        assert!(entry(&household, "fold", 12).owner.is_none());
        assert_eq!(household.view(date(12)).unwrap().entries.len(), 3);
    }

    #[test]
    fn settings_edits_invalidate_stale_chore_actions() {
        let mut household = definitions();
        let old = entry(&household, "bed", 3);
        let edit = serde_json::from_value(serde_json::json!({
            "action": "chore",
            "id": "bed",
            "title": "Make the bed",
            "assigned": "first",
            "repeat": "daily",
            "value": 2,
            "chore_enabled": "1",
        }))
        .unwrap();
        household.administer(edit).unwrap();

        assert!(
            household
                .act(command(&old, "first", Action::Complete), noon(3))
                .is_err()
        );
        assert!(household.transactions.is_empty());

        let current = entry(&household, "bed", 3);
        assert_eq!(current.stars, Some(2));
        household
            .act(command(&current, "first", Action::Complete), noon(3))
            .unwrap();
        assert_eq!(household.view(date(3)).unwrap().members[0].balance, Some(2));
    }

    #[test]
    fn awards_and_undos_are_atomic_with_history_and_use_the_original_value() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rustywall-chores.json");
        let mut store = Store::open(path.clone()).unwrap();
        store.data = definitions();
        let available = entry(&store.data, "fold", 3);
        store
            .data
            .act(command(&available, "first", Action::Claim), noon(3))
            .unwrap();
        assert!(
            store
                .data
                .act(command(&available, "second", Action::Claim), noon(3))
                .is_err()
        );
        assert!(store.data.transactions.is_empty());

        let claimed = entry(&store.data, "fold", 3);
        store
            .data
            .act(command(&claimed, "first", Action::Complete), noon(3))
            .unwrap();
        assert!(
            store
                .data
                .act(command(&claimed, "first", Action::Complete), noon(3))
                .is_err()
        );
        let completed = entry(&store.data, "fold", 3);
        assert!(
            store
                .data
                .act(command(&completed, "first", Action::Release), noon(3))
                .is_err()
        );
        store.data.definitions[3].stars = 8;
        store.persist().unwrap().sync_all().unwrap();
        let mut store = Store::open(path.clone()).unwrap();
        assert_eq!(
            store.data.view(date(3)).unwrap().members[0].balance,
            Some(5)
        );
        assert!(
            store
                .data
                .act(command(&completed, "first", Action::Undo), noon(4))
                .is_err()
        );
        assert!(
            store
                .data
                .view(date(4))
                .unwrap()
                .entries
                .iter()
                .all(|entry| entry.id != completed.id)
        );

        store.data.stars = false;
        assert!(
            store.data.view(date(3)).unwrap().members[0]
                .balance
                .is_none()
        );
        store
            .data
            .act(command(&completed, "first", Action::Undo), noon(3))
            .unwrap();
        assert!(
            store
                .data
                .act(command(&claimed, "first", Action::Complete), noon(3))
                .is_err()
        );
        store.data.stars = true;
        assert_eq!(
            store.data.view(date(3)).unwrap().members[0].balance,
            Some(0)
        );
        let restored = entry(&store.data, "fold", 3);
        store
            .data
            .act(command(&restored, "first", Action::Complete), noon(3))
            .unwrap();
        store.data.definitions[3].enabled = false;
        assert_eq!(
            store.data.view(date(12)).unwrap().members[0].balance,
            Some(8)
        );
        for (action, id) in [("remove_chore", "fold"), ("remove_member", "first")] {
            let edit =
                serde_json::from_value(serde_json::json!({ "action": action, "id": id })).unwrap();
            store.data.administer(edit).unwrap();
        }
        assert!(
            store
                .data
                .definitions
                .iter()
                .find(|def| def.id == "bed")
                .unwrap()
                .assigned
                .is_none()
        );
        store.persist().unwrap().sync_all().unwrap();

        let reopened = Store::open(path).unwrap();
        let amounts: Vec<_> = reopened
            .data
            .transactions
            .iter()
            .map(|transaction| transaction.amount)
            .collect();
        assert_eq!(amounts, [5, -5, 8]);
        assert!(
            reopened
                .data
                .records
                .get(&completed.id)
                .unwrap()
                .complete
                .is_some()
        );
    }
}
