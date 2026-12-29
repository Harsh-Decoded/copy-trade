//! The rules of mirroring on the Settings page (rule 22).

use domain::mirroring::{BadRule, IntradayStops, MirrorRules};
use domain::refusal::AfterRefusal;
use domain::rights::Permission;
use jiff::civil::Time;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use super::state::SavedRules;
use super::{Mirroring, store};
use crate::access::SessionId;
use crate::actions::{self, Action, ActionCode};
use crate::command::{Fields, same_version};
use crate::events::EngineEvent;
use crate::problem::Problem;
use crate::problems::Alerts;

/// As the form has them: what a person typed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RulesDraft {
    pub limit_percent: String,
    pub opening_orders: String,
    /// Seconds.
    pub entry_waits: String,
    /// Such as "15:14".
    pub mis_stop_nse_fo: String,
    pub mis_stop_bse_fo: String,
    pub mis_stop_nse_cash: String,
    pub mis_stop_bse_cash: String,
    pub shows_message: bool,
    pub plays_sound: bool,
    pub also_yellow: bool,
    /// What follows a refused order: "go_on", "stop_client" or "stop_all".
    pub after_refusal: String,
    /// The version the person saw; None when nobody has saved the rules yet.
    pub version: Option<i64>,
}

/// The rules as they are, and the ones the app starts with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RulesView {
    pub now: RulesDraft,
    pub usual: RulesDraft,
}

fn typed(rules: &SavedRules) -> RulesDraft {
    let time = |time: Time| time.strftime("%H:%M").to_string();
    let (mirror, stops) = (&rules.mirror, &rules.mirror.intraday_stops);
    RulesDraft {
        limit_percent: mirror.limit_percent.normalize().to_string(),
        opening_orders: mirror.opening_orders_a_minute.to_string(),
        entry_waits: mirror.entry_waits.as_secs().to_string(),
        mis_stop_nse_fo: time(stops.nse_fo),
        mis_stop_bse_fo: time(stops.bse_fo),
        mis_stop_nse_cash: time(stops.nse_cash),
        mis_stop_bse_cash: time(stops.bse_cash),
        shows_message: rules.alerts.shows_message,
        plays_sound: rules.alerts.plays_sound,
        also_yellow: rules.alerts.also_yellow,
        after_refusal: rules.after_refusal.code().to_owned(),
        version: rules.version,
    }
}

fn check(draft: &RulesDraft) -> Result<SavedRules, Problem> {
    let mut fields = Fields::default();
    let limit = draft.limit_percent.trim().parse::<Decimal>().map_err(|_| BadRule::LimitPercent);
    let limit = fields.check("limit_percent", limit.and_then(MirrorRules::check_limit_percent));
    let orders = draft.opening_orders.trim().parse().map_err(|_| BadRule::OpeningOrders);
    let orders = fields.check("opening_orders", orders.and_then(MirrorRules::check_opening_orders));
    let waits = draft.entry_waits.trim().parse().map_err(|_| BadRule::EntryWaits);
    let waits = fields.check("entry_waits", waits.and_then(MirrorRules::check_entry_waits));
    let mut stop = |field: &str, typed: &str| {
        let time = Time::strptime("%H:%M", typed.trim()).map_err(|_| BadRule::IntradayStop);
        fields.check(field, time.and_then(MirrorRules::check_intraday_stop))
    };
    let stops = (
        stop("mis_stop_nse_fo", &draft.mis_stop_nse_fo),
        stop("mis_stop_bse_fo", &draft.mis_stop_bse_fo),
        stop("mis_stop_nse_cash", &draft.mis_stop_nse_cash),
        stop("mis_stop_bse_cash", &draft.mis_stop_bse_cash),
    );
    let after = AfterRefusal::parse(&draft.after_refusal).ok_or("Choose what follows a refused order.");
    let after = fields.check("after_refusal", after);
    let (Some(limit_percent), Some(opening_orders_a_minute), Some(entry_waits)) = (limit, orders, waits) else {
        return Err(fields.problem());
    };
    let Some(after_refusal) = after else { return Err(fields.problem()) };
    let (Some(nse_fo), Some(bse_fo), Some(nse_cash), Some(bse_cash)) = stops else { return Err(fields.problem()) };
    let intraday_stops = IntradayStops { nse_fo, bse_fo, nse_cash, bse_cash };
    Ok(SavedRules {
        mirror: MirrorRules { limit_percent, opening_orders_a_minute, entry_waits, intraday_stops },
        after_refusal,
        alerts: Alerts {
            shows_message: draft.shows_message,
            plays_sound: draft.plays_sound,
            also_yellow: draft.also_yellow,
        },
        version: Some(draft.version.unwrap_or(0) + 1),
    })
}

/// Only what changed, so that the record says it at a glance.
fn differences(before: &RulesDraft, after: &RulesDraft) -> (serde_json::Value, serde_json::Value) {
    let (mut old, mut new) = (json!(before), json!(after));
    let same: Vec<String> = match (old.as_object(), new.as_object()) {
        (Some(old), Some(new)) => {
            old.keys().filter(|key| *key == "version" || old.get(*key) == new.get(*key)).cloned().collect()
        }
        _ => Vec::new(),
    };
    for value in [&mut old, &mut new] {
        if let Some(value) = value.as_object_mut() {
            value.retain(|key, _| !same.contains(key));
        }
    }
    (old, new)
}

impl Mirroring {
    pub async fn rules(&self, session: SessionId) -> Result<RulesView, Problem> {
        self.commands().access.allow(session, Permission::SeePages)?;
        let now = typed(&self.shared.state.lock().await.rules);
        Ok(RulesView { now, usual: typed(&SavedRules::default()) })
    }

    /// Counts from the next order on.
    pub async fn save_rules(&self, session: SessionId, draft: &RulesDraft) -> Result<(), Problem> {
        let commands = self.commands();
        let person = commands.gate(session, Permission::ChangeSettings, ActionCode::MirrorRulesChanged).await?;
        let mut state = self.shared.state.lock().await;
        same_version(state.rules.version, draft.version)?;
        let rules = check(draft)?;
        let (before, after) = differences(&typed(&state.rules), &typed(&rules));
        let now = commands.clock.now();
        let action = Action::done(now, (&person).into(), ActionCode::MirrorRulesChanged, "Settings", Uuid::new_v4())
            .values(Some(before), Some(after));
        let saved = async {
            let mut tx = commands.pool.begin().await?;
            store::save_rules(&mut tx, &rules, &person.user_id, now).await?;
            actions::save(&mut tx, &action).await?;
            tx.commit().await
        };
        saved.await.map_err(|e| commands.database_problem(&e))?;
        self.shared.problems.use_alerts(rules.alerts);
        state.rules = rules;
        drop(state);
        self.shared.changed();
        commands.bus.publish(EngineEvent::ActionsChanged);
        Ok(())
    }

    /// "Try it": the message and the sound as the form has them now, saved or not.
    pub fn try_alert(&self, session: SessionId, shows_message: bool, plays_sound: bool) -> Result<(), Problem> {
        self.commands().access.allow(session, Permission::ChangeSettings)?;
        let alerts = Alerts { shows_message, plays_sound, also_yellow: false };
        self.shared.problems.alert(alerts, "This is how a problem is told.".to_owned());
        Ok(())
    }
}
