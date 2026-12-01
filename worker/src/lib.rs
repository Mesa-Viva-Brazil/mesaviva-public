//! Mesa Viva on Cloudflare Workers: diner AR menu, staff tablet, owner dashboard and APIs.
//! Rust compiled to wasm; data in D1; /static/* served by Workers static assets (never reaches
//! this code). See wrangler.toml.

mod analytics;
mod auth;
mod custos;
mod db;
mod edge;
mod i18n;
mod impostos;
mod ledger;
mod pages;
mod qr;
mod sign;
mod vendas;

use auth::Role;
use mesaviva_core::*;
use serde::Deserialize;
use serde_json::json;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use worker::*;

/// Bump when static JS/CSS change (static files are cached for a day).
pub const ASSET_V: &str = "32";

pub fn now_ms() -> i64 {
    js_sys::Date::now() as i64
}

struct App {
    db: D1Database,
    /// Pre-launch: every page and API needs a signed-in user (static 3D files stay public).
    private: bool,
    origins: Vec<String>,
    /// Address printed in table QR codes (the public site, or this request's origin locally).
    public_origin: String,
    /// Key for the local simulator (`x-key`): read only when MV_DEV=1, so production ignores it.
    api_key: Option<String>,
    dev: bool,
    /// Writes (POST etc.) skip the 60 s session/role cache and check D1, so a deleted,
    /// signed-out or revoked account cannot change anything once revoked; read-only polls
    /// stay cached (staff tablets poll every few seconds) and expire within 60 s.
    fresh_auth: bool,
    /// Per-request caches: the signed-in account and its role per restaurant slug.
    who: RefCell<Option<Option<auth::Who>>>,
    roles: RefCell<HashMap<String, Option<Role>>>,
    /// Local development only (`MV_DEV=1` in .dev.vars): `?_d1fail=1` makes the diner menu's D1
    /// read fail as if D1 were down or over its daily quota (tools/e2e/check.mjs perf checks).
    d1fail: bool,
    /// Workers Cache API: menu payloads, sessions, QR codes (edge.rs).
    edge: edge::Edge,
    ctx: Context,
}

impl App {
    fn api_key_ok(&self, h: &Headers) -> bool {
        sec::api_key_ok(self.dev, self.api_key.as_deref(), h.get("x-key").ok().flatten().as_deref())
    }
    async fn user(&self, h: &Headers) -> Option<auth::Who> {
        self.user_checked(h).await.ok().flatten()
    }
    /// Like `user`, but a database failure is an error, not "signed out" (so a D1 outage
    /// shows the error page instead of bouncing everyone to the login form).
    async fn user_checked(&self, h: &Headers) -> Result<Option<auth::Who>> {
        let cached = self.who.borrow().clone();
        if let Some(w) = cached {
            return Ok(w);
        }
        let w = if self.api_key_ok(h) {
            // the local simulator (MV_DEV only) acts as a superadmin
            Some(auth::Who { id: 0, name: "api".into(), superadmin: true })
        } else if let Some(t) = auth::token_from(h) {
            // Staff tablets poll every few seconds: a valid session is trusted from the Cache API
            // for 60 s (keyed by the token's hash) instead of two D1 rows per request.
            let th = auth::sha256_hex(&t);
            let now = now_ms();
            let hit = if self.fresh_auth { None } else { self.edge.session(&th, now).await };
            match hit {
                Some(w) => Some(w),
                None => {
                    let w = auth::session_user(&self.db, &t).await?;
                    if let Some(w) = &w {
                        self.edge.put_session(&self.ctx, &th, w, now);
                    }
                    w
                }
            }
        } else {
            None
        };
        *self.who.borrow_mut() = Some(w.clone());
        Ok(w)
    }
}

/// The one access check for restaurant pages and APIs: signed in, and either a superadmin or
/// holding at least `need` at `slug`. Err("401") when signed out, Err("403:...") otherwise.
/// `route` runs it for every /admin, /api/admin, /staff and /api/staff path before the
/// handler; handlers call it again (cached, no extra D1 read) so moving a route stays safe.
async fn require(app: &App, h: &Headers, slug: &str, need: Role) -> Result<auth::Who> {
    let Some(who) = app.user_checked(h).await? else { return Err(Error::RustError("401".into())) };
    if who.superadmin {
        return Ok(who);
    }
    let cached = app.roles.borrow().get(slug).copied();
    let role = match cached {
        Some(r) => r,
        None => {
            // Per request, and in the Cache API for 60 s like the session itself (edge.rs).
            let th = auth::token_from(h).map(|t| auth::sha256_hex(&t));
            let hit = match &th {
                Some(th) if !app.fresh_auth => app.edge.role(th, slug).await,
                _ => None,
            };
            let r = match hit {
                Some(r) => r,
                None => {
                    let r = auth::role_for(&app.db, who.id, slug).await?;
                    if let Some(th) = &th {
                        app.edge.put_role(&app.ctx, th, slug, r);
                    }
                    r
                }
            };
            app.roles.borrow_mut().insert(slug.to_string(), r);
            r
        }
    };
    if role.is_some_and(|r| r >= need) {
        Ok(who)
    } else {
        Err(Error::RustError("403:sem acesso a este restaurante".into()))
    }
}

/// Role a path needs: the staff tablet (page and APIs) needs Staff; the owner's dashboard,
/// QR codes, settings, reports, imports and reset need Owner. Everything under these
/// prefixes is covered, including routes added later.
fn scope<'a>(seg: &[&'a str]) -> Option<(&'a str, Role)> {
    match seg {
        ["staff", _, "manifest.webmanifest"] => None, // no restaurant data; fetched without cookies
        ["staff", slug, ..] | ["api", "staff", slug, ..] => Some((slug, Role::Staff)),
        ["admin", slug, ..] | ["api", "admin", slug, ..] => Some((slug, Role::Owner)),
        _ => None,
    }
}

/// Diner-facing menu, localized: from the Cache API while fresh (edge.rs), else from D1 (and
/// cached again). If D1 fails (outage, daily quota) the last cached copy is served instead.
/// `None`: no such restaurant.
async fn diner_menu(app: &App, slug: &str, lang: i18n::Lang) -> Result<Option<db::Menu>> {
    if !valid_id(slug) {
        return Ok(None);
    }
    let now = now_ms();
    let cached = app.edge.menu(slug, lang.code(), now).await;
    if let Some((m, true)) = &cached {
        if !app.d1fail {
            return Ok(Some(m.clone()));
        }
    }
    let loaded = if app.d1fail {
        Err(Error::RustError("D1_ERROR: exceeded the daily row read limit (simulated by ?_d1fail=1) 7500".into()))
    } else {
        match db::menu(&app.db, slug).await {
            Ok(Some(mut m)) => {
                db::localize(&app.db, &mut m, lang).await;
                Ok(Some(m))
            }
            other => other,
        }
    };
    match (loaded, cached) {
        (Ok(Some(m)), _) => {
            app.edge.put_menu(&app.ctx, slug, lang.code(), now, &m);
            Ok(Some(m))
        }
        (Ok(None), _) => Ok(None),
        (Err(e), Some((m, _))) => {
            console_warn!("menu {slug}: D1 failed ({e}); serving the cached copy");
            Ok(Some(m))
        }
        (Err(e), None) => Err(e),
    }
}

// ---------- responses ----------

fn html(m: maud::Markup) -> Result<Response> {
    Response::from_html(m.into_string())
}

fn text(status: u16, msg: &str) -> Result<Response> {
    Ok(Response::ok(msg)?.with_status(status))
}

fn redirect(to: &str, status: u16) -> Result<Response> {
    let mut r = Response::empty()?.with_status(status);
    r.headers_mut().set("location", to)?;
    Ok(r)
}

/// Diner pages: say which language this is, and remember a language the visitor just picked.
fn with_lang(mut r: Response, lang: i18n::Lang, picked: bool, url: &Url) -> Result<Response> {
    let h = r.headers_mut();
    h.set("content-language", lang.tag())?;
    h.set("vary", "Accept-Language, Cookie")?;
    if picked {
        h.set("set-cookie", &i18n::set_cookie(lang, url.scheme() == "https"))?;
    }
    Ok(r)
}

fn ok_json(v: serde_json::Value) -> Result<Response> {
    Response::from_json(&v)
}

/// To the login form, and back to the same page afterwards. The query is kept, so a table's QR
/// link (`?mesa=7&k=...`) still has its table and token after signing in.
fn login_redirect(url: &Url) -> Result<Response> {
    let back = match url.query() {
        Some(q) if !q.is_empty() => format!("{}?{q}", url.path()),
        _ => url.path().to_string(),
    };
    redirect(&format!("/login?next={}", pages::urlenc(&back)), 303)
}

fn query(url: &Url) -> HashMap<String, String> {
    url.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect()
}

fn form(body: &str) -> HashMap<String, String> {
    url::form_urlencoded::parse(body.as_bytes()).map(|(k, v)| (k.into_owned(), v.into_owned())).collect()
}

fn valid_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

// ---------- entry ----------

/// Nightly (wrangler.toml [triggers]): repair yesterday's rollups, trim raw events and old calls.
#[event(scheduled)]
async fn scheduled(_ev: ScheduledEvent, env: Env, _ctx: ScheduleContext) {
    console_error_panic_hook_set();
    match env.d1("DB") {
        Ok(db) => {
            if let Err(e) = ledger::nightly(&db).await {
                console_error!("nightly: {e}");
            }
        }
        Err(e) => console_error!("nightly: {e}"),
    }
}

#[event(fetch)]
async fn fetch(req: Request, env: Env, ctx: Context) -> Result<Response> {
    console_error_panic_hook_set();
    let var = |k: &str| env.var(k).map(|v| v.to_string()).ok();
    let url = req.url()?;
    let mut origins = vec![format!("{}://{}", url.scheme(), url.host_str().unwrap_or("")) + &url.port().map(|p| format!(":{p}")).unwrap_or_default()];
    if let Some(o) = var("MV_PUBLIC_ORIGIN") {
        origins.push(o.trim_end_matches('/').to_string());
    }
    // Local development only (.dev.vars): wrangler dev presents requests under the live host.
    let dev = var("MV_DEV").as_deref() == Some("1");
    if dev {
        // parallel local copies use ports 8787-8799
        for port in 8787..=8799 {
            origins.push(format!("http://127.0.0.1:{port}"));
            origins.push(format!("http://localhost:{port}"));
        }
    }
    sign::init(env.secret("MV_TABLE_KEY").ok().map(|s| s.to_string()));
    let public_origin = if dev { var("MV_DEV_ORIGIN").unwrap_or_else(|| "http://127.0.0.1:8787".to_string()) } else { var("MV_PUBLIC_ORIGIN").map(|o| o.trim_end_matches('/').to_string()).unwrap_or_else(|| origins[0].clone()) };
    let edge = edge::Edge { origin: origins[0].clone() };
    let app = App {
        db: env.d1("DB")?,
        public_origin,
        private: var("MV_PRIVATE").as_deref() == Some("1"),
        origins,
        api_key: if dev { env.secret("MV_API_KEY").ok().map(|s| s.to_string()).filter(|k| k.len() >= 16) } else { None },
        dev,
        d1fail: dev && url.query_pairs().any(|(k, v)| k == "_d1fail" && v == "1"),
        edge,
        ctx,
        fresh_auth: !matches!(req.method(), Method::Get | Method::Head | Method::Options),
        who: RefCell::new(None),
        roles: RefCell::new(HashMap::new()),
    };
    let path = url.path().to_string();
    let secure = url.scheme() == "https";
    db::rows_read_reset();
    let req_method = req.method().to_string();
    let outcome = match rate_limit(&env, &req, &path, dev, app.api_key_ok(req.headers())).await {
        Ok(Some(r)) => Ok(r),
        Err(e) => Err(e),
        Ok(None) => match guard(&app, &req, &url, &path, dev).await {
            Ok(Some(r)) => Ok(r),
            Ok(None) => route(&app, req, &url, &path).await,
            Err(e) => Err(e),
        },
    };
    let mut res = match outcome {
        Ok(r) => r,
        Err(e) => {
            let msg = e.to_string();
            console_error!("{path}: {msg}");
            // D1 free plan: "exceeded ... daily row read limit" (code 7500)
            let quota = msg.contains("7500") || msg.to_lowercase().contains("exceeded");
            let mut r = if path.starts_with("/api/") {
                Response::from_json(&json!({ "error": if quota { "quota" } else { "internal" } }))?
            } else {
                // Diners never see the owner's quota/plan explanation, only a neutral page.
                html(pages::error_page(quota, path.starts_with("/m/")))?
            }
            .with_status(503);
            r.headers_mut().set("retry-after", "60")?;
            r
        }
    };
    // A page that does not exist (wrong link or QR code): an HTML page with a way out, not a bare
    // text line. API answers stay plain text.
    if res.status_code() == 404 && req_method == "GET" && !path.starts_with("/api/") && !path.starts_with("/static/") {
        res = html(pages::not_found_page(path.starts_with("/m/")))?.with_status(404);
    }
    let hs = res.headers_mut();
    // model-viewer and its Draco/KTX2 decoders are self-hosted (static/vendor, see SOURCES.txt): no third-party
    // script origin. 'wasm-unsafe-eval': the decoders compile WebAssembly; blob: workers run them.
    // style-src keeps 'unsafe-inline': pages use style="" attributes (chart bars, tracker padding, model-viewer's
    // own inline styles in its shadow DOM), which only a nonce-less 'unsafe-inline' (or hashes per value) allows.
    hs.set("content-security-policy", "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; connect-src 'self' data: blob:; worker-src 'self' blob:; media-src 'self' blob:; font-src 'self'; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'")?;
    hs.set("x-frame-options", "DENY")?;
    hs.set("x-content-type-options", "nosniff")?;
    hs.set("referrer-policy", "strict-origin-when-cross-origin")?;
    hs.set("permissions-policy", "camera=(), microphone=(), geolocation=(), payment=(), usb=(), xr-spatial-tracking=(self)")?;
    hs.set("cross-origin-opener-policy", "same-origin")?;
    hs.set("cache-control", "no-store")?;
    if app.private {
        hs.set("x-robots-tag", "noindex, nofollow")?;
    }
    if secure && !dev {
        hs.set("strict-transport-security", "max-age=31536000; includeSubDomains")?;
    }
    if dev {
        // D1 budget per request, for the perf checks (tools/e2e/check.mjs) and `wrangler dev` logs.
        let n = db::rows_read();
        hs.set("x-d1-rows-read", &n.to_string())?;
        console_log!("d1 rows_read={n} {} {path}", req_method);
    }
    Ok(res)
}

fn console_error_panic_hook_set() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| std::panic::set_hook(Box::new(|p| console_error!("panic: {p}"))));
}

/// Workers Rate Limiting (wrangler.toml `[[ratelimits]]`), per client IP, before any D1 work:
/// events 300/min (one restaurant's Wi-Fi puts many phones behind one IP), orders and waiter
/// calls 60/min each, login 10/min. If the binding is missing (e.g. an old local wrangler) or
/// fails, the request is allowed and the problem logged: availability over strictness, the
/// D1 login throttle and table tokens still apply.
/// The local simulator (`x-key`, MV_DEV only) is a load test and is not limited.
async fn rate_limit(env: &Env, req: &Request, path: &str, dev: bool, trusted: bool) -> Result<Option<Response>> {
    if trusted || req.method() != Method::Post {
        return Ok(None);
    }
    let (binding, bucket) = match path {
        "/api/events" => ("RL_EVENTS", "ev"),
        "/api/orders" => ("RL_DINER", "order"),
        "/api/call" => ("RL_DINER", "call"),
        "/login" => ("RL_LOGIN", "login"),
        _ => return Ok(None),
    };
    let h = req.headers();
    // Local tests may pose as another client (MV_DEV only; production keys on cf-connecting-ip).
    let test_ip = if dev { h.get("x-mv-test-ip").ok().flatten() } else { None };
    let ip: String = test_ip.unwrap_or_else(|| auth::client_ip(h)).chars().take(45).collect();
    let rl = match env.rate_limiter(binding) {
        Ok(rl) => rl,
        Err(e) => {
            static WARNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if !WARNED.swap(true, std::sync::atomic::Ordering::Relaxed) {
                console_error!("rate limit binding {binding} unavailable, allowing requests: {e}");
            }
            return Ok(None);
        }
    };
    match rl.limit(format!("{bucket}:{ip}")).await {
        Ok(o) if !o.success => {
            let mut r = if path == "/login" {
                // the sign-in form again, with the reason (not a bare text page with no way on)
                html(pages::login_page(pages::LoginQ { next: None, erro: Some("3".into()) }))?.with_status(429)
            } else {
                Response::from_json(&json!({ "error": "rate" }))?.with_status(429)
            };
            r.headers_mut().set("retry-after", "60")?;
            Ok(Some(r))
        }
        Ok(_) => Ok(None),
        Err(e) => {
            console_error!("rate limit {binding}: {e}");
            Ok(None)
        }
    }
}

/// https redirect, same-origin check for writes, private-mode login wall.
async fn guard(app: &App, req: &Request, url: &Url, path: &str, dev: bool) -> Result<Option<Response>> {
    if url.scheme() == "http" && !dev {
        let mut u = url.clone();
        let _ = u.set_scheme("https");
        return Ok(Some(redirect(u.as_str(), 301)?));
    }
    let h = req.headers();
    let write = !matches!(req.method(), Method::Get | Method::Head | Method::Options);
    if write && !app.api_key_ok(h) && !auth::same_origin(h, &app.origins) {
        return Ok(Some(text(403, "cross-site request blocked")?));
    }
    // The staff-app manifest and service worker hold no restaurant data; browsers fetch the
    // manifest without cookies, so both must load before sign-in.
    let pwa = path == "/sw.js" || (path.starts_with("/staff/") && path.ends_with("/manifest.webmanifest"));
    let public = path == "/login" || path == "/logout" || path == "/healthz" || path == "/creditos" || pwa;
    if app.private && !public && app.user_checked(h).await?.is_none() {
        return Ok(Some(if path.starts_with("/api/") { text(401, "login")? } else { login_redirect(url)? }));
    }
    Ok(None)
}

async fn route(app: &App, mut req: Request, url: &Url, path: &str) -> Result<Response> {
    let seg: Vec<&str> = path.trim_matches('/').split('/').collect();
    let get = req.method() == Method::Get || req.method() == Method::Head;
    let post = req.method() == Method::Post;
    let q = query(url);
    if let Some((slug, need)) = scope(&seg) {
        let api = seg[0] == "api";
        match require(app, req.headers(), slug, need).await {
            Ok(_) => {}
            Err(Error::RustError(m)) if m == "401" => return if api { text(401, "login") } else { login_redirect(url) },
            Err(Error::RustError(m)) if m.starts_with("403:") => {
                return if api { Ok(Response::from_json(&json!({ "error": "forbidden" }))?.with_status(403)) } else { Ok(html(pages::forbidden_page())?.with_status(403)) };
            }
            Err(e) => return Err(e),
        }
    }
    match (seg.as_slice(), get, post) {
        ([""], true, _) => {
            let all = db::restaurants(&app.db).await?;
            let slug = all.iter().find(|r| r.slug == pages::DEMO_SLUG).or(all.first()).map(|r| r.slug.clone());
            // Restaurant links (staff tablet, owner dashboard) only for people allowed in:
            // superadmins see every restaurant (the sales demo list), owners and staff their
            // own, diners and the public none (marketing page only).
            let list: Vec<(db::Restaurant, Role)> = match app.user(req.headers()).await {
                Some(w) if w.superadmin => all.into_iter().map(|r| (r, Role::Owner)).collect(),
                Some(w) => {
                    let mine = auth::roles_of(&app.db, w.id).await?;
                    all.into_iter().filter_map(|r| mine.iter().find(|(s, _)| *s == r.slug).map(|(_, role)| (r.clone(), *role))).collect()
                }
                None => Vec::new(),
            };
            let (lang, picked) = i18n::pick(req.headers(), url);
            // "Pratos da casa": the cached diner menu, localized
            let featured = match slug { Some(s) => diner_menu(app, &s, lang).await?, None => None };
            with_lang(html(pages::index(&list, featured.as_ref(), &app.public_origin, lang))?, lang, picked, url)
        }
        (["healthz"], true, _) => Response::ok("ok"),
        (["creditos"], true, _) => {
            let (lang, picked) = i18n::pick(req.headers(), url);
            with_lang(html(pages::credits_page(lang))?, lang, picked, url)
        }
        (["sw.js"], true, _) => service_worker(),
        (["staff", slug, "manifest.webmanifest"], true, _) => staff_manifest(slug),
        (["m", slug], true, _) => {
            let (lang, picked) = i18n::pick(req.headers(), url);
            let Some(m) = diner_menu(app, slug, lang).await? else { return text(404, "Cardápio não encontrado") };
            let table = q.get("mesa").and_then(|t| t.parse().ok()).unwrap_or(0);
            // Ordering and calling the waiter need the table's signed QR link; browsing does not.
            let k = q.get("k").map(|k| k.as_str()).filter(|k| sign::table_ok(slug, table, Some(k)));
            let signed_in = app.user(req.headers()).await.is_some();
            let page = pages::menu_page(&m, table, k, q.get("ver3d").map(|v| v == "1").unwrap_or(false), signed_in, lang, &i18n::switch_links(url));
            with_lang(html(page)?, lang, picked, url)
        }
        (["login"], true, _) => html(pages::login_page(pages::LoginQ { next: q.get("next").cloned(), erro: q.get("erro").cloned() })),
        (["login"], _, true) => login(app, &mut req).await,
        (["logout"], _, true) => logout(app, &req).await,
        (["staff", slug], true, _) => {
            require(app, req.headers(), slug, Role::Staff).await?;
            let Some(m) = db::menu(&app.db, slug).await? else { return text(404, "não encontrado") };
            html(pages::staff_page(&m))
        }
        (["staff", slug, view @ ("garcom" | "cozinha")], true, _) => {
            require(app, req.headers(), slug, Role::Staff).await?;
            let Some(r) = db::restaurant(&app.db, slug).await? else { return text(404, "não encontrado") };
            html(pages::ops_page(&r, view))
        }
        (["admin", slug, "ao-vivo"], true, _) => {
            require(app, req.headers(), slug, Role::Owner).await?;
            let Some(r) = db::restaurant(&app.db, slug).await? else { return text(404, "não encontrado") };
            html(pages::live_page(&r))
        }
        (["admin", slug], true, _) => {
            require(app, req.headers(), slug, Role::Owner).await?;
            let Some(m) = db::menu(&app.db, slug).await? else { return text(404, "não encontrado") };
            let aq = pages::AdminQ { days: Some(range_days(&q)), to: None, salvo: q.get("salvo").cloned() };
            let (from, to) = day_range(&q);
            let r = analytics::cached(&app.db, &m, from, to).await?;
            html(pages::admin_page(&m, &r, &aq, &app.public_origin))
        }
        (["admin", slug, "whatsapp"], true, _) => {
            require(app, req.headers(), slug, Role::Owner).await?;
            let Some(m) = db::menu(&app.db, slug).await? else { return text(404, "não encontrado") };
            let (from, to) = day_range(&q);
            let r = analytics::cached(&app.db, &m, from, to).await?;
            html(pages::whatsapp_page(slug, &r))
        }
        (["admin", slug, "qr"], true, _) => {
            require(app, req.headers(), slug, Role::Owner).await?;
            let Some(r) = db::restaurant(&app.db, slug).await? else { return text(404, "não encontrado") };
            let n = |k: &str, d: i64| q.get(k).and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(d).clamp(1, 999);
            let (from, to) = (n("de", 1), n("ate", 20));
            let (from, to) = (from.min(to), to.max(from));
            // At most QR_PAGE tables per page (each code costs CPU; free plan: 10 ms per request).
            let pages_n = (to - from) / pages::QR_PAGE + 1;
            let page = n("pag", 1).min(pages_n);
            let first = from + (page - 1) * pages::QR_PAGE;
            let svgs = qr_svgs(app, &r, first, (first + pages::QR_PAGE - 1).min(to)).await;
            html(pages::qr_sheet(&r, &app.public_origin, (from, to), (page, pages_n), &svgs))
        }
        (["admin", slug, "qr", file], true, _) if file.ends_with(".svg") => {
            require(app, req.headers(), slug, Role::Owner).await?;
            let Some(r) = db::restaurant(&app.db, slug).await? else { return text(404, "não encontrado") };
            let Some(t) = file.trim_end_matches(".svg").strip_prefix("mesa-").and_then(|t| t.parse::<i64>().ok()).filter(|t| (1..=999).contains(t)) else {
                return text(404, "mesa inválida");
            };
            let svg = pages::table_qr_svg(&r, &app.public_origin, t, true);
            let mut res = Response::ok(svg)?;
            res.headers_mut().set("content-type", "image/svg+xml; charset=utf-8")?;
            res.headers_mut().set("content-disposition", &format!("attachment; filename=\"{}-mesa-{t}.svg\"", r.slug))?;
            Ok(res)
        }
        (["admin", slug, "settings"], _, true) => settings(app, &mut req, slug).await,
        (["api", "events"], _, true) => events(app, &mut req).await,
        (["api", "orders"], _, true) => order_a(app, &mut req).await,
        (["api", "call"], _, true) => call_waiter(app, &mut req).await,
        (["api", "status"], true, _) => diner_status(app, &q).await,
        (["api", "staff", slug, "feed"], true, _) => staff_feed(app, &req, slug, q.get("lite").is_some()).await,
        (["api", "staff", slug, "ack"], _, true) => staff_ack(app, &mut req, slug).await,
        (["api", "staff", slug, "status"], _, true) => staff_status(app, &mut req, slug).await,
        (["api", "admin", slug, "live"], true, _) => live_board(app, &req, slug, q.get("avg").is_some()).await,
        (["api", "staff", slug, "tap"], _, true) => staff_tap(app, &mut req, slug).await,
        (["api", "staff", slug, "soldout"], _, true) => staff_soldout(app, &mut req, slug).await,
        (["api", "admin", slug, "report.json"], true, _) => {
            require(app, req.headers(), slug, Role::Owner).await?;
            let Some(m) = db::menu(&app.db, slug).await? else { return text(404, "não encontrado") };
            // The local simulator (API key, MV_DEV only) may ask for any past period: computed, never cached.
            if app.api_key_ok(req.headers()) && q.contains_key("to") {
                let to = q.get("to").and_then(|s| parse_local_datetime(&format!("{s} 12:00"))).map(local_day).ok_or_else(|| bad("to"))?;
                let days = q.get("days").and_then(|d| d.parse::<i64>().ok()).unwrap_or(28).clamp(1, 366);
                ledger::refresh(&app.db, m.restaurant.id).await?;
                return Response::from_json(&analytics::build(&app.db, &m, to - days + 1, to).await?);
            }
            let (from, to) = day_range(&q);
            // MV_DEV only: `engine=raw` (old SQL over raw rows) and `fresh=1` (skip the cache), for the
            // equality and rows-read checks in CI
            if app.dev && q.get("engine").map(|e| e == "raw").unwrap_or(false) {
                return Response::from_json(&analytics::build_raw(&app.db, &m, from, to).await?);
            }
            if app.dev && q.contains_key("fresh") {
                ledger::refresh(&app.db, m.restaurant.id).await?;
                return Response::from_json(&analytics::build(&app.db, &m, from, to).await?);
            }
            Response::from_json(&analytics::cached(&app.db, &m, from, to).await?)
        }
        (["admin", slug, "vendas"], true, _) => vendas::page(app, &req, slug, &q).await,
        (["admin", slug, "vendas", "associar"], _, true) => vendas::associate(app, &mut req, slug).await,
        (["admin", slug, "vendas", "fechamento"], _, true) => vendas::day_close(app, &mut req, slug).await,
        (["api", "admin", slug, "ledger", "rebuild"], _, true) if app.dev => vendas::rebuild(app, &req, slug).await,
        (["admin", slug, "impostos"], true, _) => impostos::page(app, &req, slug, &q).await,
        (["admin", slug, "impostos", "config"], _, true) => impostos::save(app, &mut req, slug).await,
        (["api", "admin", slug, "impostos", "estimate.json"], true, _) => impostos::estimate_api(app, &req, slug, &q).await,
        (["admin", slug, "custos", rest @ ..], _, _) => custos::route(app, &mut req, slug, rest, &q).await,
        (["api", "admin", slug, "custos", rest @ ..], _, _) => custos::api(app, &mut req, slug, rest, &q).await,
        (["api", "admin", slug, "reset"], _, true) => reset(app, &mut req, slug).await,
        (["api", "admin", slug, "pos"], _, true) => vendas::import_api(app, &mut req, slug, &q).await,
        _ => text(404, "Página não encontrada"),
    }
    .or_else(|e| match e {
        Error::RustError(m) if m == "401" => text(401, "login"),
        Error::RustError(m) if m.starts_with("400:") => text(400, &m[4..]),
        Error::RustError(m) if m.starts_with("409:") => text(409, &m[4..]),
        Error::RustError(m) if m.starts_with("403:") => text(403, &m[4..]),
        Error::RustError(m) if m.starts_with("413:") => text(413, &m[4..]),
        e => Err(e),
    })
}

// ---------- installable staff app (PWA) ----------

/// Service worker for the staff tablet: caches only /static/* (cache-first, one cache per
/// ASSET_V) and shows an offline page; pages and /api/* always go to the network.
fn service_worker() -> Result<Response> {
    let js = include_str!("sw.js").replace("__ASSET_V__", ASSET_V);
    let mut r = Response::ok(js)?;
    r.headers_mut().set("content-type", "text/javascript; charset=utf-8")?;
    Ok(r)
}

/// Web app manifest; the installed app opens straight on this restaurant's staff screen.
fn staff_manifest(slug: &str) -> Result<Response> {
    if !valid_id(slug) {
        return text(404, "não encontrado");
    }
    let icon = |src: &str, size: &str, purpose: &str| json!({ "src": src, "sizes": size, "type": "image/png", "purpose": purpose });
    let m = json!({
        "id": format!("/staff/{slug}"),
        "name": "Mesa Viva · Equipe",
        "short_name": "Equipe",
        "description": "Chamados, pedidos do celular e esgotados, no tablet do salão ou da cozinha.",
        "lang": "pt-BR",
        "start_url": format!("/staff/{slug}"),
        "scope": "/",
        "display": "standalone",
        "background_color": "#f4efe4",
        "theme_color": "#f4efe4",
        "icons": [
            icon("/static/icon-192.png", "192x192", "any"),
            icon("/static/icon-512.png", "512x512", "any"),
            icon("/static/icon-maskable-192.png", "192x192", "maskable"),
            icon("/static/icon-maskable-512.png", "512x512", "maskable"),
        ],
    });
    let mut r = Response::ok(m.to_string())?;
    r.headers_mut().set("content-type", "application/manifest+json; charset=utf-8")?;
    Ok(r)
}

fn bad(msg: &str) -> Error {
    Error::RustError(format!("400:{msg}"))
}

fn forbidden(msg: &str) -> Error {
    Error::RustError(format!("403:{msg}"))
}

/// Report periods: the last 7, 28 or 56 days, always ending today. Fixed ranges keep the report
/// cache hit rate high (any other `days` or a `to` date would miss it and recompute).
pub fn range_days(q: &HashMap<String, String>) -> i64 {
    q.get("days").and_then(|d| d.parse().ok()).filter(|d| [7, 28, 56].contains(d)).unwrap_or(28)
}

pub fn day_range(q: &HashMap<String, String>) -> (i64, i64) {
    let to = local_day(now_ms());
    (to - range_days(q) + 1, to)
}

async fn menu_or_400(app: &App, slug: &str) -> Result<db::Menu> {
    db::menu(&app.db, slug).await?.ok_or_else(|| bad("restaurant"))
}

/// Table QR SVGs for one sheet page, from the Cache API when already drawn. The key hashes
/// everything the drawing depends on: the signed table link (origin, restaurant, table and its
/// `k` token, so a new MV_TABLE_KEY draws new codes), the logo and the drawing version.
async fn qr_svgs(app: &App, r: &db::Restaurant, first: i64, last: i64) -> Vec<(i64, String)> {
    let logo = r.logo_svg.as_deref().unwrap_or("");
    let mut out = Vec::new();
    for t in first..=last {
        let id = auth::sha256_hex(&format!("{}\n{}\n{}", qr::STYLE_V, pages::table_url(&app.public_origin, &r.slug, t), logo));
        let key = app.edge.qr_key(&r.slug, t, &id[..32]);
        let svg = match app.edge.qr(&key).await {
            Some(s) => s,
            None => {
                let s = pages::table_qr_svg(r, &app.public_origin, t, false);
                app.edge.put_qr(&app.ctx, key, s.clone());
                s
            }
        };
        out.push((t, svg));
    }
    out
}

// ---------- diner APIs ----------

#[derive(Deserialize)]
struct SessionMeta {
    id: String,
    r: String,
    t: i64,
    tier: Option<String>,
    load_ms: Option<i64>,
    ts: Option<i64>,
    f: Option<bool>,
}

#[derive(Deserialize)]
struct Ev {
    id: String,
    kind: String,
    d: Option<i64>,
    v: Option<f64>,
    ts: Option<i64>,
}

#[derive(Deserialize)]
struct EventBatch {
    s: SessionMeta,
    e: Vec<Ev>,
}

/// Most events one request may carry (menu.js sends at most this many per batch).
const MAX_EVENTS: usize = 50;
/// 50 events are ~8 KB of JSON; anything far larger is refused before it is read.
const MAX_EVENTS_BODY: usize = 32 * 1024;

const KINDS: &[&str] = &["menu_open", "dish_open", "dish_close", "view3d", "ar_launch", "ar_return", "add_cart", "call_waiter", "order"];

/// Body is JSON sent as text/plain (sendBeacon avoids a CORS preflight).
async fn events(app: &App, req: &mut Request) -> Result<Response> {
    let declared = req.headers().get("content-length").ok().flatten().and_then(|v| v.trim().parse::<usize>().ok());
    if declared.is_some_and(|n| n > MAX_EVENTS_BODY) {
        return Err(Error::RustError("413:size".into()));
    }
    let body = req.text().await?;
    if body.len() > MAX_EVENTS_BODY {
        return Err(Error::RustError("413:size".into()));
    }
    let b: EventBatch = serde_json::from_str(&body).map_err(|_| bad("json"))?;
    if !valid_id(&b.s.id) || b.e.len() > MAX_EVENTS || !(0..=999).contains(&b.s.t) {
        return Err(bad("invalid"));
    }
    let trusted = app.api_key_ok(req.headers()); // only the local simulator may backdate events
    // Only session ids this server issued (menu page) for this restaurant and table.
    if !trusted && !sign::sid_ok(&b.s.id, &b.s.r, b.s.t) {
        if !sign::configured() {
            console_error!("MV_TABLE_KEY is missing or shorter than 16 bytes: diner events are refused");
        }
        return Err(forbidden("sid"));
    }
    // The cached diner menu (edge.rs): ids and the AR schedule, no D1 rows on most batches.
    let m = diner_menu(app, &b.s.r, i18n::Lang::Pt).await?.ok_or_else(|| bad("restaurant"))?;
    let now = now_ms();
    let rid = m.restaurant.id;
    let dish_ids: HashSet<i64> = m.dishes.iter().map(|d| d.id).collect();
    let started = if trusted { b.s.ts.unwrap_or(now) } else { now };
    let arm = b.s.f == Some(true) || arm_on(&m.restaurant.ar_schedule, local_day(started), seed_from_id(&b.s.id));
    let db = &app.db;
    let mut st = vec![q!(db, "INSERT OR IGNORE INTO sessions(id,restaurant_id,table_no,started_at,arm) VALUES(?1,?2,?3,?4,?5)", b.s.id.as_str(), rid, b.s.t, started, arm)?];
    if let Some(t) = &b.s.tier {
        let t: String = t.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(24).collect();
        st.push(q!(db, "UPDATE sessions SET tier=?1 WHERE id=?2 AND restaurant_id=?3", t, b.s.id.as_str(), rid)?);
    }
    if let Some(ms) = b.s.load_ms {
        st.push(q!(db, "UPDATE sessions SET load_ms=?1 WHERE id=?2 AND load_ms IS NULL", ms.clamp(0, 120_000), b.s.id.as_str())?);
    }
    let mut n = 0;
    for e in &b.e {
        if !valid_id(&e.id) || !KINDS.contains(&e.kind.as_str()) {
            continue;
        }
        let d = e.d.filter(|d| dish_ids.contains(d));
        let ts = if trusted { e.ts.unwrap_or(now) } else { now };
        st.push(q!(db, "INSERT OR IGNORE INTO events(id,session_id,ts,ts_server,kind,dish_id,value) VALUES(?1,?2,?3,?4,?5,?6,?7)",
            e.id.as_str(), b.s.id.as_str(), ts, now, e.kind.as_str(), d, e.v)?);
        n += 1;
    }
    st.push(ledger::session_dirty_stmt(db, &b.s.id)?); // view rollups of that day
    db::batch(db, st).await?; // one atomic round trip
    ok_json(json!({ "ok": true, "stored": n }))
}

#[derive(Deserialize)]
struct Line {
    d: i64,
    q: i64,
}

#[derive(Deserialize)]
struct OrderIn {
    id: String,
    r: String,
    s: Option<String>,
    t: i64,
    lines: Vec<Line>,
    ts: Option<i64>,
    /// Table token from the QR link (`k`); required for diner orders.
    k: Option<String>,
}

/// Diner writes (orders, waiter calls) must come from the table's signed QR link, and a
/// session id, when sent, must be one this server issued for that table.
fn check_table(slug: &str, table: i64, k: Option<&str>, sid: Option<&str>) -> Result<()> {
    if !sign::table_ok(slug, table, k) {
        if !sign::configured() {
            console_error!("MV_TABLE_KEY is missing or shorter than 16 bytes: table orders and calls are refused");
        }
        return Err(forbidden("mesa"));
    }
    if sid.is_some_and(|s| !sign::sid_ok(s, slug, table)) {
        return Err(forbidden("sid"));
    }
    Ok(())
}

/// `m`: the menu straight from D1 (sold-out must be exact when an order is placed).
async fn insert_order(app: &App, m: &db::Menu, o: OrderIn, source: &'static str, trusted: bool) -> Result<Response> {
    if !valid_id(&o.id) || o.lines.is_empty() || o.lines.len() > 50 || !(0..=999).contains(&o.t) {
        return Err(bad("invalid"));
    }
    let mut lines = Vec::new();
    for l in &o.lines {
        let d = m.dishes.iter().find(|d| d.id == l.d).ok_or_else(|| bad("dish"))?;
        if !(1..=20).contains(&l.q) {
            return Err(bad("qty"));
        }
        if d.sold_out && source == "A" {
            return Err(Error::RustError(format!("409:esgotado:{}", d.name)));
        }
        lines.push((d.id, d.name.clone(), l.q, d.price_cents));
    }
    let rid = m.restaurant.id;
    let ts = if trusted { o.ts.unwrap_or_else(now_ms) } else { now_ms() };
    let id = format!("{source}-{}", o.id);
    let db = &app.db;
    // Idempotent: a retried order (same id) changes nothing.
    let created = db::run(q!(db, "INSERT OR IGNORE INTO orders(id,restaurant_id,session_id,table_no,source,ts) VALUES(?1,?2,?3,?4,?5,?6)",
        id.as_str(), rid, o.s.clone(), o.t, source, ts)).await? == 1;
    if created {
        let st = lines
            .into_iter()
            .map(|(d, name, q, p)| q!(db, "INSERT INTO order_lines(order_id,dish_id,item_name,qty,price_cents) VALUES(?1,?2,?3,?4,?5)", id.as_str(), d, name, q, p))
            .collect::<Result<Vec<_>>>()?;
        let mut st = st;
        st.extend(ledger::order_stmts(db, &id, rid, ts)?); // the order's ledger lines, same batch
        db::batch(db, st).await?;
        if source != "B" {
            log_event(app, rid, ts, "order", &id, o.t, "novo").await?;
        }
    }
    ok_json(json!({ "ok": true, "created": created }))
}

async fn order_a(app: &App, req: &mut Request) -> Result<Response> {
    let o: OrderIn = serde_json::from_str(&req.text().await?).map_err(|_| bad("json"))?;
    let trusted = app.api_key_ok(req.headers());
    if !trusted {
        check_table(&o.r, o.t, o.k.as_deref(), o.s.as_deref())?;
    }
    let m = menu_or_400(app, &o.r).await?;
    if !m.restaurant.mode_a {
        return Err(Error::RustError("403:pedido pelo celular desativado".into()));
    }
    insert_order(app, &m, o, "A", trusted).await
}

#[derive(Deserialize)]
struct CallIn {
    id: String,
    r: String,
    t: i64,
    k: Option<String>,
}

async fn call_waiter(app: &App, req: &mut Request) -> Result<Response> {
    let ci: CallIn = serde_json::from_str(&req.text().await?).map_err(|_| bad("json"))?;
    if !valid_id(&ci.id) || !(1..=999).contains(&ci.t) {
        return Err(bad("invalid"));
    }
    if !app.api_key_ok(req.headers()) {
        check_table(&ci.r, ci.t, ci.k.as_deref(), None)?;
    }
    let rid = db::restaurant_id(&app.db, &ci.r).await?.ok_or_else(|| bad("restaurant"))?;
    let now = now_ms();
    // At most one open call per table: a second phone at the same table follows the open one.
    let created = db::run(q!(app.db, "INSERT OR IGNORE INTO calls(id,restaurant_id,table_no,ts)
             SELECT ?1,?2,?3,?4 WHERE NOT EXISTS(SELECT 1 FROM calls WHERE restaurant_id=?2 AND status IN ('novo','visto','a_caminho') AND table_no=?3)",
        ci.id.as_str(), rid, ci.t, now)).await? == 1;
    if created {
        log_event(app, rid, now, "call", &ci.id, ci.t, "novo").await?;
        return ok_json(json!({ "ok": true, "id": ci.id, "s": "novo" }));
    }
    #[derive(Deserialize)]
    struct Open {
        id: String,
        s: String,
    }
    let open: Option<Open> = db::first(q!(app.db, "SELECT id, status AS s FROM calls WHERE restaurant_id=?1 AND status IN ('novo','visto','a_caminho') AND table_no=?2 LIMIT 1", rid, ci.t)).await?;
    // A retried request whose call is already closed: answer with its own id.
    let (id, s) = open.map(|o| (o.id, o.s)).unwrap_or((ci.id, "novo".into()));
    ok_json(json!({ "ok": true, "id": id, "s": s }))
}

async fn log_event(app: &App, rid: i64, ts: i64, kind: &str, id: &str, table: i64, status: &str) -> Result<()> {
    db::run(q!(app.db, "INSERT INTO status_events(restaurant_id,ts,kind,ref_id,table_no,status) VALUES(?1,?2,?3,?4,?5,?6)", rid, ts, kind, id, table, status)).await?;
    Ok(())
}

/// Status steps. Staff may move forward (skipping steps is fine), never back.
const CALL_STEPS: &[&str] = &["novo", "visto", "a_caminho", "feito"];
const ORDER_STEPS: &[&str] = &["novo", "confirmado", "preparando", "pronto", "a_caminho", "entregue"];
/// Must stay identical to the WHERE of the partial index orders_open_ts (migration 0009).
const OPEN_ORDERS: &str = "'novo','confirmado','preparando','pronto','a_caminho'";
/// Must stay identical to the WHERE of the partial index calls_open_ts (migration 0009).
const OPEN_CALLS: &str = "'novo','visto','a_caminho'";

/// `GET /api/status?call=<id>&order=<id>`: the diner's own call / phone order, by primary key
/// (one row read each). Ids are 96-bit random values only that phone knows, so nothing about
/// other tables can be listed or guessed. Unknown ids answer `null`.
async fn diner_status(app: &App, q: &HashMap<String, String>) -> Result<Response> {
    let call = q.get("call").filter(|s| valid_id(s));
    let order = q.get("order").filter(|s| valid_id(s)).map(|o| format!("A-{o}"));
    #[derive(Deserialize)]
    struct Row {
        k: String,
        s: String,
    }
    let rows: Vec<Row> = match (call, &order) {
        (Some(c), Some(o)) => db::all(q!(app.db, "SELECT 'call' AS k, status AS s FROM calls WHERE id=?1 UNION ALL SELECT 'order', status FROM orders WHERE id=?2", c.as_str(), o.as_str())).await?,
        (Some(c), None) => db::all(q!(app.db, "SELECT 'call' AS k, status AS s FROM calls WHERE id=?1", c.as_str())).await?,
        (None, Some(o)) => db::all(q!(app.db, "SELECT 'order' AS k, status AS s FROM orders WHERE id=?1", o.as_str())).await?,
        (None, None) => return Err(bad("invalid")),
    };
    let get = |k: &str| rows.iter().find(|r| r.k == k).map(|r| r.s.clone());
    ok_json(json!({ "call": get("call"), "order": get("order") }))
}

// ---------- staff (waiter tablet / kitchen) ----------

/// Open calls and open orders (phone + waiter-entered, last 8 h), through the partial indexes
/// calls_open_ts / orders_open_ts (migration 0009): rows read = what is open right now (0 when
/// nothing is), never the history. Both IN lists must match the index WHERE clauses exactly, and
/// the order lines come from a subquery so the planner can walk orders_open_ts in `ts` order
/// (with a JOIN + GROUP BY it picked orders_status and paid one seek per status).
fn open_queries(db: &D1Database, rid: i64) -> Result<Vec<D1PreparedStatement>> {
    let since = now_ms() - 8 * 3_600_000;
    Ok(vec![
        q!(db, &format!("SELECT id, table_no AS t, ts, status AS s, seen_at, onway_at FROM calls
                WHERE restaurant_id=?1 AND status IN ({OPEN_CALLS}) ORDER BY ts"), rid)?,
        q!(db, &format!("SELECT o.id, o.table_no AS t, o.ts, o.source AS src, o.status AS s, o.confirmed_at, o.prep_at, o.ready_at, o.onway_at,
                    (SELECT group_concat(l.qty || '× ' || l.item_name, char(10)) FROM order_lines l WHERE l.order_id=o.id) AS items
                    FROM orders o
                    WHERE o.restaurant_id=?1 AND o.status IN ({OPEN_ORDERS}) AND o.ts>?2 AND o.source IN ('A','C')
                    ORDER BY o.ts"), rid, since)?,
    ])
}

/// One combined feed for the staff hub, Garçom and Cozinha, in one D1 round trip. Rows read when
/// nothing is pending: 0 for `lite` (Garçom/Cozinha), the sold-out dishes for the hub (its
/// sold-out switches). The restaurant id is memoized per isolate (db::restaurant_id).
async fn staff_feed(app: &App, req: &Request, slug: &str, lite: bool) -> Result<Response> {
    require(app, req.headers(), slug, Role::Staff).await?;
    let rid = db::restaurant_id(&app.db, slug).await?.ok_or_else(|| bad("restaurant"))?;
    let mut st = open_queries(&app.db, rid)?;
    if !lite {
        st.push(db::sold_out_query(&app.db, rid)?);
    }
    let res = db::batch(&app.db, st).await?;
    let calls: Vec<serde_json::Value> = res[0].results()?;
    let orders: Vec<serde_json::Value> = res[1].results()?;
    #[derive(Deserialize)]
    struct Id {
        id: i64,
    }
    let sold = if lite { None } else { Some(res[2].results::<Id>()?.into_iter().map(|d| d.id).collect::<Vec<i64>>()) };
    ok_json(json!({ "calls": calls, "orders": orders, "sold_out": sold, "now": now_ms() }))
}

#[derive(Deserialize)]
struct Ack {
    kind: String,
    id: String,
}

/// Old one-button staff screens (cached staff.js): a call is answered, an order confirmed.
async fn staff_ack(app: &App, req: &mut Request, slug: &str) -> Result<Response> {
    require(app, req.headers(), slug, Role::Staff).await?;
    let a: Ack = req.json().await.map_err(|_| bad("json"))?;
    let st = if a.kind == "call" { "feito" } else { "confirmado" };
    set_status(app, slug, &a.kind, &a.id, st).await?;
    ok_json(json!({ "ok": true }))
}

#[derive(Deserialize)]
struct StatusIn {
    kind: String,
    id: String,
    status: String,
}

/// `POST /api/staff/<slug>/status {kind: call|order, id, status}`: move a call or order on.
async fn staff_status(app: &App, req: &mut Request, slug: &str) -> Result<Response> {
    require(app, req.headers(), slug, Role::Staff).await?;
    let a: StatusIn = req.json().await.map_err(|_| bad("json"))?;
    if !set_status(app, slug, &a.kind, &a.id, &a.status).await? {
        return Err(Error::RustError("409:já foi atualizado".into()));
    }
    ok_json(json!({ "ok": true, "s": a.status }))
}

/// One UPDATE by primary key whose WHERE clause only accepts forward moves (a double tap or two
/// waiters at once can't send the diner's tracker backwards), plus one event row for the live
/// board, in one batch. false = nothing changed.
async fn set_status(app: &App, slug: &str, kind: &str, id: &str, to: &str) -> Result<bool> {
    let (table, steps) = match kind {
        "call" => ("calls", CALL_STEPS),
        "order" => ("orders", ORDER_STEPS),
        _ => return Err(bad("kind")),
    };
    let Some(i) = steps.iter().position(|s| *s == to).filter(|i| *i > 0) else { return Err(bad("status")) };
    if !valid_id(id) {
        return Err(bad("invalid"));
    }
    // Table, column and state names below come from the constants above, never from the request.
    let col = match (kind, to) {
        ("call", "visto") => "seen_at",
        (_, "a_caminho") => "onway_at",
        ("call", _) => "done_at",
        ("order", "confirmado") => "confirmed_at",
        ("order", "preparando") => "prep_at",
        ("order", "pronto") => "ready_at",
        _ => "delivered_at",
    };
    let mut before: Vec<String> = steps[..i].iter().map(|s| format!("'{s}'")).collect();
    if kind == "order" && i > 1 {
        before.push("'visto'".into()); // confirmed by an old staff screen
    }
    let done = if kind == "call" { format!(", done={}", (to == "feito") as i32) } else { String::new() };
    let now = now_ms();
    let db = &app.db;
    let res = db::batch(
        db,
        vec![
            q!(db, &format!("UPDATE {table} SET status=?1{done}, {col}=?2 WHERE id=?3 AND restaurant_id=(SELECT id FROM restaurants WHERE slug=?4) AND status IN ({})", before.join(",")),
                to, now, id, slug)?,
            // Only when the UPDATE above just happened (this exact state and time).
            q!(db, &format!("INSERT INTO status_events(restaurant_id,ts,kind,ref_id,table_no,status)
                             SELECT restaurant_id, ?1, ?2, id, table_no, status FROM {table} WHERE id=?3 AND status=?4 AND {col}=?1"),
                now, kind, id, to)?,
        ],
    )
    .await?;
    Ok(res[0].meta()?.and_then(|m| m.changes).unwrap_or(0) == 1)
}

/// `GET /api/admin/<slug>/live[?avg=1]`: owner's live board (read-only). Open calls/orders and
/// the last 20 changes every 10 s; today's averages (one pass over today's orders) only with
/// `avg=1`, which the page asks for once a minute.
async fn live_board(app: &App, req: &Request, slug: &str, avg: bool) -> Result<Response> {
    require(app, req.headers(), slug, Role::Owner).await?;
    let rid = db::restaurant_id(&app.db, slug).await?.ok_or_else(|| bad("restaurant"))?;
    let db = &app.db;
    let mut st = open_queries(db, rid)?;
    st.push(q!(db, "SELECT ts, kind, table_no AS t, status AS s FROM status_events WHERE restaurant_id=?1 ORDER BY ts DESC, id DESC LIMIT 20", rid)?);
    let day0 = local_day(now_ms()) * DAY_MS - TZ_OFFSET_MS;
    if avg {
        st.push(q!(db, "SELECT count(*) AS orders, sum(status='entregue') AS delivered,
                    avg(COALESCE(confirmed_at, prep_at, ready_at) - ts) AS to_confirm,
                    avg(ready_at - COALESCE(confirmed_at, prep_at)) AS to_ready,
                    avg(delivered_at - ready_at) AS to_deliver
                    FROM orders WHERE restaurant_id=?1 AND ts>=?2 AND source IN ('A','C')", rid, day0)?);
        st.push(q!(db, "SELECT count(*) AS calls, avg(COALESCE(seen_at, onway_at, done_at) - ts) AS to_answer
                    FROM calls WHERE restaurant_id=?1 AND ts>=?2", rid, day0)?);
    }
    let res = db::batch(db, st).await?;
    let calls: Vec<serde_json::Value> = res[0].results()?;
    let orders: Vec<serde_json::Value> = res[1].results()?;
    let events: Vec<serde_json::Value> = res[2].results()?;
    let today = if avg {
        let o: Vec<serde_json::Value> = res[3].results()?;
        let c: Vec<serde_json::Value> = res[4].results()?;
        let mut t = o.into_iter().next().unwrap_or_default();
        if let (Some(t), Some(serde_json::Value::Object(c))) = (t.as_object_mut(), c.into_iter().next()) {
            t.extend(c);
        }
        t
    } else {
        serde_json::Value::Null
    };
    ok_json(json!({ "calls": calls, "orders": orders, "events": events, "today": today, "now": now_ms() }))
}

async fn staff_tap(app: &App, req: &mut Request, slug: &str) -> Result<Response> {
    require(app, req.headers(), slug, Role::Staff).await?;
    let mut o: OrderIn = serde_json::from_str(&req.text().await?).map_err(|_| bad("json"))?;
    o.r = slug.to_string();
    let m = menu_or_400(app, slug).await?;
    insert_order(app, &m, o, "C", true).await
}

#[derive(Deserialize)]
struct SoldOut {
    d: i64,
    v: bool,
}

async fn staff_soldout(app: &App, req: &mut Request, slug: &str) -> Result<Response> {
    require(app, req.headers(), slug, Role::Staff).await?;
    let s: SoldOut = req.json().await.map_err(|_| bad("json"))?;
    let rid = db::restaurant_id(&app.db, slug).await?.ok_or_else(|| bad("restaurant"))?;
    db::run(q!(app.db, "UPDATE dishes SET sold_out=?1 WHERE id=?2 AND restaurant_id=?3", s.v, s.d, rid)).await?;
    app.edge.bump_menu(slug, now_ms()).await; // diners see it on their next page load
    ok_json(json!({ "ok": true }))
}

// ---------- accounts ----------

fn safe_next(n: Option<&String>) -> String {
    n.filter(|n| n.starts_with('/') && !n.starts_with("//") && !n.contains('\\')).cloned().unwrap_or_else(|| "/".into())
}

async fn login(app: &App, req: &mut Request) -> Result<Response> {
    let body = req.text().await?;
    if body.len() > 4096 {
        return Err(bad("size"));
    }
    let f = form(&body);
    let next = safe_next(f.get("next"));
    let user = f.get("username").map(|u| u.trim().to_lowercase()).unwrap_or_default();
    let pw = f.get("password").cloned().unwrap_or_default();
    let h = req.headers();
    let ip = auth::client_ip(h);
    let ua: String = h.get("user-agent").ok().flatten().unwrap_or_default().chars().take(200).collect();
    let fail_to = |code: &str| redirect(&format!("/login?erro={code}&next={}", pages::urlenc(&next)), 303);
    let db = &app.db;
    let (kip, ku) = (format!("ip:{ip}"), format!("u:{user}"));
    if auth::blocked(db, &kip, 10).await? {
        return fail_to("2");
    }
    // The per-username lock ignores IPs that signed in as this user recently (see auth.rs).
    let known = auth::valid_username(&user) && auth::known_ip(db, &user, &ip).await?;
    if !known && auth::blocked(db, &ku, 5).await? {
        return fail_to("2");
    }
    if !auth::valid_username(&user) || pw.len() > 256 {
        auth::fail(db, &kip).await?;
        return fail_to("1");
    }
    #[derive(Deserialize)]
    struct U {
        id: f64,
        pass_hash: String,
    }
    let row: Option<U> = db::first(q!(db, "SELECT id, pass_hash FROM users WHERE username=?1", user.as_str())).await?;
    let now = now_ms();
    let verdict = match &row {
        Some(u) => auth::verify_password(&u.pass_hash, &pw).await,
        None => {
            auth::dummy_verify(&pw).await;
            auth::Verify::Bad
        }
    };
    let ok = !matches!(verdict, auth::Verify::Bad);
    db::run(q!(db, "INSERT INTO login_events(ts,username,ip,ok) VALUES(?1,?2,?3,?4)", now, user.as_str(), ip.as_str(), ok)).await?;
    let Some(u) = row.filter(|_| ok) else {
        auth::fail(db, &kip).await?;
        if !known {
            auth::fail(db, &ku).await?;
        }
        return fail_to("1");
    };
    if matches!(verdict, auth::Verify::OkUpgrade) {
        let nh = auth::hash_password(&pw).await?;
        db::run(q!(db, "UPDATE users SET pass_hash=?1 WHERE id=?2", nh, u.id as i64)).await?;
    }
    auth::clear(db, &ku).await?;
    let token = auth::new_token();
    db::batch(db, vec![
        q!(db, "DELETE FROM auth_sessions WHERE expires_at<?1", now)?,
        q!(db, "INSERT INTO auth_sessions(token_hash,user_id,created_at,last_seen,expires_at,ip,ua) VALUES(?1,?2,?3,?3,?4,?5,?6)",
            auth::sha256_hex(&token), u.id as i64, now, now + auth::SESSION_ABS_MS, ip.as_str(), ua)?,
    ]).await?;
    let mut r = redirect(&next, 303)?;
    r.headers_mut().set("set-cookie", &auth::session_cookie(&token, auth::SESSION_ABS_MS / 1000))?;
    Ok(r)
}

async fn logout(app: &App, req: &Request) -> Result<Response> {
    if let Some(t) = auth::token_from(req.headers()) {
        let th = auth::sha256_hex(&t);
        db::run(q!(app.db, "DELETE FROM auth_sessions WHERE token_hash=?1", th.as_str())).await?;
        app.edge.forget_session(&th).await;
    }
    let mut r = redirect("/login", 303)?;
    r.headers_mut().set("set-cookie", &auth::session_cookie("", 0))?;
    Ok(r)
}

// ---------- owner ----------

async fn settings(app: &App, req: &mut Request, slug: &str) -> Result<Response> {
    require(app, req.headers(), slug, Role::Owner).await?;
    let f = form(&req.text().await?);
    let sched = f.get("ar_schedule").cloned().unwrap_or_default();
    if !["switchback", "on", "off"].contains(&sched.as_str()) {
        return Err(bad("schedule"));
    }
    let rid = db::restaurant_id(&app.db, slug).await?.ok_or_else(|| bad("restaurant"))?;
    db::run(q!(app.db, "UPDATE restaurants SET mode_a=?1,mode_b=?2,mode_c=?3,ar_schedule=?4 WHERE id=?5",
        f.contains_key("mode_a"), f.contains_key("mode_b"), f.contains_key("mode_c"), sched, rid)).await?;
    app.edge.bump_menu(slug, now_ms()).await;
    redirect(&format!("/admin/{slug}?salvo=1"), 303)
}

/// Wipes the restaurant's sessions, events, orders and calls. Owner only, and the request
/// must repeat the slug (`confirm=<slug>`, form body) so a stray click or replay cannot fire it.
async fn reset(app: &App, req: &mut Request, slug: &str) -> Result<Response> {
    require(app, req.headers(), slug, Role::Owner).await?;
    let body = req.text().await?;
    if body.len() > 1024 || form(&body).get("confirm").map(|c| c.as_str()) != Some(slug) {
        return Err(bad("confirme digitando o identificador do restaurante (confirm=<slug>)"));
    }
    let rid = menu_or_400(app, slug).await?.restaurant.id;
    let db = &app.db;
    db::batch(db, vec![
        q!(db, "DELETE FROM events WHERE session_id IN (SELECT id FROM sessions WHERE restaurant_id=?1)", rid)?,
        q!(db, "DELETE FROM sessions WHERE restaurant_id=?1", rid)?,
        q!(db, "DELETE FROM order_lines WHERE order_id IN (SELECT id FROM orders WHERE restaurant_id=?1)", rid)?,
        q!(db, "DELETE FROM orders WHERE restaurant_id=?1", rid)?,
        q!(db, "DELETE FROM calls WHERE restaurant_id=?1", rid)?,
        q!(db, "DELETE FROM status_events WHERE restaurant_id=?1", rid)?,
        q!(db, "UPDATE dishes SET sold_out=0 WHERE restaurant_id=?1", rid)?,
        q!(db, "UPDATE restaurants SET data_version=data_version+1 WHERE id=?1", rid)?,
    ].into_iter().chain(ledger::reset_stmts(db, rid)?).collect()).await?;
    app.edge.bump_menu(slug, now_ms()).await; // sold-out switches were cleared
    ok_json(json!({ "ok": true }))
}

