#[cfg(target_os = "macos")]
mod mac;
mod policy;
pub(super) mod view;
#[cfg(windows)]
mod windows;

use super::{data, surface, Bridge, Loaded, RUNTIME};
pub use policy::Permission;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};

fn active() -> impl Iterator<Item = (&'static Loaded, &'static Permission)> {
    RUNTIME
        .get()
        .into_iter()
        .flat_map(|r| &r.loaded)
        .filter_map(|p| {
            let rights = p.permissions.frame.as_ref()?;
            p.running()?.report().fault.is_none().then_some((p, rights))
        })
}

pub(crate) fn link_hosts() -> BTreeSet<&'static str> {
    active()
        .flat_map(|(_, rights)| rights.links.iter().map(|route| route.host.as_str()))
        .collect()
}

pub fn accepts_link(url: &str) -> bool {
    active().any(|(_, rights)| rights.parse(url).is_some())
}

pub fn enabled() -> bool {
    active().next().is_some()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Message {
    key: String,
    frame: Action,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
enum Action {
    Open {
        session: String,
    },
    Link {
        session: String,
        slot: u8,
        url: String,
        request: Option<String>,
    },
    #[cfg(target_os = "macos")]
    Browse {
        session: String,
        token: String,
        slot: u8,
    },
    Discard {
        session: String,
        token: String,
    },
    Place {
        session: String,
        positions: BTreeMap<String, u8>,
        locked: BTreeSet<String>,
    },
    Show {
        session: String,
        token: String,
        slot: u8,
        area: Option<view::Area>,
        muted: bool,
    },
    Close {
        session: String,
    },
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    slot: u8,
    id: String,
    start: u32,
    #[serde(default)]
    locked: bool,
}

struct Slot {
    owner: String,
    source: Saved,
    view: Option<view::Player>,
    placed: bool,
    autoplay_stopped: std::rc::Rc<std::cell::Cell<bool>>,
    position: std::rc::Rc<std::cell::Cell<Option<u32>>>,
    live: std::rc::Rc<std::cell::Cell<bool>>,
}

impl Slot {
    fn start(&self) -> u32 {
        if self.live.get() {
            0
        } else {
            self.position.get().unwrap_or(self.source.start)
        }
    }
}

struct Offer {
    owner: String,
    id: String,
    slot: u8,
    sent: Instant,
    request: Option<String>,
}

#[derive(Default)]
struct Wall {
    #[cfg(windows)]
    observer: Option<windows::Observation>,
    #[cfg(windows)]
    covered: bool,
    session: String,
    offers: BTreeMap<String, Offer>,
    slots: BTreeMap<String, Slot>,
}

thread_local! {
    static WALLS:RefCell<BTreeMap<u8,Wall>>=RefCell::new(BTreeMap::new());
}

fn emit(bridge: &Bridge, wall: u8, detail: Value) {
    bridge.wall_script(wall, surface::script("cw-frame", &detail))
}

fn valid_slot(slot: u8) -> bool {
    (1..=64).contains(&slot)
}

impl Wall {
    fn bound(&mut self, session: &str, token: &str, slot: u8) -> Option<&mut Slot> {
        if session != self.session {
            return None;
        }
        self.slots
            .get_mut(token)
            .filter(|entry| entry.placed && entry.source.slot == slot)
    }

    fn take_offer(&mut self, ticket: &str, owner: &str) -> Option<Offer> {
        if self.offers.get(ticket)?.owner != owner {
            return None;
        }
        self.offers
            .remove(ticket)
            .filter(|offer| offer.sent.elapsed() < Duration::from_secs(10))
    }

    fn propose(
        &mut self,
        p: &Loaded,
        rights: &Permission,
        source: Saved,
        restore: bool,
    ) -> Option<Value> {
        if !valid_slot(source.slot)
            || !rights.accepts(&source.id)
            || source.start > i32::MAX as u32
            || self.slots.len() >= 128
        {
            return None;
        }
        let token = crate::oauth::random().ok()?;
        let title = RUNTIME.get().map_or_else(
            || p.name.clone(),
            |runtime| {
                super::localized(
                    &super::store::catalog(&runtime.base, &p.id, crate::locale::current().tag()),
                    &p.original_name,
                )
            },
        );
        let detail = json!({"session":self.session,"token":token,"owner":p.id,"title":title,"browse":cfg!(target_os="macos"),"autoplay":rights.adapter.autoplay.is_some(),"slot":source.slot,"width":rights.width,"height":rights.height,"restore":restore,"locked":source.locked});
        self.slots.insert(
            token,
            Slot {
                owner: p.id.clone(),
                source,
                view: None,
                placed: false,
                autoplay_stopped: Default::default(),
                position: Default::default(),
                live: Default::default(),
            },
        );
        Some(detail)
    }

    fn restore(&mut self, bridge: &Bridge, wall: u8) {
        let mut items = vec![];
        for (p, rights) in active() {
            let value = data::frames(&bridge.location(), &p.id, wall);
            if let Ok(saved) = serde_json::from_value::<Vec<Saved>>(value) {
                for source in saved.into_iter().take(64) {
                    if let Some(item) = self.propose(p, rights, source, true) {
                        items.push(item)
                    }
                }
            }
        }
        emit(
            bridge,
            wall,
            json!({"session":self.session,"items":items,"hosts":link_hosts()}),
        );
    }

    fn place(
        &mut self,
        bridge: &Bridge,
        wall: u8,
        positions: BTreeMap<String, u8>,
        locked: BTreeSet<String>,
    ) {
        let mut used = BTreeSet::new();
        if positions.iter().any(|(key, &slot)| {
            !valid_slot(slot) || !used.insert(slot) || !self.slots.contains_key(key)
        }) {
            return;
        }
        let mut changed = BTreeSet::new();
        self.slots.retain(|token, entry| {
            if let Some(&slot) = positions.get(token) {
                if !entry.placed
                    || entry.source.slot != slot
                    || entry.source.locked != locked.contains(token)
                {
                    changed.insert(entry.owner.clone());
                }
                if entry.source.slot != slot {
                    entry.view = None;
                }
                entry.source.locked = locked.contains(token);
                entry.source.slot = slot;
                entry.placed = true;
                true
            } else {
                if entry.placed {
                    changed.insert(entry.owner.clone());
                }
                !entry.placed
            }
        });
        #[cfg(windows)]
        if self.slots.is_empty() {
            self.observer = None;
            self.covered = false;
        } else if self.observer.is_none() {
            self.observer = windows::observe(bridge.clone(), wall, self.session.clone());
        }
        for owner in changed {
            if !active().any(|(p, _)| p.id == owner) {
                continue;
            }
            let values = self
                .slots
                .values()
                .filter(|s| s.placed && s.owner == owner)
                .map(|s| &s.source)
                .collect::<Vec<_>>();
            if !bridge
                .writable_dir()
                .is_some_and(|dir| data::save_frames(&dir, &owner, wall, &json!(values)).is_ok())
            {
                emit(bridge, wall, json!({"session":self.session,"error":"save"}))
            }
        }
    }

    fn link(&mut self, bridge: &Bridge, wall: u8, slot: u8, url: &str, request: Option<String>) {
        if request.as_ref().is_some_and(|id| id.len() != 36) {
            return;
        }
        self.offers
            .retain(|_, o| o.sent.elapsed() < Duration::from_secs(10) && o.slot != slot);
        if !valid_slot(slot)
            || self
                .slots
                .values()
                .any(|s| s.placed && s.source.slot == slot)
        {
            return;
        }
        for (p, rights) in active() {
            let Some((id, time)) = rights.parse(url) else {
                continue;
            };
            let (Ok(ticket), Some(handle)) = (crate::oauth::random(), p.running()) else {
                break;
            };
            self.offers.insert(
                ticket.clone(),
                Offer {
                    owner: p.id.clone(),
                    slot,
                    id: id.clone(),
                    sent: Instant::now(),
                    request,
                },
            );
            handle.send(json!({"event":"frame_link","id":id,"time":time,"ticket":ticket}));
            return;
        }
        emit(
            bridge,
            wall,
            json!({"session":self.session,"error":"link","slot":slot,"request":request}),
        )
    }
}

pub fn parse(key: &str, body: &str) -> Option<Message> {
    serde_json::from_str::<Message>(body)
        .ok()
        .filter(|msg| msg.key == key)
}

pub fn request(bridge: &Bridge, wall: u8, msg: Message) {
    if !enabled() {
        return;
    }
    #[cfg(windows)]
    {
        thread_local! {
            static DRAINING:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};
            static QUEUE:RefCell<std::collections::VecDeque<(Bridge,u8,Message)>>=const{RefCell::new(std::collections::VecDeque::new())};
        }
        let schedule = QUEUE.with_borrow_mut(|queue| {
            queue.push_back((bridge.clone(), wall, msg));
            !DRAINING.with(|flag| flag.replace(true))
        });
        if schedule {
            let app = bridge.app().clone();
            tauri::async_runtime::spawn(async move {
                let _ = app.run_on_main_thread(|| {
                    while let Some((bridge, wall, msg)) =
                        QUEUE.with_borrow_mut(|queue| queue.pop_front())
                    {
                        dispatch(&bridge, wall, msg);
                    }
                    DRAINING.with(|flag| flag.set(false));
                });
            });
        }
    }
    #[cfg(not(windows))]
    dispatch(bridge, wall, msg)
}

fn dispatch(bridge: &Bridge, wall: u8, msg: Message) {
    if let Action::Show {
        session,
        token,
        slot,
        area,
        muted,
    } = msg.frame
    {
        let Some((mut pending, rights)) = WALLS.with_borrow_mut(|walls| {
            let state = walls.get_mut(&wall)?;
            #[cfg(windows)]
            let covered = state.covered;
            let entry = state.bound(&session, &token, slot)?;
            let (_, rights) = active().find(|(p, _)| p.id == entry.owner)?;
            #[cfg(windows)]
            if covered && rights.adapter.autoplay.is_none() {
                return None;
            }
            Some((
                Slot {
                    owner: entry.owner.clone(),
                    source: entry.source.clone(),
                    view: entry.view.take(),
                    placed: true,
                    autoplay_stopped: entry.autoplay_stopped.clone(),
                    position: entry.position.clone(),
                    live: entry.live.clone(),
                },
                rights,
            ))
        }) else {
            return;
        };
        let ok = view::update(bridge, wall, &mut pending, rights, area, muted);
        WALLS.with_borrow_mut(|walls| {
            let Some(state) = walls.get_mut(&wall).filter(|s| s.session == session) else {
                return;
            };
            #[cfg(windows)]
            if state.covered && rights.adapter.autoplay.is_none() {
                return;
            }
            if let Some(entry) = state
                .bound(&session, &token, slot)
                .filter(|s| s.view.is_none())
            {
                entry.view = pending.view.take();
                if !ok {
                    emit(
                        bridge,
                        wall,
                        json!({"session":session,"error":"player","token":token}),
                    )
                }
            }
        });
        return;
    }
    WALLS.with_borrow_mut(|walls| {
        if let Action::Open { session } = msg.frame {
            if session.len() != 36 || !session.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') {
                return;
            }
            let mut state = Wall {
                session,
                ..Default::default()
            };
            state.restore(bridge, wall);
            walls.insert(wall, state);
            return;
        }
        let Some(state) = walls.get_mut(&wall) else {
            return;
        };
        match msg.frame {
            Action::Close { session } if session == state.session => {
                walls.remove(&wall);
            }
            #[cfg(target_os = "macos")]
            Action::Browse {
                session,
                token,
                slot,
            } => {
                if let Some(entry) = state.bound(&session, &token, slot) {
                    if let (Some(player), Some((_, rights))) =
                        (&entry.view, active().find(|(p, _)| p.id == entry.owner))
                    {
                        player.browse(rights, &entry.source.id);
                    }
                }
            }
            Action::Discard { session, token } if session == state.session => {
                if state.slots.get(&token).is_some_and(|s| !s.placed) {
                    state.slots.remove(&token);
                }
            }
            Action::Place {
                session,
                positions,
                locked,
            } if session == state.session => state.place(bridge, wall, positions, locked),
            Action::Link {
                session,
                slot,
                url,
                request,
            } if session == state.session => state.link(bridge, wall, slot, &url, request),
            _ => {}
        }
    });
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Reply {
    op: String,
    ticket: String,
    start: Option<u32>,
}

pub(super) fn reply(
    bridge: Option<&Bridge>,
    id: &str,
    request: &Value,
) -> Result<Value, &'static str> {
    let reply = serde_json::from_value::<Reply>(request.clone()).map_err(|_| "request")?;
    if reply.op != "frame" || reply.ticket.len() > 100 {
        return Err("request");
    }
    let bridge = bridge.ok_or("unavailable")?.clone();
    let owner = id.to_owned();
    let app = bridge.app().clone();
    app.run_on_main_thread(move || {
        let Some((p, rights)) = active().find(|(p, _)| p.id == owner) else {
            return;
        };
        WALLS.with_borrow_mut(|walls| {
            for (&wall, state) in walls {
                let Some(offer) = state.take_offer(&reply.ticket, &owner) else {
                    continue;
                };
                let item = reply.start.and_then(|start| {
                    state.propose(
                        p,
                        rights,
                        Saved {
                            locked: false,
                            slot: offer.slot,
                            id: offer.id,
                            start,
                        },
                        false,
                    )
                });
                let mut item = item.unwrap_or_else(
                    || json!({"session":state.session,"error":"link","slot":offer.slot}),
                );
                if let Some(request) = offer.request {
                    item["request"] = request.into();
                }
                emit(&bridge, wall, item);
                return;
            }
        })
    })
    .map_err(|_| "unavailable")?;
    Ok(json!({}))
}

pub fn clear(bridge: &Bridge, id: &str) {
    let owner = id.to_owned();
    let _ = bridge.app().run_on_main_thread(move || {
        WALLS.with_borrow_mut(|walls| {
            for state in walls.values_mut() {
                state.offers.retain(|_, o| o.owner != owner);
                state.slots.retain(|_, s| s.owner != owner);
                #[cfg(windows)]
                if state.slots.is_empty() {
                    state.observer = None;
                    state.covered = false;
                }
            }
        })
    });
    bridge.broadcast_chat(surface::script("cw-frame-link-hosts", &json!(link_hosts())));
    bridge.broadcast_walls(surface::script(
        "cw-frame",
        &json!({"remove":id,"disabled":!enabled(),"hosts":link_hosts()}),
    ));
}

pub fn suspend(wall: u8, covered: bool, hidden: bool) {
    WALLS.with(|walls| {
        if let Ok(mut walls) = walls.try_borrow_mut() {
            if let Some(state) = walls.get_mut(&wall) {
                for slot in state.slots.values_mut() {
                    if slot.view.as_ref().is_some_and(|player| {
                        !player.fullscreen() && if player.autoplay() { hidden } else { covered }
                    }) {
                        slot.view = None;
                    }
                }
            }
        }
    });
}

pub fn close(wall: u8) {
    WALLS.with_borrow_mut(|walls| {
        walls.remove(&wall);
    })
}


