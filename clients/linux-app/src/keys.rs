//! Secret storage (Linux Secret Service via `zbus`, plus `KeyDraft` UI state).
//!
//! Keys are stored with attributes `{service: "ai.freefall.app", account: <ENV_VAR>}`
//! (service overridable via `FREEFALL_KEYCHAIN_SERVICE`). Keys are never written to
//! files or logs.

use std::collections::BTreeMap;

pub fn service_name() -> String {
    std::env::var("FREEFALL_KEYCHAIN_SERVICE")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "ai.freefall.app".to_string())
}

/// UI draft state for pasting/replacing an API key (`KeychainDraft.swift`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyDraft {
    pub value: String,
    pub replacing: bool,
    pub save_failed: bool,
}

impl KeyDraft {
    pub fn can_save(&self) -> bool {
        !self.value.trim().is_empty()
    }

    pub fn begin_replacement(&mut self) {
        self.value.clear();
        self.replacing = true;
        self.save_failed = false;
    }

    pub fn reset(&mut self) {
        self.value.clear();
        self.replacing = false;
        self.save_failed = false;
    }

    /// Persist via `saver`. On success resets draft; on failure keeps `value` and sets `save_failed`.
    pub fn save_with<F>(&mut self, saver: F) -> bool
    where
        F: FnOnce(&str) -> Result<(), String>,
    {
        let trimmed = self.value.trim();
        if trimmed.is_empty() {
            return false;
        }
        match saver(trimmed) {
            Ok(()) => {
                self.reset();
                true
            }
            Err(_) => {
                self.save_failed = true;
                false
            }
        }
    }
}

pub fn has_key(account: &str) -> bool {
    read_key(account).map(|v| !v.trim().is_empty()).unwrap_or(false)
}

pub fn keys_for(accounts: &[&str]) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for &acc in accounts {
        if let Some(val) = read_key(acc)
            && !val.trim().is_empty()
        {
            out.insert(acc.to_string(), val);
        }
    }
    out
}

#[cfg(not(target_os = "linux"))]
pub fn read_key(_account: &str) -> Option<String> {
    None
}

#[cfg(not(target_os = "linux"))]
pub fn save_key(_account: &str, _value: &str) -> Result<(), String> {
    Err("Secret Service is only available on Linux".into())
}

#[cfg(not(target_os = "linux"))]
pub fn delete_key(_account: &str) -> Result<(), String> {
    Ok(())
}

#[cfg(target_os = "linux")]
pub fn read_key(account: &str) -> Option<String> {
    linux_ss::read(&service_name(), account).ok().flatten()
}

#[cfg(target_os = "linux")]
pub fn save_key(account: &str, value: &str) -> Result<(), String> {
    linux_ss::save(&service_name(), account, value)
}

#[cfg(target_os = "linux")]
pub fn delete_key(account: &str) -> Result<(), String> {
    linux_ss::delete(&service_name(), account)
}

#[cfg(target_os = "linux")]
mod linux_ss {
    use std::collections::HashMap;
    use zbus::blocking::{Connection, Proxy};
    use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

    const BUS: &str = "org.freedesktop.secrets";
    const SERVICE_PATH: &str = "/org/freedesktop/secrets";
    const DEFAULT_COLL: &str = "/org/freedesktop/secrets/aliases/default";

    fn open_plain_session(conn: &Connection) -> Result<OwnedObjectPath, String> {
        let proxy = Proxy::new(conn, BUS, SERVICE_PATH, "org.freedesktop.Secret.Service")
            .map_err(|e| e.to_string())?;
        let empty = Value::from("");
        let (_out, session): (OwnedValue, OwnedObjectPath) = proxy
            .call("OpenSession", &("plain", empty))
            .map_err(|e| e.to_string())?;
        Ok(session)
    }

    fn close_session(conn: &Connection, session: &OwnedObjectPath) {
        if let Ok(p) = Proxy::new(conn, BUS, session.as_str(), "org.freedesktop.Secret.Session") {
            let _: Result<(), _> = p.call("Close", &());
        }
    }

    fn search_items(
        conn: &Connection,
        service: &str,
        account: &str,
    ) -> Result<Vec<OwnedObjectPath>, String> {
        let proxy = Proxy::new(conn, BUS, SERVICE_PATH, "org.freedesktop.Secret.Service")
            .map_err(|e| e.to_string())?;
        let mut attrs: HashMap<&str, &str> = HashMap::new();
        attrs.insert("service", service);
        attrs.insert("account", account);
        let (unlocked, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) = proxy
            .call("SearchItems", &(attrs,))
            .map_err(|e| e.to_string())?;
        if !unlocked.is_empty() {
            return Ok(unlocked);
        }
        if !locked.is_empty() {
            let (now_unlocked, _prompt): (Vec<OwnedObjectPath>, OwnedObjectPath) = proxy
                .call("Unlock", &(locked,))
                .map_err(|e| e.to_string())?;
            return Ok(now_unlocked);
        }
        Ok(Vec::new())
    }

    pub fn read(service: &str, account: &str) -> Result<Option<String>, String> {
        let conn = Connection::session().map_err(|e| e.to_string())?;
        let items = search_items(&conn, service, account)?;
        let Some(item_path) = items.first() else {
            return Ok(None);
        };
        let session = open_plain_session(&conn)?;
        let item = Proxy::new(&conn, BUS, item_path.as_str(), "org.freedesktop.Secret.Item")
            .map_err(|e| e.to_string())?;
        let res: Result<(OwnedObjectPath, Vec<u8>, Vec<u8>, String), _> =
            item.call("GetSecret", &(session.clone(),));
        close_session(&conn, &session);
        let (_sess, _params, secret_bytes, _ct) = res.map_err(|e| e.to_string())?;
        let s = String::from_utf8(secret_bytes).map_err(|e| e.to_string())?;
        Ok(Some(s))
    }

    pub fn save(service: &str, account: &str, value: &str) -> Result<(), String> {
        let conn = Connection::session().map_err(|e| e.to_string())?;
        let session = open_plain_session(&conn)?;

        let coll = Proxy::new(&conn, BUS, DEFAULT_COLL, "org.freedesktop.Secret.Collection")
            .map_err(|e| e.to_string())?;

        let mut attrs: HashMap<String, String> = HashMap::new();
        attrs.insert("service".into(), service.into());
        attrs.insert("account".into(), account.into());

        let mut props: HashMap<&str, Value<'_>> = HashMap::new();
        props.insert(
            "org.freedesktop.Secret.Item.Label",
            Value::from(format!("Freefall ({account})")),
        );
        props.insert("org.freedesktop.Secret.Item.Attributes", Value::from(attrs));

        let secret = (
            session.clone(),
            Vec::<u8>::new(),
            value.as_bytes().to_vec(),
            "text/plain".to_string(),
        );
        let res: Result<(OwnedObjectPath, OwnedObjectPath), _> =
            coll.call("CreateItem", &(props, secret, true));
        close_session(&conn, &session);
        res.map(|_| ()).map_err(|e| e.to_string())
    }

    pub fn delete(service: &str, account: &str) -> Result<(), String> {
        let conn = Connection::session().map_err(|e| e.to_string())?;
        let items = search_items(&conn, service, account)?;
        for item_path in items {
            let item = Proxy::new(&conn, BUS, item_path.as_str(), "org.freedesktop.Secret.Item")
                .map_err(|e| e.to_string())?;
            let _: Result<OwnedObjectPath, _> = item.call("Delete", &());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_draft_rejects_whitespace_and_keeps_on_failure() {
        let mut d = KeyDraft {
            value: "   ".into(),
            ..Default::default()
        };
        assert!(!d.can_save());
        assert!(!d.save_with(|_| Ok(())));

        d.value = "  sk-test  ".into();
        assert!(d.can_save());
        assert!(!d.save_with(|_| Err("boom".into())));
        assert!(d.save_failed);
        assert_eq!(d.value, "  sk-test  ");

        let mut saved = String::new();
        assert!(d.save_with(|v| {
            saved = v.to_string();
            Ok(())
        }));
        assert_eq!(saved, "sk-test");
        assert!(!d.save_failed);
        assert!(d.value.is_empty());
    }
}
