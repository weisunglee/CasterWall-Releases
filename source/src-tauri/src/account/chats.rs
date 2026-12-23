use crate::chat_history::Layout;
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Chats {
    walls: BTreeMap<u8, Layout>,
    sent: BTreeMap<u8, Vec<String>>,
    asked: BTreeMap<String, u8>,
}

fn holds(rooms: &Layout, login: &str) -> bool {
    rooms
        .tabs
        .iter()
        .chain(&rooms.detached)
        .any(|name| name == login)
}

fn release(rooms: &mut Layout, login: &str) {
    rooms.tabs.retain(|name| name != login);
    rooms.detached.retain(|name| name != login);
    if rooms.selected == login {
        rooms.selected = rooms.tabs.first().cloned().unwrap_or_default();
    }
}

impl Chats {
    pub(super) fn selected(&self, wall: u8) -> &str {
        self.walls.get(&wall).map_or("", |rooms| &rooms.selected)
    }

    pub(super) fn rendered(&self, login: &str) -> bool {
        self.walls.values().any(|rooms| rooms.selected == login)
    }

    pub(super) fn owner(&self, login: &str) -> Option<u8> {
        self.walls
            .iter()
            .find(|(_, rooms)| holds(rooms, login))
            .map(|(wall, _)| *wall)
    }

    pub(super) fn ask(&mut self, wall: u8, login: &str) -> Option<u8> {
        self.asked
            .insert(login.to_owned(), wall)
            .filter(|earlier| *earlier != wall)
    }

    pub(super) fn forget_asked(&mut self) {
        self.asked.clear();
    }

    pub(super) fn home(&self, login: &str, guest: bool) -> Option<u8> {
        self.owner(login)
            .or_else(|| self.asked.get(login).copied().filter(|_| guest))
    }

    pub(super) fn known(&self, wall: u8) -> bool {
        self.walls.contains_key(&wall)
    }

    pub(super) fn rooms(&self, wall: u8) -> Layout {
        self.walls.get(&wall).cloned().unwrap_or_default()
    }

    pub(super) fn report(&mut self, wall: u8, mut rooms: Layout) -> (String, bool) {
        let taken: Vec<String> = rooms
            .tabs
            .iter()
            .chain(&rooms.detached)
            .filter(|login| self.owner(login).is_some_and(|other| other != wall))
            .cloned()
            .collect();
        for login in &taken {
            release(&mut rooms, login);
        }
        let previous = self
            .walls
            .insert(wall, rooms)
            .map(|rooms| rooms.selected)
            .unwrap_or_default();
        (previous, !taken.is_empty())
    }

    pub(super) fn claim(&mut self, wall: u8, login: &str) {
        for (other, rooms) in &mut self.walls {
            if *other != wall {
                release(rooms, login);
            }
        }
        let rooms = self.walls.entry(wall).or_default();
        rooms.detached.retain(|name| name != login);
        if !rooms.tabs.iter().any(|name| name == login) {
            rooms.tabs.push(login.to_owned());
        }
        if rooms.selected.is_empty() {
            rooms.selected = login.to_owned();
        }
    }

    pub(super) fn close(&mut self, wall: u8, guest: bool) -> (Layout, Vec<String>) {
        self.sent.remove(&wall);
        let asked: Vec<String> = self
            .asked
            .iter()
            .filter(|(_, home)| guest && **home == wall)
            .map(|(login, _)| login.clone())
            .collect();
        self.asked.retain(|_, home| *home != wall);
        (self.walls.remove(&wall).unwrap_or_default(), asked)
    }

    pub(super) fn clear(&mut self) {
        self.walls.clear();
        self.asked.clear();
    }

    pub(super) fn elsewhere(&self, wall: u8) -> Vec<String> {
        let mut logins: Vec<String> = self
            .walls
            .iter()
            .filter(|(other, _)| **other != wall)
            .flat_map(|(_, rooms)| rooms.tabs.iter().chain(&rooms.detached))
            .cloned()
            .collect();
        logins.sort_unstable();
        logins.dedup();
        logins
    }

    pub(super) fn pending(&mut self, wall: u8, force: bool) -> Option<Vec<String>> {
        let logins = self.elsewhere(wall);
        if !force
            && self
                .sent
                .get(&wall)
                .map_or(logins.is_empty(), |sent| *sent == logins)
        {
            return None;
        }
        self.sent.insert(wall, logins.clone());
        Some(logins)
    }
}


