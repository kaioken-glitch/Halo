//! Remembered accounts for "Switch account". The list and one refresh token per account
//! live in the OS keychain.

use serde::{Deserialize, Serialize};

use crate::{Client, Session};

const SERVICE: &str = "liquidbars-halo";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedAccount {
    pub id: String,
    pub email: String,
}

fn entry(key: &str) -> Option<keyring::Entry> {
    keyring::Entry::new(SERVICE, key).ok()
}

fn load() -> Vec<SavedAccount> {
    entry("accounts")
        .and_then(|e| e.get_password().ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn store(list: &[SavedAccount]) {
    if let (Some(e), Ok(json)) = (entry("accounts"), serde_json::to_string(list)) {
        if let Err(err) = e.set_password(&json) {
            eprintln!("couldn't store the account list: {err}");
        }
    }
}

fn token_key(id: &str) -> String {
    format!("refresh-token:{id}")
}

impl Client {
    pub fn accounts(&self) -> Vec<SavedAccount> {
        load()
    }

    /// Called by `set_session` before it replaces the session. A new session is remembered;
    /// `None` (sign-out or rejected token) forgets the account that was active.
    pub(crate) fn track(&self, next: &Option<Session>) {
        let mut list = load();
        match next {
            // A session restored at launch has no user yet; the first refresh fills it in.
            Some(s) if !s.user.id.is_empty() => {
                if let Some(e) = entry(&token_key(&s.user.id)) {
                    if let Err(err) = e.set_password(&s.refresh_token) {
                        eprintln!("couldn't store session in the keychain: {err}");
                    }
                }
                match list.iter_mut().find(|a| a.id == s.user.id) {
                    Some(a) => a.email = s.user.email.clone(),
                    None => list.push(SavedAccount {
                        id: s.user.id.clone(),
                        email: s.user.email.clone(),
                    }),
                }
            }
            Some(_) => return,
            None => {
                let Some(old) = self.session().filter(|s| !s.user.id.is_empty()) else {
                    return;
                };
                if let Some(e) = entry(&token_key(&old.user.id)) {
                    let _ = e.delete_credential();
                }
                list.retain(|a| a.id != old.user.id);
            }
        }
        store(&list);
    }

    /// Makes a remembered account the active one. `false` if its token is gone.
    pub async fn switch_to(&self, id: String) -> bool {
        // Wait out any refresh in flight, so it can't overwrite the new session.
        let _guard = self.inner.refresh_lock.lock().await;
        let Some(account) = load().into_iter().find(|a| a.id == id) else {
            return false;
        };
        let Some(token) = entry(&token_key(&id)).and_then(|e| e.get_password().ok()) else {
            return false;
        };
        let mut session = Session::from_refresh_token(token);
        session.user.id = account.id;
        session.user.email = account.email;
        self.set_session(Some(session));
        true
    }
}