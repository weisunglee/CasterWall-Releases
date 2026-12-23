use super::*;
use tokio::sync::OnceCell;
use tokio::task::JoinSet;

#[derive(Default)]
pub(super) struct Checks {
    pending: JoinSet<()>,
    channels: std::sync::Weak<OnceCell<Result<HashSet<String>>>>,
}

pub(super) fn can_read_blocks(session: &Session) -> bool {
    session
        .scopes
        .iter()
        .flatten()
        .any(|scope| scope == Feature::Block.scope() || scope == "user:read:blocked_users")
}

pub(super) async fn moderated(
    api: &Api,
    session: &Session,
    target: Option<&str>,
) -> Result<HashSet<String>> {
    tokio::time::timeout(Duration::from_secs(6), read_channels(api, session, target))
        .await
        .unwrap_or(Err(crate::locale::tr(
            "Checking moderation status timed out. Try again.",
        )))
}

async fn read_channels(
    api: &Api,
    session: &Session,
    target: Option<&str>,
) -> Result<HashSet<String>> {
    let mut channels = HashSet::new();
    let mut cursors = HashSet::new();
    let mut after = String::new();
    loop {
        let mut query = api
            .chat_request(session, Method::GET, "moderation/channels")
            .query(&[("user_id", session.user_id()), ("first", "100")]);
        if !after.is_empty() {
            query = query.query(&[("after", &after)]);
        }
        let page = read(query).await?;
        for row in page["data"].as_array().ok_or(LOOKUP)? {
            let channel = row["broadcaster_id"]
                .as_str()
                .filter(|value| id(value))
                .ok_or(LOOKUP)?;
            channels.insert(channel.to_owned());
            if target == Some(channel) {
                return Ok(channels);
            }
        }
        let cursor = &page["pagination"]["cursor"];
        if cursor.is_null() || cursor == "" {
            return Ok(channels);
        }
        after = cursor.as_str().ok_or(LOOKUP)?.to_owned();
        if !cursors.insert(after.clone()) {
            return Err(LOOKUP);
        }
    }
}

impl Access {
    pub(super) fn new(session: &Session, owner: bool, manager: bool) -> Self {
        let scopes = session.scopes.as_deref().unwrap_or_default();
        let has = |scope: &str| scopes.iter().any(|s| s == scope);
        Self {
            actor: session.user_id().into(),
            owner,
            manager,
            features: Feature::ALL
                .into_iter()
                .filter(|f| f.available(scopes) && (*f != Feature::Action || has("chat:read")))
                .collect(),
            ban: manager && has(oauth::BAN),
            delete: manager && has(oauth::DELETE),
            ..Default::default()
        }
    }
}

impl Chat {
    pub(super) fn permissions(&self, session: &Session, login: &str, channel: &str) -> Access {
        let owner = session.user_id() == channel;
        let mut access = Access::new(session, owner, owner);
        if owner {
            if let Some(raid) = self
                .raid
                .lock()
                .unwrap()
                .as_ref()
                .filter(|r| r.login == login && r.active())
            {
                access.options = raid.options();
            }
        }
        if can_read_blocks(session) && !self.operations.loaded {
            access.message =
                crate::locale::tr("The block list is not synced yet. It will retry automatically.")
                    .into();
        }
        access.role_pending = !owner && access.features.contains(&Feature::Check);
        access
    }

    pub(crate) fn reset_checks(&mut self) {
        self.operations.checks = Checks::default();
        if !self.operations.blocks.is_empty() {
            self.operations.blocks = Default::default();
            self.operations.block_attempt = None;
        }
    }

    pub(crate) fn query_access(
        &mut self,
        api: &Api,
        session: &Session,
        cmd: Command,
        emit: impl Fn(&Command, Result<Access>) + Send + 'static,
    ) {
        let Some((channel, room, _)) = self.rooms.get(&cmd.login) else {
            return emit(&cmd, Err(TARGET));
        };
        {
            let state = room.lock().unwrap();
            if state.phase != "ready"
                || channel != &cmd.broadcaster
                || state.actor != session.user_id()
                || !Arc::ptr_eq(&cmd.epoch, &state.access_epoch)
                || cmd.generation != state.access_epoch.load(Ordering::Acquire)
            {
                drop(state);
                return emit(&cmd, Err(TARGET));
            }
        }
        if !session.scopes.as_deref().is_some_and(oauth::chat_complete) {
            return emit(
                &cmd,
                Err(crate::locale::tr(
                    "Confirm Twitch chat authorization again.",
                )),
            );
        }
        let mut access = self.permissions(session, &cmd.login, channel);
        let checks = &mut self.operations.checks;
        while checks.pending.try_join_next().is_some() {}
        if !access.role_pending {
            return emit(&cmd, Ok(access));
        }
        if checks.pending.len() >= 256 {
            access.role_pending = false;
            access.role_error = Some(crate::locale::tr(
                "The moderation status check is busy. Try again later.",
            ));
            return emit(&cmd, Ok(access));
        }
        emit(&cmd, Ok(access.clone()));
        let sink = Arc::downgrade(room);
        let channels = checks.channels.upgrade().unwrap_or_default();
        checks.channels = Arc::downgrade(&channels);
        let api = api.clone();
        let session = session.socket_session();
        checks.pending.spawn(async move {
            let result = channels
                .get_or_init(|| moderated(&api, &session, None))
                .await;
            if cmd.epoch.load(Ordering::Acquire) != cmd.generation {
                return;
            }
            access.role_pending = false;
            match result {
                Ok(ids) => {
                    access.manager = ids.contains(&cmd.broadcaster);
                    if let Some(sink) = sink.upgrade() {
                        let mut room = sink.lock().unwrap();
                        room.delivery.manager = access.manager;
                        room.dirty = true;
                    }
                    access.ban = access.manager && access.features.contains(&Feature::Ban);
                    access.delete = access.manager && access.features.contains(&Feature::Delete);
                }
                Err(error) => {
                    access.role_error = Some(match *error {
                        DENIED => crate::locale::tr(
                            "Could not read the channels you moderate. Check Twitch authorization.",
                        ),
                        LOOKUP => crate::locale::tr(
                            "Could not load the list of channels you moderate. Try again.",
                        ),
                        other => crate::locale::tr(other),
                    })
                }
            }
            emit(&cmd, Ok(access));
        });
    }
}


