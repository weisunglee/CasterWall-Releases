use super::{Line, Source};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Clone, Serialize, Deserialize, Default)]
pub(crate) struct Notice {
    kind: String,
    pub(crate) anonymous: bool,
    color: Option<String>,
    tier: Option<u8>,
    prime: bool,
    months: Option<u64>,
    recipient: Option<String>,
    total: Option<u64>,
    cumulative: Option<u64>,
    batch: Option<String>,
    streak: Option<u64>,
    points: Option<u64>,
    system: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reward: Option<crate::raid_watch::Reward>,
}

impl Notice {
    pub(super) fn redemption(reward: crate::raid_watch::Reward) -> Self {
        Self {
            kind: "redemption".into(),
            reward: Some(reward),
            ..Self::default()
        }
    }
}

fn label(value: &Value) -> Option<String> {
    let text = value.as_str()?.trim();
    (!text.is_empty() && text.len() <= 2048 && !text.chars().any(char::is_control))
        .then(|| text.into())
}

fn positive(value: &Value) -> Option<u64> {
    value.as_u64().filter(|n| *n > 0 && *n <= u32::MAX as u64)
}

pub(super) fn event(event: &Value) -> Option<Line> {
    let raw = event["notice_type"].as_str()?;
    let kind = raw.strip_prefix("shared_chat_").unwrap_or(raw);
    let detail = &event[raw];
    let anonymous = event["chatter_is_anonymous"] == true
        || event["chatter_user_name"]
            .as_str()
            .is_some_and(|s| s.eq_ignore_ascii_case("ananonymousgifter"))
        || event["chatter_user_login"]
            .as_str()
            .is_some_and(|s| s.eq_ignore_ascii_case("ananonymousgifter"))
        || event["chatter_user_id"] == "274598607";
    let gift = matches!(kind, "sub_gift" | "community_sub_gift");
    let structured = matches!(kind, "announcement" | "sub" | "resub" | "watch_streak") || gift;
    let system = (!structured && !anonymous && detail["gifter_is_anonymous"] != true)
        .then(|| label(&event["system_message"]))
        .flatten();
    let known = matches!(
        kind,
        "gift_paid_upgrade"
            | "prime_paid_upgrade"
            | "raid"
            | "unraid"
            | "pay_it_forward"
            | "bits_badge_tier"
            | "charity_donation"
            | "modiversary"
            | "gifted_drops_summary"
            | "ritual"
            | "rewardgift"
            | "extendsub"
    );
    if !structured && !known && system.is_none() {
        return None;
    }
    let mut line = Line::guest(
        event["message_id"].as_str().filter(|s| !s.is_empty())?,
        "",
        "",
        "",
        "",
        "",
    );
    line.source = Source::from_event(event);
    if !anonymous {
        line.author = label(&event["chatter_user_name"])
            .or_else(|| label(&event["chatter_user_login"]))
            .unwrap_or_default();
        line.user = label(&event["chatter_user_id"]).unwrap_or_default();
        line.author_login = label(&event["chatter_user_login"]).unwrap_or_default();
        line.color = super::chat_color(&event["color"]);
        line.set_badges(&event["badges"]);
        if structured || known {
            line.text = event["message"]["text"].as_str().unwrap_or_default().into();
            line.fragments = crate::chat_media::fragments(&event["message"]);
        }
    }
    line.notice = Some(Notice {
        reward: None,
        kind: if structured || known {
            kind.into()
        } else {
            "unknown".into()
        },
        anonymous,
        color: label(&detail["color"])
            .map(|c| c.to_ascii_lowercase())
            .filter(|c| {
                matches!(
                    c.as_str(),
                    "blue" | "green" | "purple" | "orange" | "primary"
                )
            }),
        tier: match detail["sub_tier"].as_str() {
            Some("1000") => Some(1),
            Some("2000") => Some(2),
            Some("3000") => Some(3),
            _ => None,
        },
        prime: detail["is_prime"] == true,
        months: positive(&detail["cumulative_months"])
            .or_else(|| positive(&detail["duration_months"])),
        recipient: label(&detail["recipient_user_name"])
            .or_else(|| label(&detail["recipient_user_login"])),
        total: positive(&detail["total"]),
        cumulative: if anonymous {
            None
        } else {
            positive(&detail["cumulative_total"])
        },
        batch: match kind {
            "sub_gift" => label(&detail["community_gift_id"]),
            "community_sub_gift" => label(&detail["id"]),
            _ => None,
        },
        streak: positive(&detail["streak_count"]),
        points: detail["channel_points_awarded"]
            .as_u64()
            .filter(|v| *v <= u32::MAX as u64),
        system,
    });
    Some(line)
}

fn unescape(value: &str) -> String {
    let mut chars = value.chars();
    let mut out = String::new();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        if let Some(next) = chars.next() {
            out.push(match next {
                's' | 'r' | 'n' => ' ',
                ':' => ';',
                other => other,
            });
        }
    }
    out
}

pub(crate) fn irc<'a>(tag: impl Fn(&str) -> Option<&'a str>, text: Option<&str>) -> Option<Line> {
    let raw = match tag("msg-id")? {
        "sharedchatnotice" => tag("source-msg-id").unwrap_or("unknown"),
        id => id,
    };
    let kind = match raw {
        "subgift" | "anonsubgift" => "sub_gift",
        "submysterygift" | "anonsubmysterygift" => "community_sub_gift",
        "viewermilestone" if tag("msg-param-category") == Some("watch-streak") => "watch_streak",
        "giftpaidupgrade" | "anongiftpaidupgrade" => "gift_paid_upgrade",
        "primepaidupgrade" => "prime_paid_upgrade",
        "standardpayforward" | "communitypayforward" => "pay_it_forward",
        "bitsbadgetier" => "bits_badge_tier",
        id => id,
    };
    let number = |name: &str| tag(name)?.parse::<u32>().ok();
    let anonymous_gift = matches!(tag("msg-param-anon-gift"), Some("true" | "1"));
    let anonymous = matches!(raw, "anonsubgift" | "anonsubmysterygift")
        || anonymous_gift && matches!(kind, "sub_gift" | "community_sub_gift");
    let batch = tag("msg-param-origin-id").filter(|id| !id.is_empty() && *id != "0");
    let detail = json!({
        "color":tag("msg-param-color"),"sub_tier":tag("msg-param-sub-plan"),
        "is_prime":tag("msg-param-sub-plan")==Some("Prime"),
        "recipient_user_name":tag("msg-param-recipient-display-name").map(unescape),
        "recipient_user_login":tag("msg-param-recipient-user-name"),
        "cumulative_months":number("msg-param-cumulative-months"),
        "duration_months":number("msg-param-gift-months"),
        "total":number("msg-param-mass-gift-count"),"cumulative_total":number("msg-param-sender-count"),
        "community_gift_id":batch,"id":batch,
        "streak_count":number("msg-param-value"),"channel_points_awarded":number("msg-param-copoReward"),
        "gifter_is_anonymous":raw=="anongiftpaidupgrade" || anonymous_gift
    });
    let mut data = json!({
        "message_id":tag("id"),"notice_type":kind,"chatter_is_anonymous":anonymous,
        "chatter_user_id":tag("user-id"),"chatter_user_login":tag("login"),
        "chatter_user_name":tag("display-name").map(unescape),"color":tag("color"),
        "message":{"text":text},"system_message":tag("system-msg").map(unescape)
    });
    if matches!(
        kind,
        "sub"
            | "resub"
            | "sub_gift"
            | "community_sub_gift"
            | "announcement"
            | "watch_streak"
            | "gift_paid_upgrade"
            | "pay_it_forward"
    ) {
        data[kind] = detail;
    }
    event(&data)
}


