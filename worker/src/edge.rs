//! Workers Cache API (per data centre, free, no D1 rows): what diners and staff tablets ask for
//! again and again is answered from here.
//!
//! - Menu payload (restaurant + dishes + translations + sold-out) per restaurant and language:
//!   fresh for `MENU_FRESH_MS`, then reloaded from D1. The copy is kept for a day so the diner
//!   menu still opens while D1 is down or over its daily quota (served stale).
//!   Sold-out switches, settings and resets write a new menu version (`bump_menu`), which makes
//!   every cached copy stale at once in this data centre; other data centres catch up within
//!   `MENU_FRESH_MS`.
//! - Signed-in session -> account (id, name, superadmin) for 60 s, and the account's role per
//!   restaurant for 60 s, keyed by the token's SHA-256 (never the token). Only valid sessions are
//!   cached; logout deletes the session entry. Writes never use these entries (lib.rs
//!   `fresh_auth`), so a revoked session or role cannot change anything; read-only pages and
//!   polls can keep working for up to 60 s in a data centre that cached it.
//! - Table QR SVGs, keyed by a hash of the signed table link, logo and drawing version: the
//!   content never changes for a key, so it is kept for 30 days.
//!
//! Keys are URLs on the request's own origin under `/__mv/` (never routed: only the Cache API
//! sees them). Cache failures are never fatal: a miss just goes to D1.

use crate::auth::{Role, Who};
use crate::db::Menu;
use serde::{Deserialize, Serialize};
use worker::{Cache, Context, Response};

pub const MENU_FRESH_MS: i64 = 45_000;
const MENU_KEEP_S: i64 = 86_400;
const SESSION_S: i64 = 60;
const QR_KEEP_S: i64 = 30 * 86_400;

pub struct Edge {
    /// `scheme://host[:port]` of this request: the key namespace.
    pub origin: String,
}

#[derive(Serialize, Deserialize)]
struct MenuEntry {
    /// When the D1 read for this copy started (ms).
    at: i64,
    m: Menu,
}

#[derive(Serialize, Deserialize)]
struct SessionEntry {
    id: i64,
    name: String,
    su: bool,
    /// When this entry stops being trusted (ms), whatever the cache does with it.
    exp: i64,
}

impl Edge {
    fn key(&self, rest: &str) -> String {
        format!("{}/__mv/{rest}", self.origin)
    }

    async fn get_text(&self, key: &str) -> Option<String> {
        let mut r = Cache::default().get(key, true).await.ok()??;
        r.text().await.ok()
    }

    /// Store in the background (after the response is sent).
    fn put_text(&self, ctx: &Context, key: String, body: String, max_age_s: i64, content_type: &str) {
        let ct = content_type.to_string();
        ctx.wait_until(async move {
            let Ok(mut r) = Response::ok(body) else { return };
            let h = r.headers_mut();
            let _ = h.set("cache-control", &format!("public, max-age={max_age_s}"));
            let _ = h.set("content-type", &ct);
            if let Err(e) = Cache::default().put(key.as_str(), r).await {
                worker::console_warn!("cache put {key}: {e}");
            }
        });
    }

    // ---------- menu ----------

    fn menu_key(&self, slug: &str, lang: &str) -> String {
        self.key(&format!("menu/{}/{lang}", crate::pages::urlenc(slug)))
    }

    fn menu_ver_key(&self, slug: &str) -> String {
        self.key(&format!("menuver/{}", crate::pages::urlenc(slug)))
    }

    /// Cached copy (fresh or not) and whether it is still fresh.
    pub async fn menu(&self, slug: &str, lang: &str, now: i64) -> Option<(Menu, bool)> {
        let e: MenuEntry = serde_json::from_str(&self.get_text(&self.menu_key(slug, lang)).await?).ok()?;
        let ver: i64 = self.get_text(&self.menu_ver_key(slug)).await.and_then(|v| v.trim().parse().ok()).unwrap_or(0);
        let fresh = e.at > ver && now - e.at < MENU_FRESH_MS;
        Some((e.m, fresh))
    }

    pub fn put_menu(&self, ctx: &Context, slug: &str, lang: &str, at: i64, m: &Menu) {
        if let Ok(body) = serde_json::to_string(&MenuEntry { at, m: m.clone() }) {
            self.put_text(ctx, self.menu_key(slug, lang), body, MENU_KEEP_S, "application/json");
        }
    }

    /// The menu changed (sold out, settings, reset): cached copies older than now are stale.
    pub async fn bump_menu(&self, slug: &str, now: i64) {
        let mut r = match Response::ok(now.to_string()) {
            Ok(r) => r,
            Err(_) => return,
        };
        let _ = r.headers_mut().set("cache-control", &format!("public, max-age={MENU_KEEP_S}"));
        // Awaited (not in the background): the next diner request must already see it.
        if let Err(e) = Cache::default().put(self.menu_ver_key(slug).as_str(), r).await {
            worker::console_warn!("cache bump {slug}: {e}");
        }
    }

    // ---------- sessions ----------

    fn session_key(&self, token_hash: &str) -> String {
        self.key(&format!("sess/{token_hash}"))
    }

    pub async fn session(&self, token_hash: &str, now: i64) -> Option<Who> {
        let e: SessionEntry = serde_json::from_str(&self.get_text(&self.session_key(token_hash)).await?).ok()?;
        (e.exp > now).then_some(Who { id: e.id, name: e.name, superadmin: e.su })
    }

    pub fn put_session(&self, ctx: &Context, token_hash: &str, w: &Who, now: i64) {
        let e = SessionEntry { id: w.id, name: w.name.clone(), su: w.superadmin, exp: now + SESSION_S * 1000 };
        if let Ok(body) = serde_json::to_string(&e) {
            self.put_text(ctx, self.session_key(token_hash), body, SESSION_S, "application/json");
        }
    }

    fn role_key(&self, token_hash: &str, slug: &str) -> String {
        self.key(&format!("role/{token_hash}/{}", crate::pages::urlenc(slug)))
    }

    /// `Some(None)`: cached "no role here"; `None`: not cached.
    pub async fn role(&self, token_hash: &str, slug: &str) -> Option<Option<Role>> {
        let v = self.get_text(&self.role_key(token_hash, slug)).await?;
        let (at, role) = v.split_once(' ')?;
        // never trusted longer than a session entry, whatever the cache keeps
        (crate::now_ms() - at.parse::<i64>().ok()? < SESSION_S * 1000).then(|| Role::parse(role))
    }

    pub fn put_role(&self, ctx: &Context, token_hash: &str, slug: &str, r: Option<Role>) {
        let name = match r {
            Some(Role::Owner) => "owner",
            Some(Role::Staff) => "staff",
            None => "none",
        };
        self.put_text(ctx, self.role_key(token_hash, slug), format!("{} {name}", crate::now_ms()), SESSION_S, "text/plain");
    }

    pub async fn forget_session(&self, token_hash: &str) {
        let _ = Cache::default().delete(self.session_key(token_hash).as_str(), true).await;
    }

    // ---------- table QR codes ----------

    /// `id`: hash of everything the drawing depends on (lib.rs qr_svgs).
    pub fn qr_key(&self, slug: &str, table: i64, id: &str) -> String {
        self.key(&format!("qr/{}/{table}/{id}", crate::pages::urlenc(slug)))
    }

    pub async fn qr(&self, key: &str) -> Option<String> {
        self.get_text(key).await.filter(|s| s.starts_with("<svg"))
    }

    pub fn put_qr(&self, ctx: &Context, key: String, svg: String) {
        self.put_text(ctx, key, svg, QR_KEEP_S, "image/svg+xml");
    }
}
