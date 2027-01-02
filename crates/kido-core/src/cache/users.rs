//! One copy of each user for everything that is kept. Somebody in fifty servers would otherwise be there fifty times.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use super::memory::IdMap;
use crate::model::User;

const PARTS: usize = 16;
/// Users that a part has before it looks for those that nothing uses anymore.
const FEW: usize = 256;

static USERS: [Mutex<Part>; PARTS] = [const { Mutex::new(Part::new()) }; PARTS];

struct Part {
    users: IdMap<Weak<User>>,
    /// The number of users at which to clean up.
    full: usize,
}

impl Part {
    const fn new() -> Self {
        Self { users: HashMap::with_hasher(std::hash::BuildHasherDefault::new()), full: FEW }
    }

    fn share(&mut self, user: &User, make: impl FnOnce() -> Arc<User>) -> Arc<User> {
        if let Some(known) = self.users.get(&user.id.get()).and_then(Weak::upgrade)
            && *known == *user
        {
            return known;
        }
        if self.users.len() >= self.full {
            self.users.retain(|_, user| user.strong_count() > 0);
            self.full = (2 * self.users.len()).max(FEW);
        }
        let user = make();
        self.users.insert(user.id.get(), Arc::downgrade(&user));
        user
    }
}

/// The one that is already kept if nothing about the user changed, otherwise what `make` returns.
pub(super) fn share(user: &User, make: impl FnOnce() -> Arc<User>) -> Arc<User> {
    let Some(part) = USERS.get(user.id.get() as usize % PARTS) else { return make() };
    part.lock().unwrap_or_else(PoisonError::into_inner).share(user, make)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::UserId;

    fn user(id: u64, name: &str) -> Arc<User> {
        Arc::new(User { id: UserId::new(id), username: name.to_owned(), ..User::default() })
    }

    #[test]
    fn the_same_user_is_there_once() {
        let mut part = Part::new();
        let mut share = |user: Arc<User>| part.share(&user.clone(), || user);
        let first = share(user(1, "mia"));
        assert!(Arc::ptr_eq(&first, &share(user(1, "mia"))));
        let renamed = share(user(1, "maya"));
        assert_eq!((&*first.username, &*renamed.username), ("mia", "maya"));
        assert!(Arc::ptr_eq(&renamed, &share(user(1, "maya"))));
    }

    #[test]
    fn users_that_are_gone_take_no_space() {
        let mut part = Part::new();
        let kept: Vec<_> = (0..100).map(|id| user(id, "kept")).map(|user| part.share(&user.clone(), || user)).collect();
        for id in 100..10_000 {
            let user = user(id, "gone");
            part.share(&user.clone(), || user);
        }
        assert!(part.users.len() <= FEW, "{}", part.users.len());
        assert!(kept.iter().all(|user| part.users.contains_key(&user.id.get())));
    }
}
