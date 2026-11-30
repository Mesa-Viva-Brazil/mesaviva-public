//! Signed table links and diner session ids, keyed by the Worker secret MV_TABLE_KEY
//! (`wrangler secret put MV_TABLE_KEY`; locally from .dev.vars). The maths lives in
//! mesaviva_core::sec. Without the secret nothing verifies: menus still open for browsing,
//! but orders, waiter calls and analytics events are refused (fail closed).

use mesaviva_core::sec;
use std::cell::RefCell;

thread_local! {
    // Same value for every request of this Worker; set at the top of each fetch.
    static KEY: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

pub fn init(key: Option<String>) {
    KEY.with(|k| *k.borrow_mut() = key.map(|s| s.into_bytes()).filter(|b| b.len() >= sec::MIN_KEY_LEN).unwrap_or_default());
}

fn with<T>(f: impl FnOnce(&[u8]) -> T) -> T {
    KEY.with(|k| f(&k.borrow()))
}

pub fn configured() -> bool {
    with(|k| !k.is_empty())
}

/// `k` for the table's link, if a key is configured.
pub fn table_token(slug: &str, table: i64) -> Option<String> {
    with(|k| sec::table_token(k, slug, table))
}

pub fn table_ok(slug: &str, table: i64, k: Option<&str>) -> bool {
    with(|key| sec::table_token_ok(key, slug, table, k))
}

/// `?mesa=N&k=…` (or just `?mesa=N` without a key).
pub fn table_query(slug: &str, table: i64) -> String {
    match table_token(slug, table) {
        Some(k) => format!("mesa={table}&k={k}"),
        None => format!("mesa={table}"),
    }
}

/// A fresh server-issued diner session id bound to this restaurant and table.
pub fn new_sid(slug: &str, table: i64) -> String {
    let raw = uuid::Uuid::new_v4().simple().to_string();
    with(|k| sec::sign_sid(k, &raw, slug, table))
}

pub fn sid_ok(sid: &str, slug: &str, table: i64) -> bool {
    with(|k| sec::sid_ok(k, sid, slug, table))
}
