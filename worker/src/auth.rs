//! Accounts, sessions and request hardening (Cloudflare Workers edition).
//!
//! - Passwords: PBKDF2-HMAC-SHA256, 100 000 iterations (the Workers WebCrypto maximum), 16-byte
//!   salt, computed by the runtime's native WebCrypto. Set only from the terminal (tools/admin),
//!   never over the web. Hashes from the Mac version (Argon2id) are still accepted once and
//!   upgraded to PBKDF2 on that first successful login.
//! - Sessions: 256-bit random token in an HttpOnly `__Host-` Secure cookie; only its SHA-256 is
//!   stored. 7-day absolute, 3-day idle expiry. Logout deletes it.
//! - Brute force: per-IP (10) and per-username (5) failure windows of 15 min, kept in D1 so every
//!   Worker instance sees them, plus a 10/min per-IP Workers rate limit on POST /login. Unknown
//!   users still pay a hash.
//!   The per-username window counts only failures from IPs that have NOT signed in successfully
//!   as that user in the last 30 days, and it never blocks such a known IP. Why: a hard
//!   per-username lock lets anyone on the internet lock the owner out by typing wrong passwords;
//!   with this rule the attacker only locks out *new* IPs (themselves), while the owner's phone
//!   and the restaurant's Wi-Fi keep working. A guesser on a known IP is still held by the
//!   per-IP window. Chosen over exponential backoff because it needs no new table (login_events
//!   already records ok logins per IP; migration 0008 indexes it) and is easy to reason about.
//! - Roles: `users.superadmin` may do everything; otherwise `user_restaurants`
//!   gives `owner` (dashboard, settings, imports, QR, reset) or `staff` (tablet only) per
//!   restaurant. See `role_for` and lib.rs `require`.
//! - CSRF: state-changing requests must come from our own origin (Origin/Referer check),
//!   plus SameSite=Lax cookies.

use crate::{db, now_ms, q};
use js_sys::{Array, Function, Object, Reflect, Uint8Array};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use worker::{D1Database, Headers, Result};

pub const SESSION_ABS_MS: i64 = 7 * 86_400_000;
pub const SESSION_IDLE_MS: i64 = 3 * 86_400_000;
pub const PBKDF2_ITER: u32 = 100_000;
const WINDOW_MS: i64 = 15 * 60_000;
/// An IP that signed in successfully as a user within this window is "known" for that user.
pub const KNOWN_IP_MS: i64 = 30 * 86_400_000;

/// A signed-in account.
#[derive(Clone, Debug)]
pub struct Who {
    pub id: i64,
    #[allow(dead_code)] // handy in logs
    pub name: String,
    pub superadmin: bool,
}

/// Access to one restaurant. Ordered: Owner includes everything Staff may do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    Staff,
    Owner,
}

impl Role {
    pub fn parse(s: &str) -> Option<Role> {
        match s {
            "owner" => Some(Role::Owner),
            "staff" => Some(Role::Staff),
            _ => None,
        }
    }
}

pub fn valid_username(u: &str) -> bool {
    (2..=32).contains(&u.len()) && u.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}

pub fn sha256_hex(s: &str) -> String {
    hex(&Sha256::digest(s.as_bytes()))
}

pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::getrandom(&mut b).expect("random");
    b
}

pub fn new_token() -> String {
    hex(&random_bytes::<32>())
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn js_err(e: JsValue) -> worker::Error {
    worker::Error::JsError(format!("{e:?}"))
}

/// PBKDF2-HMAC-SHA256 through the runtime's WebCrypto (native code, far faster than wasm).
async fn pbkdf2(pw: &str, salt: &[u8], iter: u32) -> Result<Vec<u8>> {
    let crypto = Reflect::get(&js_sys::global(), &"crypto".into()).map_err(js_err)?;
    let subtle = Reflect::get(&crypto, &"subtle".into()).map_err(js_err)?;
    let call = |name: &str, args: Array| -> Result<js_sys::Promise> {
        let f: Function = Reflect::get(&subtle, &name.into()).map_err(js_err)?.dyn_into().map_err(js_err)?;
        f.apply(&subtle, &args).map_err(js_err)?.dyn_into().map_err(js_err)
    };
    let usages = Array::of1(&"deriveBits".into());
    let key = JsFuture::from(call(
        "importKey",
        Array::of5(&"raw".into(), &Uint8Array::from(pw.as_bytes()).into(), &"PBKDF2".into(), &JsValue::FALSE, &usages),
    )?)
    .await
    .map_err(js_err)?;
    let params = Object::new();
    Reflect::set(&params, &"name".into(), &"PBKDF2".into()).map_err(js_err)?;
    Reflect::set(&params, &"hash".into(), &"SHA-256".into()).map_err(js_err)?;
    Reflect::set(&params, &"salt".into(), &Uint8Array::from(salt).into()).map_err(js_err)?;
    Reflect::set(&params, &"iterations".into(), &JsValue::from_f64(iter as f64)).map_err(js_err)?;
    let bits = JsFuture::from(call("deriveBits", Array::of3(&params, &key, &JsValue::from_f64(256.0)))?).await.map_err(js_err)?;
    Ok(Uint8Array::new(&bits).to_vec())
}

/// `pbkdf2-sha256$<iterations>$<salt hex>$<hash hex>` (same format the terminal tool writes).
pub async fn hash_password(pw: &str) -> Result<String> {
    let salt = random_bytes::<16>();
    let h = pbkdf2(pw, &salt, PBKDF2_ITER).await?;
    Ok(format!("pbkdf2-sha256${PBKDF2_ITER}${}${}", hex(&salt), hex(&h)))
}

pub enum Verify {
    Ok,
    /// Correct, but stored with the old scheme: re-hash and save.
    OkUpgrade,
    Bad,
}

pub async fn verify_password(stored: &str, pw: &str) -> Verify {
    if let Some(rest) = stored.strip_prefix("pbkdf2-sha256$") {
        let mut p = rest.split('$');
        let (Some(it), Some(salt), Some(h)) = (p.next(), p.next(), p.next()) else { return Verify::Bad };
        let (Ok(it), Some(salt), Some(h)) = (it.parse::<u32>(), unhex(salt), unhex(h)) else { return Verify::Bad };
        return match pbkdf2(pw, &salt, it.min(PBKDF2_ITER)).await {
            Ok(got) if ct_eq(&got, &h) => Verify::Ok,
            _ => Verify::Bad,
        };
    }
    if stored.starts_with("$argon2") {
        use argon2::{PasswordHash, PasswordVerifier};
        let ok = PasswordHash::new(stored).map(|h| argon2::Argon2::default().verify_password(pw.as_bytes(), &h).is_ok()).unwrap_or(false);
        return if ok { Verify::OkUpgrade } else { Verify::Bad };
    }
    Verify::Bad
}

/// Spend the same time as a real check when the username does not exist.
pub async fn dummy_verify(pw: &str) {
    let _ = pbkdf2(pw, b"mesaviva-timing!", PBKDF2_ITER).await;
}

pub const COOKIE: &str = "__Host-mv_session";

pub fn session_cookie(token: &str, max_age_s: i64) -> String {
    format!("{COOKIE}={token}; Path=/; HttpOnly; SameSite=Lax; Secure; Max-Age={max_age_s}")
}

pub fn token_from(h: &Headers) -> Option<String> {
    let c = h.get("cookie").ok()??;
    c.split(';').find_map(|kv| {
        let (k, v) = kv.trim().split_once('=')?;
        (k == COOKIE && v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit())).then(|| v.to_string())
    })
}

/// Returns the account for a valid session and refreshes its idle timer.
pub async fn session_user(db: &D1Database, token: &str) -> Result<Option<Who>> {
    #[derive(Deserialize)]
    struct Row {
        id: f64,
        username: String,
        superadmin: f64,
        last_seen: f64,
        expires_at: f64,
    }
    let h = sha256_hex(token);
    let now = now_ms();
    let row: Option<Row> = db::first(q!(
        db,
        "SELECT u.id, u.username, u.superadmin, s.last_seen, s.expires_at FROM auth_sessions s JOIN users u ON u.id=s.user_id WHERE s.token_hash=?1",
        h.as_str()
    ))
    .await?;
    match row {
        Some(r) if (r.expires_at as i64) > now && now - (r.last_seen as i64) < SESSION_IDLE_MS => {
            if now - r.last_seen as i64 > 300_000 {
                db::run(q!(db, "UPDATE auth_sessions SET last_seen=?1 WHERE token_hash=?2", now, h.as_str())).await?;
            }
            Ok(Some(Who { id: r.id as i64, name: r.username, superadmin: r.superadmin != 0.0 }))
        }
        Some(_) => {
            db::run(q!(db, "DELETE FROM auth_sessions WHERE token_hash=?1", h.as_str())).await?;
            Ok(None)
        }
        None => Ok(None),
    }
}

/// Client IP as seen by Cloudflare (set by the edge, cannot be spoofed by the client).
pub fn client_ip(h: &Headers) -> String {
    h.get("cf-connecting-ip").ok().flatten().unwrap_or_else(|| "local".into()).chars().take(45).collect()
}

/// The user's role at restaurant `slug` (superadmins are handled by the caller).
pub async fn role_for(db: &D1Database, user_id: i64, slug: &str) -> Result<Option<Role>> {
    #[derive(Deserialize)]
    struct R {
        role: String,
    }
    let r: Option<R> = db::first(q!(
        db,
        "SELECT ur.role FROM user_restaurants ur JOIN restaurants r ON r.id=ur.restaurant_id WHERE ur.user_id=?1 AND r.slug=?2",
        user_id,
        slug
    ))
    .await?;
    Ok(r.and_then(|r| Role::parse(&r.role)))
}

/// Every restaurant the user has a role at: (slug, role).
pub async fn roles_of(db: &D1Database, user_id: i64) -> Result<Vec<(String, Role)>> {
    #[derive(Deserialize)]
    struct R {
        slug: String,
        role: String,
    }
    let rows: Vec<R> = db::all(q!(db, "SELECT r.slug, ur.role FROM user_restaurants ur JOIN restaurants r ON r.id=ur.restaurant_id WHERE ur.user_id=?1", user_id)).await?;
    Ok(rows.into_iter().filter_map(|r| Some((r.slug, Role::parse(&r.role)?))).collect())
}

/// Has this IP signed in successfully as `user` in the last 30 days?
pub async fn known_ip(db: &D1Database, user: &str, ip: &str) -> Result<bool> {
    #[derive(Deserialize)]
    struct R {
        #[allow(dead_code)]
        x: f64,
    }
    let r: Option<R> = db::first(q!(
        db,
        "SELECT 1 AS x FROM login_events WHERE username=?1 AND ip=?2 AND ok=1 AND ts>?3 LIMIT 1",
        user,
        ip,
        now_ms() - KNOWN_IP_MS
    ))
    .await?;
    Ok(r.is_some())
}

// ---------- brute-force windows (D1) ----------

pub async fn blocked(db: &D1Database, key: &str, max: i64) -> Result<bool> {
    #[derive(Deserialize)]
    struct R {
        n: f64,
        since: f64,
    }
    let r: Option<R> = db::first(q!(db, "SELECT n, since FROM login_throttle WHERE key=?1", key)).await?;
    Ok(matches!(r, Some(r) if r.n as i64 >= max && now_ms() - (r.since as i64) < WINDOW_MS))
}

pub async fn fail(db: &D1Database, key: &str) -> Result<()> {
    let now = now_ms();
    db::run(q!(
        db,
        "INSERT INTO login_throttle(key,n,since) VALUES(?1,1,?2)
         ON CONFLICT(key) DO UPDATE SET
           n = CASE WHEN ?2 - since >= ?3 THEN 1 ELSE n + 1 END,
           since = CASE WHEN ?2 - since >= ?3 THEN ?2 ELSE since END",
        key,
        now,
        WINDOW_MS
    ))
    .await?;
    Ok(())
}

pub async fn clear(db: &D1Database, key: &str) -> Result<()> {
    db::run(q!(db, "DELETE FROM login_throttle WHERE key=?1", key)).await.map(|_| ())
}

/// Same-origin check for state-changing requests.
pub fn same_origin(h: &Headers, allowed: &[String]) -> bool {
    let src = h.get("origin").ok().flatten().or_else(|| {
        let r = h.get("referer").ok().flatten()?;
        let (scheme, rest) = r.split_once("://")?;
        Some(format!("{scheme}://{}", rest.split('/').next()?))
    });
    match src {
        Some(o) => allowed.iter().any(|a| a.eq_ignore_ascii_case(&o)),
        None => false,
    }
}
