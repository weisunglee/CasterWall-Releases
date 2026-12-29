pub(super) use super::registry::*;
use super::{read_player, script, Bridge, Command, Save};
use crate::app_log::Level;
use crate::chat_history::Layout;
use crate::wall::{Wall, Walls};
use crate::wall_place::Place;
use serde_json::json;
use std::sync::atomic::Ordering;
use tauri::Manager;

impl Bridge {
    pub(crate) fn page(&self) -> &str {
        &self.page
    }

    pub(crate) fn profile(&self) -> std::path::PathBuf {
        self.bootstrap.join("WebView2")
    }

    fn after_this_message(&self, build: impl FnOnce(&Bridge) + Send + 'static) {
        let ui = self.clone();
        tauri::async_runtime::spawn(async move {
            let app = ui.app.clone();
            let _ = app.run_on_main_thread(move || build(&ui));
        });
    }

    fn focus_main_after_drop(&self, _target: u8) {
        #[cfg(target_os = "macos")]
        self.after_this_message(move |ui| {
            if !crate::wall_window::accepting(_target) {
                return;
            }
            let Some(target) = ui.app.get_window(&crate::wall_window::label(_target)) else {
                return;
            };
            let Some(main) = ui.app.get_window("main") else {
                return;
            };
            crate::wall_window::retain_main_key_window(&main, &target);
        });
    }

    pub(super) fn open_wall(&self) {
        self.after_this_message(|ui| {
            if let Err(stage) = crate::wall_window::open(ui) {
                ui.diagnostic("wall_window", stage);
                ui.script(notice_script(
                    crate::locale::tr("Could not open the stream wall. Try again."),
                    "",
                ));
            }
        });
    }

    pub(super) fn registry<R>(&self, run: impl FnOnce(&mut Registry) -> R) -> R {
        let mut walls = self.walls.lock().unwrap();
        let result = run(&mut walls);
        if let Some(scene) = walls.scene() {
            self.publish(scene);
        }
        result
    }

    pub(super) fn carry(&self, actions: Vec<Action>) {
        let mut reopen = Vec::new();
        for action in actions {
            match action {
                Action::Script(wall, js) => self.wall_script(wall, js),
                Action::AudioFocus(js) => self.broadcast_walls(js),
                Action::ClearMovedSlot(wall, slot, login) => {
                    self.clear_moved_slot(wall, slot, &login)
                }
                Action::Elsewhere(force) => {
                    let bridge = self.clone();
                    let _ = self.app.run_on_main_thread(move || {
                        for (wall, js) in bridge.registry(|walls| walls.chats_pending(force)) {
                            bridge.wall_script(wall, js);
                        }
                    });
                }
                Action::SaveOpen(walls) => self.write_open_walls(&walls),
                Action::Open(wall) => reopen.push(wall),
                Action::Note(phase, code) => self.diagnostic(phase, code),
                Action::Invalidate(login) => self.invalidate(&login),
                Action::ChatState(login) => {
                    let room = self
                        .rooms
                        .lock()
                        .unwrap()
                        .get(&login)
                        .and_then(std::sync::Weak::upgrade);
                    if let Some(room) = room {
                        self.chat_state(&login, &room.lock().unwrap());
                    }
                }
                Action::Window(action, login) => {
                    let _ = self.window_actions.send((action, login));
                }
                Action::ForgetLayouts(wall) => self.forget_wall_layouts(wall),
                Action::ForgetWindow(name) => {
                    self.pin_views.lock().unwrap().remove(&name);
                    self.guest.lock().unwrap().close_window(&name);
                }
                Action::CloseChat(login) => {
                    let _ = self
                        .send
                        .try_send(Command::Chat(crate::live_chat::Request::Close { login }));
                }
            }
        }
        if !reopen.is_empty() {
            self.after_this_message(move |ui| {
                for wall in reopen {
                    let opened = crate::wall_window::reopen(ui, wall);
                    if let Err(stage) = opened {
                        ui.diagnostic("wall_window", stage);
                    }
                    if opened.is_err()
                        || ui
                            .app
                            .get_window(&crate::wall_window::label(wall))
                            .is_none()
                    {
                        let actions = ui.registry(|registry| {
                            registry.finish_restore(wall);
                            registry.missing_audio_wall(wall)
                        });
                        ui.carry(actions);
                    }
                }
            });
        }
    }

    fn write_open_walls(&self, walls: &OpenPlaces) {
        let Some(dir) = self.writable_dir() else {
            return;
        };
        if self.registry(|registry| registry.open_file() != *walls) {
            return;
        }
        if crate::wall::recover_swap(&dir)
            .and_then(|_| crate::settings::write(&dir.join(crate::settings::OPEN_WALLS), walls))
            .is_err()
        {
            self.diagnostic("settings", "open_walls_write_failed");
        }
    }

    pub(crate) fn wall_place(&self, wall: u8) -> Option<Place> {
        self.registry(|walls| walls.place(wall))
    }

    pub(crate) fn wall_placed(&self, wall: u8, place: Place) {
        let actions = self.registry(|walls| walls.placed(wall, place));
        self.carry(actions);
    }

    pub(super) fn reopen_walls(&self) {
        let actions = self.registry(|walls| walls.reopen());
        self.carry(actions);
    }

    fn wall_layouts(&self, user: &str) -> Layouts {
        let layouts: Layouts = crate::chat_history::load(
            &self.dir.lock().unwrap().join(crate::settings::WALL_WINDOWS),
            user,
        );
        if valid_layouts(&layouts) {
            layouts
        } else {
            Layouts::new()
        }
    }

    fn save_wall_layout(&self, wall: u8, layout: Option<Layout>) {
        let Some(user) = self.user.borrow().clone() else {
            return;
        };
        if self.logout_requested.load(Ordering::Acquire) {
            return;
        }
        let mut layouts = self.wall_layouts(&user);
        match layout.filter(Layout::valid) {
            Some(layout) => layouts.insert(wall, layout),
            None => layouts.remove(&wall),
        };
        let Some(dir) = self.writable_dir() else {
            return;
        };
        let file = dir.join(crate::settings::WALL_WINDOWS);
        if crate::chat_history::save(&file, &user, &layouts).is_err() {
            self.diagnostic("settings", "window_write_failed");
        }
    }

    fn forget_wall_layouts(&self, wall: u8) {
        let Some(dir) = self.writable_dir() else {
            return;
        };
        let file = dir.join(crate::settings::WALL_WINDOWS);
        let Some(mut users) = crate::settings::read::<serde_json::Value>(&file) else {
            return;
        };
        if forget_wall(&mut users, wall) && crate::settings::write(&file, &users).is_err() {
            self.diagnostic("settings", "window_write_failed");
        }
    }

    pub(crate) fn publish_wall_names(&self) {
        let names = crate::wall::names(&self.location());
        self.broadcast_walls(wall_names_script(&names));
        let app = self.app.clone();
        let _ = self.app.run_on_main_thread(move || {
            crate::wall_window::update_titles(&app, &names);
        });
    }

    pub(super) fn rename_wall(&self, wall: u8, name: &str) {
        let _write = self.wall_writes.lock().unwrap();
        let saved = self.writable_dir().is_some_and(|dir| {
            self.saved_walls
                .lock()
                .unwrap()
                .rename(&dir, wall, name)
                .is_ok()
        });
        if saved {
            self.chat_diagnostics.log.event(
                Level::Info,
                "wall",
                "renamed",
                Some(("wall", u64::from(wall))),
            );
            self.publish_wall_names();
        } else {
            self.wall_script(
                wall,
                "window.dispatchEvent(new Event('cw-wall-rename-error'))".into(),
            );
        }
    }

    pub(super) fn publish_wall_targets(&self) {
        let js = self.registry(|walls| walls.targets());
        self.wall_script(MAIN, js);
    }

    pub(super) fn apply_slot_move(&self, wall: u8, request: SlotMove) -> bool {
        let _write = self.wall_writes.lock().unwrap();
        self.carry_slot_move(wall, request)
    }

    fn carry_slot_move(&self, wall: u8, request: SlotMove) -> bool {
        let actions = self.registry(|walls| walls.move_slot(wall, request));
        let from_main = actions
            .iter()
            .any(|action| matches!(action, Action::ClearMovedSlot(MAIN, _, _)));
        self.carry(actions);
        from_main
    }

    fn clear_moved_slot(&self, wall: u8, slot: u8, login: &str) {
        if let Some(dir) = self.writable_dir() {
            let result = if wall == MAIN {
                match Wall::read(&dir) {
                    Some(mut saved) => {
                        if saved.clear_channel(slot, login) {
                            saved.save(&dir)
                        } else {
                            Ok(())
                        }
                    }
                    _ => Ok(()),
                }
            } else {
                self.saved_walls
                    .lock()
                    .unwrap()
                    .clear_channel(&dir, wall, slot, login)
            };
            if result.is_err() {
                self.diagnostic("settings", "window_write_failed");
            }
        }
        let detail = serde_json::json!({"slot":slot,"login":login});
        self.wall_script(
            wall,
            format!(
                "window.dispatchEvent(new CustomEvent('cw-slot-move-clear',{{detail:{detail}}}));"
            ),
        );
        self.publish_wall_targets();
    }

    fn add_notice(&self, chat: Option<String>, text: &str) {
        let script = notice_script(text, "");
        if let Some(login) = chat {
            let _ = self.app.run_on_main_thread(move || {
                crate::chat::evaluate(&login, &script);
            });
        } else {
            self.script(script);
        }
    }

    pub(super) fn send_to_wall(&self, wall: u8, login: &str, detached: bool) {
        let started = std::time::Instant::now();
        let chat = detached.then(|| login.to_owned());
        let Some(actions) = self.registry(|walls| walls.begin_add(wall, login, started)) else {
            self.add_notice(
                chat,
                crate::locale::tr("The wall is busy. Try adding the channel again."),
            );
            return;
        };
        if actions.is_empty() {
            self.publish_wall_targets();
            return;
        }
        self.carry(actions);
        let bridge = self.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(4)).await;
            if bridge.registry(|walls| walls.finish_add(wall, started)) {
                bridge.add_notice(
                    chat,
                    crate::locale::tr(
                        "Could not confirm the channel was added. Check the wall before retrying.",
                    ),
                );
            }
        });
    }

    pub(crate) fn wall_command(&self, command: serde_json::Value) -> Result<(), &'static str> {
        let write = self.wall_writes.lock().unwrap();
        let mut commands = self
            .registry(|walls| walls.command(&command))
            .map_err(|error| {
                if error == "full" {
                    if let Some(login) = command["login"].as_str() {
                        self.notify_layout_refusal(login, false);
                    }
                }
                error
            })?;
        if command["kind"] != "swap" || commands.len() != 2 {
            for (wall, command) in commands {
                self.wall_script(wall, crate::runtime::wall::dispatch(&command));
            }
            return Ok(());
        }
        let pair = [commands[0].0, commands[1].0];
        let (ticket, receive) = self.registry(|walls| walls.checkpoint(pair))?;
        for (wall, leg) in &commands {
            self.wall_script(*wall,crate::runtime::wall::dispatch(&json!({
                "kind":"prepareswap","ticket":ticket,"slot":leg["slot"],"expected":leg["expected"]
            })));
        }
        drop(write);
        let ready =
            (0..2).all(|_| receive.recv_timeout(std::time::Duration::from_millis(750)) == Ok(true));
        let _write = self.wall_writes.lock().unwrap();
        let writable = self.writable_dir();
        let result = self.registry(|walls| {
            if !walls.end_checkpoint() || !ready {
                return Err("wait");
            }
            let dir = writable.as_deref().ok_or("rejected")?;
            let outcome = walls.commit_swap(dir, &command, &mut commands, ticket)?;
            *self.saved_walls.lock().unwrap() = Default::default();
            Ok(outcome)
        });
        drop(writable);
        for (wall, leg) in commands {
            let reply = if result.is_ok() {
                leg
            } else {
                json!({"kind":"cancelswap","ticket":ticket})
            };
            self.wall_script(wall, crate::runtime::wall::dispatch(&reply));
        }
        let (actions, durable) = result?;
        self.carry(actions);
        durable.then_some(()).ok_or("uncertain")
    }

    pub(crate) fn notify_layout_refusal(&self, login: &str, all_walls: bool) {
        if let Some(wall) = self.registry(|walls| walls.layout_refusal_wall(all_walls)) {
            self.wall_script(wall, super::registry::layout_refusal_script(login, false));
        }
    }

    pub(crate) fn grow_wall(&self, plugin: &str, login: &str) -> Result<(), &'static str> {
        let ticket = self
            .registry(|walls| walls.reserve_grow(plugin, login, std::time::Instant::now()))
            .map_err(|error| {
                if error == "full" {
                    self.notify_layout_refusal(login, true);
                }
                error
            })?;
        let bridge = self.clone();
        let plugin = plugin.to_owned();
        let expiry = self.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(GROW_TIMEOUT + GROW_COMMIT_TIMEOUT).await;
            expiry.registry(|walls| walls.expire_grows(std::time::Instant::now()));
        });
        self.app.run_on_main_thread(move || {
            let command = bridge.registry(|walls| {
                walls.prepare_grow(&plugin, &ticket, std::time::Instant::now()).map(|request| {
                    (request.wall, serde_json::json!({
                        "kind":"preparegrow","login":request.login,"plugin":plugin,"ticket":request.ticket,
                    }))
                })
            });
            if let Some((wall, command)) = command {
                let js = crate::runtime::wall::dispatch(&command);
                if wall == MAIN {
                    bridge.evaluate_main(&js);
                } else {
                    crate::wall_window::evaluate(wall, &js);
                }
            }
        }).map_err(|_| "unavailable")
    }

    pub(super) fn confirm_wall_growth(&self, wall: u8, ticket: &str) {
        if let Some((ticket, retry)) = ConfirmGrow::refusal(ticket) {
            self.registry(|walls| walls.refuse_prepared_grow(wall, ticket, retry));
            return;
        }
        let wall_time = std::time::SystemTime::now();
        let now = std::time::Instant::now();
        let Some(plugin) = self.registry(|walls| walls.confirm_grow(wall, ticket, now)) else {
            self.send_grow_outcome(wall, ticket);
            return;
        };
        let expires = {
            (wall_time + GROW_COMMIT_TIMEOUT)
                .duration_since(std::time::UNIX_EPOCH)
                .ok()
                .map(|time| time.as_millis() as u64)
        };
        let result = serde_json::json!({"kind":"growresult","ticket":ticket,"plugin":plugin,"expires":expires});
        self.wall_script(wall, crate::runtime::wall::dispatch(&result));
    }

    pub(super) fn set_audio_focus(&self, wall: u8, request: super::AudioFocusRequest) {
        let _write = self.wall_writes.lock().unwrap();
        let selection = match &request {
            super::AudioFocusRequest::Select(slot) => Some((*slot, "user")),
            super::AudioFocusRequest::Command(request) => Some((Some(request.command), "command")),
            super::AudioFocusRequest::Move(_) | super::AudioFocusRequest::Patrol(_) => None,
        };
        if let Some((slot, source)) = selection {
            self.chat_diagnostics.log.fields(
                Level::Info,
                "wall",
                "audio_focus",
                json!({"wall":wall,"slot":slot,"source":source}),
            );
        }
        let actions = self.registry(|registry| registry.audio_focus_request(wall, request));
        self.carry(actions);
    }

    pub(super) fn audio_focus_script(&self) -> String {
        self.registry(|registry| registry.audio_focus_script())
    }

    pub(crate) fn broadcast_walls(&self, js: String) {
        self.script(js.clone());
        let _ = self
            .app
            .run_on_main_thread(move || crate::wall_window::broadcast(&js));
    }

    pub(crate) fn wall_script(&self, wall: u8, js: String) {
        if wall == MAIN {
            return self.script(js);
        }
        let _ = self.app.run_on_main_thread(move || {
            crate::wall_window::evaluate(wall, &js);
        });
    }

    pub(super) fn chat_script(&self, login: &str, js: String) {
        let wall = self.chat_wall(login);
        self.wall_script(wall, js);
    }

    pub(super) fn chat_wall_state(&self, login: &str) {
        let wall = self.chat_wall(login);
        let (present, patrol) = self.registry(|walls| walls.chat_channel_state(wall, login));
        crate::chat::evaluate(login, &format!(
            "window.dispatchEvent(new CustomEvent('cw-chat-wall-state',{{detail:{{present:{present},patrol:{patrol}}}}}));"
        ));
    }

    pub(super) fn chat_wall(&self, login: &str) -> u8 {
        let guest = self.guest_mode();
        self.registry(|walls| walls.chat_home(login, guest))
    }

    pub(crate) fn chat_home(&self, login: &str) -> String {
        match self.chat_wall(login) {
            MAIN => "main".to_owned(),
            wall => crate::wall_window::label(wall),
        }
    }

    pub(super) fn chat_hidden(&self, wall: u8, login: &str) -> bool {
        !self.registry(|walls| walls.chat_selected(wall, login)) || crate::chat::detached(login)
    }

    pub(super) fn stream_removed(
        &self,
        wall: u8,
        channel: Option<&str>,
        request: &crate::live_chat::Request,
    ) -> bool {
        let _write = self.wall_writes.lock().unwrap();
        let session = self.session();
        let Some(replies) =
            self.registry(|walls| walls.stream_removed(wall, channel, &session, request))
        else {
            return false;
        };
        for (wall, script) in replies {
            self.wall_script(wall, script);
        }
        true
    }

    pub(super) fn chat_elsewhere(&self, wall: u8, login: &str) -> bool {
        self.registry(|walls| walls.chat_elsewhere(wall, login))
    }

    pub(super) fn chat_rooms(&self, wall: u8, rooms: Layout) {
        let selected = rooms.selected.clone();
        let mut known = self.diagnostic_tabs.lock().unwrap();
        if known.get(&wall) != Some(&selected) {
            self.chat_diagnostics.log.fields(Level::Info, "chat", "selection_changed",
                json!({"wall":wall,"has_selection":!selected.is_empty(),"tab_count":rooms.tabs.len()}));
            known.insert(wall, selected);
        }
        drop(known);
        let actions = self.registry(|walls| walls.chat_rooms(wall, rooms));
        self.carry(actions);
    }

    pub(super) fn chat_action(&self, wall: u8, action: crate::chat::Action, login: String) {
        let code = match action {
            crate::chat::Action::Dock => "dock_requested",
            crate::chat::Action::Retire => "close_requested",
            crate::chat::Action::Popout => "popout_requested",
        };
        self.chat_diagnostics
            .log
            .event(Level::Info, "chat", code, Some(("wall", u64::from(wall))));
        let guest = self.guest_mode();
        let actions = self.registry(|walls| walls.chat_action(wall, action, login, guest));
        self.carry(actions);
    }

    pub(super) fn publish_chats(&self, force: Option<u8>) {
        self.carry(vec![Action::Elsewhere(force)]);
    }

    pub(super) fn refresh_walls(&self) {
        let _ = self.app.run_on_main_thread(crate::wall_window::refresh);
    }

    pub(crate) fn wall_chat(&self, wall: u8, key: &str, force: bool) -> String {
        let session = self.session();
        let revision = self.chat_restore.lock().unwrap().current();
        let user = self
            .user
            .borrow()
            .clone()
            .filter(|_| !self.logout_requested.load(Ordering::Acquire));
        let saved = user
            .as_deref()
            .filter(|_| revision.is_some() && !self.registry(|walls| walls.chat_known(wall)))
            .map(|user| self.wall_layouts(user).remove(&wall).unwrap_or_default());
        let revision = revision.filter(|_| user.is_some());
        let (script, actions) =
            self.registry(|walls| walls.restore(wall, key, &session, revision, saved, force));
        self.carry(actions);
        script
    }

    pub(crate) fn wall_closed(&self, wall: u8) {
        let _write = self.wall_writes.lock().unwrap();
        let guest = self.guest_mode();
        let actions = self.registry(|walls| walls.closed(wall, guest));
        self.carry(actions);
        self.publish_wall_targets();
    }

    pub(crate) fn walls_quit(&self) {
        self.registry(|walls| walls.quit());
    }

    pub(crate) fn wall_ready(&self, wall: u8, key: &str) -> String {
        let _write = self.wall_writes.lock().unwrap();
        let dir = self.location();
        let walls = Walls::read(&dir);
        let main = Wall::read(&dir);
        let saved = walls.with_shared_audio(main.as_ref(), walls.wall(wall));
        let slots = saved.as_ref().map(Wall::slots).unwrap_or_default();
        let actions = self.registry(|walls| {
            walls.channel_locks(wall, saved.as_ref(), &slots, false);
            walls.full(wall, slots.full());
            walls.ready(wall, slots.visible_logins(), slots.len())
        });
        self.diagnostic_wall_settings.lock().unwrap().insert(
            wall,
            saved
                .as_ref()
                .unwrap_or(&Wall::default())
                .diagnostic_settings(),
        );
        let titles = self.titles.lock().unwrap().clone();
        let names = serde_json::to_string(&*self.profiles.lock().unwrap()).unwrap();
        self.carry(actions);
        self.publish_wall_targets();
        let script = script::load(
            script::Kind::Wall {
                titles: if titles.is_empty() { "{}" } else { &titles },
                names: &names,
            },
            &script::Load {
                key,
                panes: self.pane_widths(wall),
                wall: &serde_json::to_string(&saved).unwrap(),
                player: &serde_json::json!({
                    "base": self.hub.base(),
                    "preferences": read_player(&dir),
                }),
            },
        );
        let revision = self.registry(|walls| walls.swap_revision(wall));
        format!(
            "window.__cwWallRevision={revision}; {script} {}",
            self.audio_focus_script()
        )
    }

    fn wall_arrived(&self, wall: u8) {
        if !self.registry(|walls| walls.waiting(wall)) {
            return;
        }
        let bridge = self.clone();
        let _ = self.app.run_on_main_thread(move || {
            if let Some(base) = bridge.registry(|walls| walls.arrived(wall)) {
                let grant = bridge.grant_state.lock().unwrap().clone();
                let player = read_player(&bridge.location());
                let script = arrival_script(
                    base,
                    &crate::runtime::marks(),
                    &grant,
                    &serde_json::json!(player),
                );
                crate::wall_window::evaluate(wall, &script);
            }
        });
    }

    pub(super) fn reject_wall_audio(
        &self,
        wall: u8,
        revision: Option<u32>,
        updates: &crate::wall::AudioUpdates,
    ) {
        if let Some(revision) = revision.filter(|_| !updates.is_empty()) {
            let detail = serde_json::json!({
                "revision": revision,
                "logins": updates.keys().collect::<Vec<_>>(),
            });
            self.wall_script(wall, format!(
                "window.dispatchEvent(new CustomEvent('cw-channel-audio-dropped',{{detail:{detail}}}));"
            ));
        }
    }

    fn send_grow_outcome(&self, wall: u8, ticket: &str) {
        let committed = self.registry(|walls| walls.grow_outcome(wall, ticket));
        let result = json!({"kind":"growcommitted","ticket":ticket,"committed":committed});
        self.wall_script(wall, crate::runtime::wall::dispatch(&result));
    }

    fn reject_placement(&self, wall: u8, token: String) {
        self.carry_slot_move(
            wall,
            SlotMove::Reject {
                token: token.clone(),
            },
        );
        let detail = json!({"token":token,"undo":true});
        self.wall_script(
            wall,
            format!(
                "window.dispatchEvent(new CustomEvent('cw-slot-move-result',{{detail:{detail}}}));"
            ),
        );
    }

    pub(super) fn shortcut_saved(&self, wall: u8, request: Option<u64>) {
        if let Some(id) = request {
            self.wall_script(
                wall,
                format!(
                    "window.dispatchEvent(new CustomEvent('cw-shortcut-saved',{{detail:{id}}}));"
                ),
            );
        }
    }

    pub(super) fn save_wall(&self, wall: u8, save: Save) {
        let _write = self.wall_writes.lock().unwrap();
        if let super::WallChangeSource::Swap {
            ticket,
            ready: None,
        } = save.change_source
        {
            let reply = self.registry(|walls| walls.swap_outcome(wall, ticket));
            self.wall_script(wall, crate::runtime::wall::dispatch(&reply));
            return;
        }
        if !self.registry(|walls| walls.swap_revision(wall) == save.wall_revision) {
            self.reject_wall_audio(wall, save.audio_revision, &save.channel_audio);
            return;
        }
        if let super::WallChangeSource::Swap {
            ticket,
            ready: Some(ready),
        } = save.change_source
        {
            self.registry(|walls| walls.checked_in(wall, ticket, ready && !save.patrol));
            return;
        }
        let add = self.registry(|walls| {
            walls.renderer_save(wall);
            if save.patrol {
                None
            } else {
                walls.saving_add(wall, save.wall.as_ref())
            }
        });
        if let super::WallChangeSource::Move { token, position } = &save.change_source {
            if save.patrol
                || !save.wall.as_ref().is_some_and(|state| {
                    self.registry(|walls| {
                        walls.accepts_move(wall, token, *position, &state.slots())
                            && walls.accepts_move(wall, token, *position, &save.visible)
                    })
                })
            {
                self.reject_placement(wall, token.clone());
                return;
            }
        }
        let origin = if save.patrol {
            "patrol"
        } else {
            save.change_source.name()
        };
        let placement = match &save.change_source {
            super::WallChangeSource::Placement { plugin, position }
                if !save.patrol && *position > 0 =>
            {
                save.visible
                    .sequence()
                    .get(*position as usize - 1)
                    .cloned()
                    .map(|login| (plugin, *position, login))
            }
            _ => None,
        };
        let grow = match &save.change_source {
            super::WallChangeSource::Grow {
                plugin,
                ticket,
                position,
            } => Some((plugin.as_str(), ticket.as_str(), *position)),
            _ => None,
        };
        let recorded = save.visible.clone();
        let committed = self.update_slots(
            wall,
            save.wall.as_ref(),
            save.visible,
            save.patrol,
            save.playback,
            true,
            grow,
        );
        if let Some((_, ticket, _)) = grow {
            self.send_grow_outcome(wall, ticket);
        }
        if !committed {
            return;
        }
        self.record_slots(wall, &recorded, origin);
        if let Some((plugin, position, login)) = placement {
            crate::runtime::placed(plugin, wall, position, &login);
        }
        if grow.is_some() {
            return;
        }
        let Some(state) = save.wall else {
            return;
        };
        let Some(dir) = self.writable_dir() else {
            self.reject_wall_audio(wall, save.audio_revision, &save.channel_audio);
            return;
        };
        let after = state.diagnostic_settings();

        let audio_updates = save.channel_audio.len();
        let result = self.saved_walls.lock().unwrap().save_shared(
            &dir,
            wall,
            state,
            save.patrol,
            &save.channel_audio,
        );
        drop(dir);
        if result.is_err() {
            if let super::WallChangeSource::Move { token, .. } = &save.change_source {
                self.reject_placement(wall, token.clone());
            }
        }
        if result.is_ok() {
            if let Some(started) = add {
                self.registry(|walls| walls.finish_add(wall, started));
            }
            if let super::WallChangeSource::Move { token, position } = save.change_source {
                if self.carry_slot_move(
                    wall,
                    SlotMove::Finish {
                        token,
                        slot: Some(position),
                    },
                ) {
                    self.focus_main_after_drop(wall);
                }
            }
            if audio_updates != 0 {
                self.chat_diagnostics.log.wall_setting(
                    format!("channel_audio/{wall}"),
                    "changed",
                    json!({"wall":wall,"key":"channel_audio","old":"[redacted]","new":"[redacted]",
                        "channel_count":audio_updates,"source":origin}),
                );
            }
            if let Some(before) = self
                .diagnostic_wall_settings
                .lock()
                .unwrap()
                .insert(wall, after.clone())
            {
                let log = &self.chat_diagnostics.log;
                if let (Some(old), Some(new)) = (
                    before["slot_audio"].as_array(),
                    after["slot_audio"].as_array(),
                ) {
                    let changed: Vec<_> = (0..old.len().max(new.len()))
                        .filter(|&index| old.get(index) != new.get(index))
                        .map(|index| index + 1)
                        .collect();
                    match changed.as_slice() {
                        [] => {}
                        &[slot] if before["layout"] == after["layout"] => {
                            log.wall_setting(format!("slot_audio/{wall}/{slot}"), "slot_audio_changed",
                                json!({"wall":wall,"slot":slot,"new":new.get(slot-1),"source":origin}));
                        }
                        _ => {
                            log.wall_setting(format!("slot_audio_summary/{wall}"), "slot_audio_layout_changed",
                                json!({"wall":wall,"count":changed.len(),"slots":changed,"source":origin}));
                        }
                    }
                }
                log.wall_settings(wall, origin, &before, &after);
            }
        }
        if result.is_ok() {
            self.shortcut_saved(wall, save.shortcut_request);
        }
        match result {
            Ok(Some(audio)) => {
                let detail =
                    serde_json::to_string(&serde_json::json!({"audio":audio,"source":wall,"revision":save.audio_revision}).to_string()).unwrap();
                self.broadcast_walls(format!(
                    "window.dispatchEvent(new CustomEvent('cw-channel-audio',{{detail:JSON.parse({detail})}}));"
                ));
            }
            Ok(None) => self.reject_wall_audio(wall, save.audio_revision, &save.channel_audio),
            Err(_) => {
                let request = serde_json::to_string(&save.shortcut_request).unwrap();
                self.wall_script(
                    wall,
                    format!("window.dispatchEvent(new CustomEvent('cw-save-error',{{detail:{request}}}));"),
                );
            }
        }
    }

    pub(crate) fn wall_request(
        &self,
        source: &str,
        page: &str,
        wall: u8,
        key: &str,
        body: &str,
    ) -> bool {
        if self.backup.writes_blocked() {
            return false;
        }
        let accepts = |revision| self.chat_restore.lock().unwrap().accepts(revision);
        match asked(source, page, key, body, accepts) {
            Asked::Refused => return false,
            Asked::Other => return self.chat_request(source, page, key, body, None, wall),
            Asked::PlayerPatch(patch) => self.patch_player(patch, wall, "wall_page"),
            Asked::Pin(request) => {
                let reply = request.apply(self.app.get_window(&crate::wall_window::label(wall)));
                crate::wall_window::evaluate(wall, &reply);
            }
            Asked::Notice(js) => self.script(js),
            Asked::Restore => {
                crate::wall_window::evaluate(wall, &self.wall_chat(wall, key, true));
                self.replay_raid_prompts(wall);
            }
            Asked::PlayerDiagnostic(failure) => self.player_diagnostic(wall, failure),
            Asked::PageDiagnostic(target, code) => self.page_diagnostic(wall, target, code),
            Asked::FocusMain => self.focus_main_after_drop(wall),
            Asked::Chat(action, login) => self.chat_action(wall, action, login),
            Asked::Raid(raid, answer) => self.raid_answer(wall, &raid, answer),
            Asked::Frame(msg) => crate::runtime::frames::request(self, wall, msg),
            Asked::Press(plugin, press) => crate::runtime::press(&plugin, &press),
            Asked::Guest(request) => self.guest_request(key, request, &view(wall)),
            Asked::Tabs { open, saved } => {
                self.chat_rooms(wall, open);
                self.save_wall_layout(wall, Some(saved));
            }
            Asked::PaneWidths(widths) => self.save_pane_widths(wall, widths),
            Asked::RenameWall(name) => self.rename_wall(wall, &name),
            Asked::ConfirmGrow(request) => self.confirm_wall_growth(wall, &request.confirm_grow),
            Asked::MoveSlot(request) => {
                if self.apply_slot_move(wall, request) {
                    self.focus_main_after_drop(wall);
                }
            }
            Asked::AudioFocus(active) => self.set_audio_focus(wall, active),
            Asked::Playing(playback) => self.report_playback(wall, playback),
            Asked::RejectedAudioSave(save) => {
                self.reject_wall_audio(wall, save.audio_revision, &save.channel_audio);
                return false;
            }
            Asked::Save(save) => {
                self.wall_arrived(wall);
                self.save_wall(wall, save);
            }
        }
        true
    }
}

fn wall_names_script(names: &std::collections::BTreeMap<u8, String>) -> String {
    let detail = serde_json::to_string(names).unwrap();
    format!("window.casterStreamWallNames={detail}; window.dispatchEvent(new CustomEvent('cw-stream-wall-names',{{detail:window.casterStreamWallNames}}));")
}
