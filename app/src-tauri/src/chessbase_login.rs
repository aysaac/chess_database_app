//! The login to ChessBase's cloud (NET-15): the token ChessBase gave for
//! the name and password, kept in the OS's credential store as the Lichess
//! login's is (`lichess.rs`), or for this session only where there's none.
//! The settings keep who is logged in, never the token; the password is
//! sent once and kept nowhere.
//!
//! Debug builds take `CHESSDB_CHESSBASE_LOGIN` and
//! `CHESSDB_CHESSBASE_SOCKET` as ChessBase's addresses (a smoke run's
//! stand-in).

use std::sync::{Mutex, MutexGuard, OnceLock};

use chess_net::Token;
use chess_net::chessbase::{ChessBase, CloudLogin};
use keyring_core::Entry;

use crate::dto::chessbase::ChessBaseAccountDto;
use crate::error::{AppError, AppResult, ErrorCode};
use crate::lichess::{Kept, store_entry};
use crate::state::AppState;

/// The credential store's entry for it (the service is the app's).
const ACCOUNT: &str = "chessbase";

#[derive(Default)]
pub struct Cloud {
    chessbase: OnceLock<ChessBase>,
    /// The login, once known this session, and where its token is kept.
    login: Mutex<Option<(CloudLogin, Kept)>>,
    /// The credential store's entry, opened the first time it's needed.
    entry: OnceLock<Option<Entry>>,
    /// Held while the login is read, kept or forgotten.
    gate: Mutex<()>,
}

impl Cloud {
    pub fn chessbase(&self) -> &ChessBase {
        self.chessbase.get_or_init(|| {
            let var = |name: &str| std::env::var(name).ok().filter(|_| cfg!(debug_assertions));
            match (var("CHESSDB_CHESSBASE_LOGIN"), var("CHESSDB_CHESSBASE_SOCKET")) {
                (Some(login), Some(socket)) => ChessBase::with_servers(&login, &socket),
                _ => ChessBase::default(),
            }
        })
    }

    fn entry(&self) -> Option<&Entry> {
        self.entry.get_or_init(|| store_entry(ACCOUNT)).as_ref()
    }

    fn gate(&self) -> MutexGuard<'_, ()> {
        self.gate.lock().expect("chessbase gate")
    }

    fn known(&self) -> MutexGuard<'_, Option<(CloudLogin, Kept)>> {
        self.login.lock().expect("chessbase lock")
    }
}

/// Who is logged in, without reading the credential store.
pub fn account(state: &AppState) -> ChessBaseAccountDto {
    let known = state.cloud.known().as_ref().map(|(l, kept)| (l.user.clone(), *kept == Kept::Store));
    let known =
        known.or_else(|| state.settings.lock().expect("settings lock").chessbase.clone().map(|u| (u, true)));
    ChessBaseAccountDto { kept: known.as_ref().is_some_and(|k| k.1), user: known.map(|k| k.0) }
}

/// The login, reading the token from the credential store the first time.
/// `None` when nobody is logged in, or the store no longer has the token
/// (which logs out). A store that can't be read is an error and leaves the
/// login as it is.
pub fn login(state: &AppState) -> AppResult<Option<CloudLogin>> {
    let _gate = state.cloud.gate();
    if let Some((login, _)) = state.cloud.known().as_ref() {
        return Ok(Some(login.clone()));
    }
    let Some(user) = state.settings.lock().expect("settings lock").chessbase.clone() else { return Ok(None) };
    let unreadable = |why: &str| {
        AppError::new(
            ErrorCode::Login,
            format!(
                "the app couldn't read its ChessBase login from the system's keyring ({why}). Unlock the keyring and try again, or log out"
            ),
        )
    };
    let Some(entry) = state.cloud.entry() else { return Err(unreadable("it isn't running")) };
    match entry.get_password() {
        Ok(token) => {
            let login = CloudLogin { user, token: Token::new(&token) };
            *state.cloud.known() = Some((login.clone(), Kept::Store));
            Ok(Some(login))
        }
        Err(keyring_core::Error::NoEntry) => {
            log::info!("the ChessBase token is gone from the credential store: logged out");
            state.update_settings(|s| s.chessbase = None);
            Ok(None)
        }
        Err(e) => {
            log::warn!("couldn't read the ChessBase token: {e}");
            Err(unreadable(&e.to_string()))
        }
    }
}

/// Keeps a new login: the token in the credential store if there's one
/// (else for this session), who it's for in the settings.
pub fn keep(state: &AppState, login: CloudLogin) {
    let _gate = state.cloud.gate();
    let kept = match state.cloud.entry().map(|e| e.set_password(login.token.secret())) {
        Some(Ok(())) => Kept::Store,
        Some(Err(e)) => {
            log::warn!(
                "couldn't keep the ChessBase token in the credential store ({e}): it lasts this session"
            );
            delete_stored(state);
            Kept::Session
        }
        None => Kept::Session,
    };
    let user = (kept == Kept::Store).then(|| login.user.clone());
    state.update_settings(|s| s.chessbase = user);
    *state.cloud.known() = Some((login, kept));
}

fn delete_stored(state: &AppState) {
    if let Some(entry) = state.cloud.entry() {
        match entry.delete_credential() {
            Ok(()) | Err(keyring_core::Error::NoEntry) => {}
            Err(e) => log::warn!("couldn't delete the ChessBase token from the credential store: {e}"),
        }
    }
}

/// Logs out: forgets the token. The databases here stay.
pub fn forget(state: &AppState) {
    let _gate = state.cloud.gate();
    *state.cloud.known() = None;
    delete_stored(state);
    state.update_settings(|s| s.chessbase = None);
}

/// Forgets the login whose token ChessBase turned down, if it's still the
/// one kept.
pub fn forget_rejected(state: &AppState, token: &Token) {
    let current = state.cloud.known().as_ref().map(|(l, _)| l.token.clone());
    if current.as_ref() == Some(token) {
        log::info!("ChessBase no longer takes the login: forgetting it");
        forget(state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_login_is_kept_read_back_and_forgotten() {
        let state = AppState::default();
        let store = keyring_core::mock::Store::new().unwrap();
        let store: std::sync::Arc<keyring_core::CredentialStore> = store;
        let _ = state.cloud.entry.set(store.build("dev.chessdb.desktop", ACCOUNT, None).ok());
        assert_eq!(login(&state).unwrap(), None);
        let new = CloudLogin { user: "Tester".into(), token: Token::new("t1") };
        keep(&state, new.clone());
        assert_eq!(state.settings.lock().unwrap().chessbase.as_deref(), Some("Tester"));
        // After a restart: read from the store.
        *state.cloud.known() = None;
        assert_eq!(login(&state).unwrap(), Some(new));
        assert_eq!((account(&state).user.as_deref(), account(&state).kept), (Some("Tester"), true));
        forget_rejected(&state, &Token::new("another"));
        assert!(login(&state).unwrap().is_some());
        forget_rejected(&state, &Token::new("t1"));
        assert_eq!(login(&state).unwrap(), None);
        assert_eq!(account(&state).user, None);
    }
}
