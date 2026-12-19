//! The command sessions of one host, numbered from 1, each with the owner
//! that may use it: a chat on the server, nobody in particular on the Mac.

use crate::session::Session;
use secrecy::SecretString;
use std::{
    collections::HashMap,
    io,
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
    time::Duration,
};

/// How long a session may be left alone before it is stopped.
pub const IDLE: Duration = Duration::from_secs(10 * 60);
/// How often idle sessions are looked for.
const REAP_EVERY: Duration = Duration::from_secs(30);

pub struct Sessions<O> {
    live: Mutex<Live<O>>,
}

struct Live<O> {
    next: u32,
    sessions: HashMap<u32, (O, Arc<Session>)>,
}

impl<O: Clone + PartialEq + Send + 'static> Sessions<O> {
    /// An empty set, which stops each session left alone for `idle`.
    pub fn new(idle: Duration) -> Arc<Self> {
        let sessions = Arc::new(Self {
            live: Mutex::new(Live {
                next: 1,
                sessions: HashMap::new(),
            }),
        });

        if tokio::runtime::Handle::try_current().is_ok() {
            tokio::spawn(reap(Arc::downgrade(&sessions), idle));
        }

        sessions
    }

    /// Starts `command` for `owner`; returns its number and the session.
    pub fn start(
        &self,
        owner: O,
        command: tokio::process::Command,
        line: impl Into<String>,
        cwd: impl Into<String>,
    ) -> io::Result<(u32, Arc<Session>)> {
        let session = Session::start(command, line, cwd)?;
        let mut live = self.lock();
        let number = live.next;
        live.next = live.next.wrapping_add(1).max(1);
        live.sessions.insert(number, (owner, session.clone()));

        Ok((number, session))
    }

    /// Session `number`, if `owner` owns it.
    pub fn get(&self, owner: &O, number: u32) -> Option<Arc<Session>> {
        self.lock()
            .sessions
            .get(&number)
            .filter(|(of, _)| of == owner)
            .map(|(_, session)| session.clone())
    }

    /// Stops session `number` of `owner` and forgets it, zeroing its
    /// secrets. Whether there was one.
    pub fn stop(&self, owner: &O, number: u32) -> bool {
        let mut live = self.lock();

        if !live
            .sessions
            .get(&number)
            .is_some_and(|(of, _)| of == owner)
        {
            return false;
        }

        let removed = live.sessions.remove(&number);
        drop(live);

        if let Some((_, session)) = removed {
            session.stop();
        }

        true
    }

    /// Stops and forgets every session of `owner`.
    pub fn stop_all(&self, owner: &O) {
        let mut live = self.lock();
        let numbers: Vec<u32> = live
            .sessions
            .iter()
            .filter(|(_, (of, _))| of == owner)
            .map(|(number, _)| *number)
            .collect();
        let removed: Vec<_> = numbers
            .iter()
            .filter_map(|number| live.sessions.remove(number))
            .collect();
        drop(live);

        for (_, session) in removed {
            session.stop();
        }
    }

    /// The secrets typed into the sessions `owns` picks, to hide them from
    /// everything else the assistant reads.
    pub fn secrets(&self, owns: impl Fn(&O) -> bool) -> Vec<SecretString> {
        let sessions: Vec<Arc<Session>> = self
            .lock()
            .sessions
            .values()
            .filter(|(of, _)| owns(of))
            .map(|(_, session)| session.clone())
            .collect();

        sessions
            .iter()
            .flat_map(|session| session.secrets())
            .collect()
    }

    /// Stops and forgets the sessions left alone for `idle`.
    fn reap_idle(&self, idle: Duration) {
        let mut live = self.lock();
        let stale: Vec<u32> = live
            .sessions
            .iter()
            .filter(|(_, (_, session))| session.last_used().elapsed() >= idle)
            .map(|(number, _)| *number)
            .collect();
        let removed: Vec<_> = stale
            .iter()
            .filter_map(|number| live.sessions.remove(number))
            .collect();
        drop(live);

        for (_, session) in removed {
            session.stop();
        }
    }

    fn lock(&self) -> MutexGuard<'_, Live<O>> {
        self.live.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

async fn reap<O: Clone + PartialEq + Send + 'static>(sessions: Weak<Sessions<O>>, idle: Duration) {
    let every = REAP_EVERY.min(idle);

    loop {
        tokio::time::sleep(every).await;
        let Some(sessions) = sessions.upgrade() else {
            return;
        };
        sessions.reap_idle(idle);
    }
}

#[cfg(test)]
#[path = "tests/registry.rs"]
mod tests;
