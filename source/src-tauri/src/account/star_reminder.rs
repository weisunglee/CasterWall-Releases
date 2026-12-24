use super::{about_project_url, registry, Bridge, PlayerPreferences};
use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{io::ErrorKind, path::Path};

const KEY: &str = "star_reminder";
const WEEK: i32 = 7;
const USAGE_DAYS: usize = 5;

#[derive(Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
struct Reminder {
    disabled: bool,
    used_days: Vec<i32>,
    snoozed_on: Option<i32>,
    recovery_on: Option<i32>,
}

impl Reminder {
    fn read(value: Option<&Value>) -> Self {
        let valid = |day| NaiveDate::from_num_days_from_ce_opt(day).is_some();
        value
            .cloned()
            .and_then(|stored| serde_json::from_value::<Self>(stored).ok())
            .filter(|state| {
                state.used_days.len() <= USAGE_DAYS
                    && state
                        .used_days
                        .iter()
                        .enumerate()
                        .all(|(index, &day)| valid(day) && !state.used_days[..index].contains(&day))
                    && state.snoozed_on.is_none_or(valid)
                    && state.recovery_on.is_none_or(valid)
            })
            .unwrap_or_else(|| Self {
                disabled: value
                    .and_then(|stored| stored["disabled"].as_bool())
                    .unwrap_or(false),
                ..Self::default()
            })
    }

    fn apply(&mut self, action: Action, today: i32) {
        if matches!(action, Action::Use | Action::Open | Action::Close) {
            if self.used_days.len() < USAGE_DAYS && !self.used_days.contains(&today) {
                self.used_days.push(today);
            }
            self.recovery_on = if self.snoozed_on.is_some_and(|day| today < day) {
                let limit = today + WEEK;
                Some(self.recovery_on.map_or(limit, |day| day.min(limit)))
            } else {
                None
            };
        }
        match action {
            Action::Enable(enabled) => {
                if self.disabled && enabled {
                    self.snooze(today);
                }
                self.disabled = !enabled;
            }
            Action::Close | Action::Open if self.due(today) => self.snooze(today),
            _ => {}
        }
    }

    fn due(&self, today: i32) -> bool {
        !self.disabled
            && self.used_days.len() == USAGE_DAYS
            && self.snoozed_on.is_none_or(|day| {
                if today < day {
                    self.recovery_on.is_some_and(|recovery| today >= recovery)
                } else {
                    today >= day + WEEK
                }
            })
    }

    fn snooze(&mut self, today: i32) {
        if self.snoozed_on.is_some_and(|day| today < day) {
            self.recovery_on = Some(today + WEEK);
        } else {
            self.snoozed_on = Some(today);
            self.recovery_on = None;
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Action {
    Read,
    Use,
    Close,
    Open,
    Enable(bool),
}

fn preferences(file: &Path) -> Option<PlayerPreferences> {
    match file.symlink_metadata() {
        Ok(_) => crate::settings::read(file),
        Err(error) if error.kind() == ErrorKind::NotFound => Some(PlayerPreferences::default()),
        Err(_) => None,
    }
}

#[derive(Debug, PartialEq)]
enum Failure {
    Browser(&'static str),
    Save,
}

fn update(
    dir: Option<&Path>,
    action: Action,
    today: i32,
    open: impl FnOnce() -> Result<(), &'static str>,
) -> Result<Option<Reminder>, Failure> {
    if matches!(action, Action::Open) {
        open().map_err(Failure::Browser)?;
    }
    let file = dir.map(|dir| dir.join(crate::settings::PLAYER));
    let Some((file, mut prefs)) =
        file.and_then(|file| preferences(&file).map(|prefs| (file, prefs)))
    else {
        return if matches!(action, Action::Read | Action::Use) {
            Ok(None)
        } else {
            Err(Failure::Save)
        };
    };
    let mut state = Reminder::read(prefs.other.get(KEY));
    let before = state.clone();
    state.apply(action, today);
    if state != before {
        prefs.other.insert(KEY.into(), json!(state));
        crate::settings::write(&file, &prefs).map_err(|_| Failure::Save)?;
    }
    Ok(Some(state))
}

impl Bridge {
    pub(super) fn star_reminder(&self, action: Action) {
        let today = chrono::Local::now().num_days_from_ce();
        let result = update(
            self.writable_dir().as_deref().map(|path| path.as_path()),
            action,
            today,
            || {
                let url = about_project_url("opengithubsource", "").unwrap();
                crate::oauth::open_browser(url)
            },
        );
        let detail = match result {
            Err(Failure::Browser(error)) => {
                self.script(registry::notice_script(error, "star-reminder"));
                return;
            }
            Err(Failure::Save) => {
                self.script(registry::notice_script(
                    crate::locale::tr("Could not save the GitHub star reminder."),
                    "star-reminder",
                ));
                self.preferences_script(
                    "window.dispatchEvent(new Event('cw-settings-error'))".into(),
                );
                return;
            }
            Ok(Some(state)) => json!({"enabled":!state.disabled,"due":state.due(today)}),
            Ok(None) => json!({"enabled":true,"due":false}),
        };
        let script = format!(
            "window.dispatchEvent(new CustomEvent('cw-star-reminder',{{detail:{detail}}}))"
        );
        self.script(script.clone());
        self.preferences_script(script);
    }
}

pub(super) fn preserve(before: &PlayerPreferences, next: &mut PlayerPreferences) {
    next.other.remove(KEY);
    if let Some(value) = before.other.get(KEY) {
        next.other.insert(KEY.into(), value.clone());
    }
}


