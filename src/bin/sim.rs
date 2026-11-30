//! Mesa Viva simulator.
//!
//! `compare`: replays the same synthetic dining room through the three order-capture
//! modes (A phone, B POS import, C waiter tablet) and compares what each one *measures*
//! with the ground truth the simulator knows. Also fills the demo restaurant.
//!
//! `load`: stress test, ramping concurrent virtual diners (e.g. 10 -> 100 -> 1000).
//!
//!   mesaviva-sim compare --base http://127.0.0.1:8095 --key KEY [--days 56] [--out docs/sim-results.json]
//!   mesaviva-sim load    --base http://127.0.0.1:8095 [--stages 10,100,1000] [--secs 20]

use futures::stream::{self, StreamExt};
use mesaviva_core::*;
use rand::{rngs::StdRng, Rng, SeedableRng};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::HashMap, time::Instant};

fn arg(args: &[String], name: &str, default: &str) -> String {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned().unwrap_or_else(|| default.to_string())
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let cmd = args.get(1).map(|s| s.as_str()).unwrap_or("help");
    let base = arg(&args, "--base", "http://127.0.0.1:8095");
    let key = arg(&args, "--key", "");
    match cmd {
        "compare" => {
            let days: i64 = arg(&args, "--days", "56").parse().unwrap();
            let out = arg(&args, "--out", "docs/sim-results.json");
            let seed: u64 = arg(&args, "--seed", "7").parse().unwrap();
            compare(&base, &key, days, seed, &out).await;
        }
        "load" => {
            let stages: Vec<usize> = arg(&args, "--stages", "10,100,1000").split(',').map(|s| s.parse().unwrap()).collect();
            let secs: u64 = arg(&args, "--secs", "20").parse().unwrap();
            let out = arg(&args, "--out", "docs/load-results.json");
            load(&base, &stages, secs, &out).await;
        }
        _ => eprintln!("usage: mesaviva-sim compare|load --base URL [--key KEY]"),
    }
}

// ---------------------------------------------------------------- world model

#[derive(Deserialize, Clone)]
struct DishInfo {
    id: i64,
    name: String,
    category: String,
    has_3d: bool,
    price_cents: i64,
}

#[derive(Clone)]
struct Menu {
    dishes: Vec<DishInfo>,
}

impl Menu {
    fn by_name(&self, part: &str) -> i64 {
        self.dishes.iter().find(|d| d.name.contains(part)).unwrap_or_else(|| panic!("dish {part}")).id
    }
    fn get(&self, id: i64) -> &DishInfo {
        self.dishes.iter().find(|d| d.id == id).unwrap()
    }
    fn cat(&self, c: &str) -> Vec<&DishInfo> {
        self.dishes.iter().filter(|d| d.category == c).collect()
    }
}

/// Behavioural assumptions, grounded in the research brief where possible.
mod p {
    pub const SCAN: f64 = 0.55; // share of diners who scan the QR
    pub const IOS: f64 = 0.23; // Brazil mobile OS share
    pub const ANDROID_ARCORE: f64 = 0.60; // unverified: share of Android phones with ARCore
    pub const OLD_BROWSER: f64 = 0.08;
    pub const BASE_DESSERT: f64 = 0.20; // tables ordering dessert with a photo menu
    pub const AR_DESSERT_LIFT: f64 = 0.15; // conservative vs Fritz 2023 (+23 pp)
    pub const NOVELTY_FLOOR: f64 = 0.45; // lift decays to 45% of launch level
    pub const NOVELTY_WEEKS: f64 = 3.0;
    pub const PHONE_ORDER: f64 = 0.55; // mode A: engaged tables that order by phone
    pub const POS_TABLE_TYPO: f64 = 0.04; // mode B: table number mis-keyed at the till
    pub const WAITER_START: f64 = 0.88; // mode C: share of checks the waiter taps in, week 1
    pub const WAITER_DECAY: f64 = 0.035; // per week
    pub const WAITER_FORGETS_DESSERT: f64 = 0.15;
}

fn normal(r: &mut StdRng) -> f64 {
    let (u1, u2): (f64, f64) = (r.gen_range(1e-9..1.0), r.gen());
    (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
}
fn lognormal(r: &mut StdRng, median: f64, sigma: f64) -> f64 {
    median * (sigma * normal(r)).exp()
}
fn pick<'a, T>(r: &mut StdRng, items: &'a [(T, f64)]) -> &'a T {
    let total: f64 = items.iter().map(|x| x.1).sum();
    let mut x = r.gen::<f64>() * total;
    for it in items {
        x -= it.1;
        if x <= 0.0 {
            return &it.0;
        }
    }
    &items.last().unwrap().0
}

struct Event {
    kind: &'static str,
    d: Option<i64>,
    v: Option<f64>,
    at: i64,
}

struct Session {
    tier: &'static str,
    load_ms: i64,
    events: Vec<Event>,
}

struct CheckSim {
    table: i64,
    seat_ts: i64,
    sessions: Vec<Session>,
    lines: Vec<(i64, i64)>, // dish, qty
    total: i64,
    dessert: bool,
}

/// Deterministic per (seed, arm): the same table with AR on and off shares all random
/// draws up to the point where AR changes behaviour, so on-off is a paired causal effect.
fn gen_check(menu: &Menu, seed: u64, arm: bool, week: i64, table: i64, seat_ts: i64) -> CheckSim {
    let mut r = StdRng::seed_from_u64(seed);
    let party = *pick(&mut r, &[(1, 0.10), (2, 0.45), (3, 0.20), (4, 0.25)]);
    let mains = menu.cat("Principais");
    let desserts = menu.cat(DESSERT_CATEGORY);
    let drinks = menu.cat("Bebidas");
    let polvo = menu.by_name("Polvo");
    let mut sessions = Vec::new();
    let mut viewed_any: HashMap<i64, bool> = HashMap::new();
    let mut saw_dessert_3d = None;
    for _ in 0..party {
        // Draw everything up front so both arms consume the same random numbers.
        let scans = r.gen::<f64>() < p::SCAN;
        let os_roll: f64 = r.gen();
        let ar_roll: f64 = r.gen();
        let load_ms = lognormal(&mut r, 1400.0, 0.45) as i64;
        let k = r.gen_range(2..=6);
        let mut picks: Vec<(i64, f64, f64, f64, f64)> = Vec::new(); // dish, dwell, roll3d, rollAR, dessert roll
        for _ in 0..k {
            let browse: Vec<(i64, f64)> = menu
                .dishes
                .iter()
                .map(|d| {
                    let mut w = if d.category == "Bebidas" { 0.4 } else { 1.0 };
                    if d.id == polvo {
                        w = 2.4; // the signature dish everyone looks at
                    }
                    (d.id, w)
                })
                .collect();
            let d = *pick(&mut r, &browse);
            let mut dwell = lognormal(&mut r, 11.0, 0.6);
            if d == polvo {
                dwell *= 1.9;
            }
            picks.push((d, dwell, r.gen(), r.gen(), r.gen()));
        }
        let extra_dessert_roll: f64 = r.gen();
        let extra_dessert = *pick(&mut r, &desserts.iter().map(|d| (d.id, if d.has_3d { 1.6 } else { 1.0 })).collect::<Vec<_>>());
        if !scans {
            continue;
        }
        let tier: &'static str = if os_roll < p::IOS {
            if ar_roll < 0.95 { "quick-look" } else { "3d" }
        } else if ar_roll < p::OLD_BROWSER {
            "photo"
        } else if ar_roll < p::OLD_BROWSER + p::ANDROID_ARCORE {
            "scene-viewer"
        } else {
            "3d"
        };
        let mut events = vec![Event { kind: "menu_open", d: None, v: None, at: 0 }];
        let mut t = 5_000;
        // With AR on, the 3D badge pulls more diners into the dessert list.
        if arm && extra_dessert_roll < 0.45 || !arm && extra_dessert_roll < 0.30 {
            picks.push((extra_dessert, lognormal(&mut r, 10.0, 0.5), r.gen(), r.gen(), 0.0));
        }
        let mut any3d = false;
        for (d, dwell, r3, rar, _) in picks {
            let info = menu.get(d);
            events.push(Event { kind: "dish_open", d: Some(d), v: None, at: t });
            viewed_any.insert(d, true);
            let mut extra = 0.0;
            if arm && info.has_3d && tier != "photo" && r3 < 0.55 {
                any3d = true;
                events.push(Event { kind: "view3d", d: Some(d), v: Some(1800.0), at: t + 2_000 });
                if tier != "3d" && rar < 0.5 {
                    events.push(Event { kind: "ar_launch", d: Some(d), v: None, at: t + 6_000 });
                    events.push(Event { kind: "ar_return", d: Some(d), v: Some(25.0), at: t + 31_000 });
                    extra = 30.0;
                }
                if info.category == DESSERT_CATEGORY {
                    saw_dessert_3d.get_or_insert(d);
                }
            }
            let close = dwell + extra;
            events.push(Event { kind: "dish_close", d: Some(d), v: Some((close * 10.0).round() / 10.0), at: t + (close * 1000.0) as i64 });
            t += (close * 1000.0) as i64 + 3_000;
        }
        let _ = any3d;
        sessions.push(Session { tier, load_ms: if tier == "photo" { load_ms * 2 } else { load_ms }, events });
    }

    // What the table actually orders.
    let mut lines: Vec<(i64, i64)> = Vec::new();
    for _ in 0..party {
        let ws: Vec<(i64, f64)> = mains
            .iter()
            .map(|d| {
                let base = match d.name.as_str() {
                    n if n.contains("parmegiana") => 0.28,
                    n if n.contains("Picanha") => 0.24,
                    n if n.contains("Risoto") => 0.20,
                    n if n.contains("Frango") => 0.18,
                    _ => 0.10, // polvo: much looked at, rarely ordered (price shock)
                };
                let boost = if viewed_any.contains_key(&d.id) && d.id != polvo { 1.6 } else { 1.0 };
                (d.id, base * boost)
            })
            .collect();
        lines.push((*pick(&mut r, &ws), 1));
        if r.gen::<f64>() < 0.7 {
            lines.push((*pick(&mut r, &drinks.iter().map(|d| (d.id, 1.0)).collect::<Vec<_>>()), 1));
        }
    }
    let novelty = p::NOVELTY_FLOOR + (1.0 - p::NOVELTY_FLOOR) * (-(week as f64) / p::NOVELTY_WEEKS).exp();
    let mut p_dessert = p::BASE_DESSERT + 0.04 * (party - 1) as f64;
    if arm && saw_dessert_3d.is_some() {
        p_dessert += p::AR_DESSERT_LIFT * novelty / 0.35; // only ~35% of tables see a dessert in 3D
    }
    let dessert_roll: f64 = r.gen();
    let n_dessert = if party >= 3 { 2 } else { 1 };
    let mut dessert = false;
    if dessert_roll < p_dessert.min(0.95) {
        dessert = true;
        for i in 0..n_dessert {
            let d = match saw_dessert_3d {
                Some(d) if i == 0 && r.gen::<f64>() < 0.5 => d,
                _ => *pick(
                    &mut r,
                    &desserts
                        .iter()
                        .map(|d| (d.id, if d.price_cents > 10000 { 0.08 } else if d.name.contains("Croissant") { 0.12 } else { 0.36 }))
                        .collect::<Vec<_>>(),
                ),
            };
            lines.push((d, 1));
        }
        if r.gen::<f64>() < 0.5 {
            lines.push((menu.by_name("espresso"), party));
        }
    }
    let total = lines.iter().map(|(d, q)| menu.get(*d).price_cents * q).sum();
    CheckSim { table, seat_ts, sessions, lines, total, dessert }
}

// ---------------------------------------------------------------- HTTP helpers

fn client() -> reqwest::Client {
    reqwest::Client::builder().pool_max_idle_per_host(256).timeout(std::time::Duration::from_secs(30)).build().unwrap()
}

async fn get_menu(c: &reqwest::Client, base: &str, key: &str, slug: &str) -> Menu {
    let v: Value = c
        .get(format!("{base}/api/admin/{slug}/report.json?days=1"))
        .header("x-key", key)
        .send()
        .await
        .expect("server up?")
        .json()
        .await
        .expect("report json (is the key right?)");
    Menu { dishes: serde_json::from_value(v["dishes"].clone()).unwrap() }
}

fn uid(r: &mut StdRng) -> String {
    format!("{:016x}{:08x}", r.gen::<u64>(), r.gen::<u32>())
}

// ---------------------------------------------------------------- compare

struct Truth {
    diff_ticket: f64,
    diff_dessert: f64,
    n: f64,
    weeks: Vec<(f64, f64, f64)>, // per week: dessert on, dessert off, n
}

async fn compare(base: &str, key: &str, days: i64, seed: u64, out: &str) {
    let c = client();
    let started = Instant::now();
    let today = local_day(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64);
    let end_day = today - 1;
    let start_day = end_day - days + 1;
    let menu = get_menu(&c, base, key, "casa-oliva").await;
    let polvo = menu.by_name("Polvo");

    // Build the world once.
    let mut world: Vec<(i64, CheckSim)> = Vec::new(); // (day, check as it happened)
    let mut truth = Truth { diff_ticket: 0.0, diff_dessert: 0.0, n: 0.0, weeks: vec![(0.0, 0.0, 0.0); ((days + 6) / 7) as usize] };
    let mut r = StdRng::seed_from_u64(seed);
    for day in start_day..=end_day {
        let wf = [1.1, 0.6, 0.7, 0.8, 0.9, 1.2, 1.3][weekday(day) as usize];
        let week = (day - start_day) / 7;
        let arm = arm_on("switchback", day, 0);
        for (meal_start_h, meal_len_min, n) in [(12, 150, (18.0 * wf) as i64), (19, 210, (28.0 * wf) as i64)] {
            let mut tables: Vec<i64> = (1..=40).collect();
            for i in 0..n as usize {
                let j = r.gen_range(i..tables.len());
                tables.swap(i, j);
            }
            for &table in tables.iter().take(n as usize) {
                let local_ms = day * DAY_MS + meal_start_h * 3_600_000 + r.gen_range(0..meal_len_min) * 60_000;
                let seat_ts = local_ms - TZ_OFFSET_MS;
                let s: u64 = r.gen();
                let on = gen_check(&menu, s, true, week, table, seat_ts);
                let off = gen_check(&menu, s, false, week, table, seat_ts);
                truth.diff_ticket += (on.total - off.total) as f64;
                truth.diff_dessert += on.dessert as i64 as f64 - off.dessert as i64 as f64;
                truth.n += 1.0;
                let w = &mut truth.weeks[week as usize];
                w.0 += on.dessert as i64 as f64;
                w.1 += off.dessert as i64 as f64;
                w.2 += 1.0;
                world.push((day, if arm { on } else { off }));
            }
        }
    }
    let n_checks = world.len();
    println!("world: {} days, {} checks, {} diner sessions", days, n_checks, world.iter().map(|w| w.1.sessions.len()).sum::<usize>());

    let modes = [("casa-oliva-a", "A"), ("casa-oliva-b", "B"), ("casa-oliva-c", "C"), ("casa-oliva", "AB")];
    let mut results = Vec::new();
    for (slug, mode) in modes {
        c.post(format!("{base}/api/admin/{slug}/reset")).header("x-key", key).header("content-type", "application/x-www-form-urlencoded").body(format!("confirm={slug}")).send().await.unwrap().error_for_status().unwrap();
        let m = get_menu(&c, base, key, slug).await;
        // Dish ids differ per restaurant: map by name.
        let map: HashMap<i64, i64> = menu.dishes.iter().map(|d| (d.id, m.dishes.iter().find(|x| x.name == d.name).unwrap().id)).collect();
        let mut rr = StdRng::seed_from_u64(seed ^ seed_from_id(slug)); // unique ids per restaurant
        let mut event_posts = Vec::new();
        let mut order_posts: Vec<(String, Value)> = Vec::new();
        let mut csv = String::from("comanda;datahora;mesa;item;qtd;preco\n");
        let mut captured = 0;
        for (i, (day, ck)) in world.iter().enumerate() {
            let week = (day - start_day) / 7;
            let mut sids = Vec::new();
            for s in &ck.sessions {
                let sid = uid(&mut rr);
                let ev: Vec<Value> = s
                    .events
                    .iter()
                    .map(|e| json!({"id": uid(&mut rr), "kind": e.kind, "d": e.d.map(|d| map[&d]), "v": e.v, "ts": ck.seat_ts + 120_000 + e.at}))
                    .collect();
                event_posts.push(json!({"s": {"id": sid, "r": slug, "t": ck.table, "tier": s.tier, "load_ms": s.load_ms, "ts": ck.seat_ts + 120_000}, "e": ev}));
                sids.push(sid);
            }
            let lines: Vec<(i64, i64)> = ck.lines.iter().map(|(d, q)| (map[d], *q)).collect();
            let order_ts = ck.seat_ts + 25 * 60_000;
            let pay_ts = ck.seat_ts + rr.gen_range(60..100) * 60_000;
            let phone = !ck.sessions.is_empty() && rr.gen::<f64>() < p::PHONE_ORDER;
            if mode.contains('B') || (mode.contains('A') && phone) {
                captured += 1; // POS sees every check; phone orders only some
            }
            if mode.contains('A') && phone {
                order_posts.push((
                    "/api/orders".into(),
                    json!({"id": format!("sim{i}"), "r": slug, "s": sids.first(), "t": ck.table, "ts": order_ts,
                           "lines": lines.iter().map(|(d, q)| json!({"d": d, "q": q})).collect::<Vec<_>>()}),
                ));
            }
            if mode.contains('B') {
                let table = if rr.gen::<f64>() < p::POS_TABLE_TYPO { ck.table % 40 + 1 } else { ck.table };
                let (y, mo, d) = civil_from_days(local_day(pay_ts));
                let h = local_hour(pay_ts);
                let mi = ((pay_ts + TZ_OFFSET_MS).rem_euclid(3_600_000)) / 60_000;
                for (dsh, q) in &ck.lines {
                    let info = menu.get(*dsh);
                    // The till names coffee differently: shows up as an unmatched POS item.
                    let name = if info.name.contains("espresso") { "Espresso".to_string() } else { info.name.clone() };
                    csv += &format!("{i};{y}-{mo:02}-{d:02} {h:02}:{mi:02};{table};{name};{q};{}\n", brl(info.price_cents).replace("R$ ", ""));
                }
            }
            if mode == "C" {
                let compliance = (p::WAITER_START - p::WAITER_DECAY * week as f64).max(0.5);
                if rr.gen::<f64>() < compliance {
                    captured += 1;
                    let ls: Vec<Value> = lines
                        .iter()
                        .filter(|(d, _)| !(m.get(*d).category == DESSERT_CATEGORY && rr.gen::<f64>() < p::WAITER_FORGETS_DESSERT))
                        .map(|(d, q)| json!({"d": d, "q": q}))
                        .collect();
                    if !ls.is_empty() {
                        order_posts.push((format!("/api/staff/{slug}/tap"), json!({"id": format!("sim{i}"), "r": slug, "t": ck.table, "ts": order_ts, "lines": ls})));
                    }
                }
            }
        }
        let n_ev = event_posts.len();
        let errs = stream::iter(event_posts.into_iter().map(|b| (String::from("/api/events"), b)).chain(order_posts.into_iter()))
            .map(|(path, body)| {
                let c = c.clone();
                let url = format!("{base}{path}");
                let key = key.to_string();
                async move {
                    match c.post(url).header("x-key", key).header("content-type", "application/json").body(body.to_string()).send().await {
                        Ok(r) if r.status().is_success() => 0,
                        Ok(r) => {
                            eprintln!("{} {}", r.status(), r.text().await.unwrap_or_default());
                            1
                        }
                        Err(e) => {
                            eprintln!("{e}");
                            1
                        }
                    }
                }
            })
            .buffer_unordered(48)
            .fold(0, |a, b| async move { a + b })
            .await;
        if mode.contains('B') {
            let r: Value = c
                .post(format!("{base}/api/admin/{slug}/pos"))
                .header("x-key", key)
                .header("content-type", "text/csv")
                .body(csv)
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
            println!("  {slug}: POS import {r}");
        }
        let rep: Value = c
            .get(format!("{base}/api/admin/{slug}/report.json?days={days}&to={}", ymd(end_day)))
            .header("x-key", key)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let leak_names: Vec<String> = rep["leaks"].as_array().unwrap().iter().map(|l| l["name"].as_str().unwrap().to_string()).collect();
        let polvo_name = menu.get(polvo).name.clone();
        let res = json!({
            "slug": slug, "mode": mode, "event_batches": n_ev, "http_errors": errs,
            "checks_true": n_checks, "checks_captured": captured, "capture_rate": captured as f64 / n_checks as f64,
            "measured": {
                "checks": rep["checks"], "uplift_ticket_brl": rep["uplift_ticket_cents"].as_f64().unwrap_or(f64::NAN) / 100.0,
                "ci95_brl": [rep["uplift_ci95"][0].as_f64().map(|x| x / 100.0), rep["uplift_ci95"][1].as_f64().map(|x| x / 100.0)],
                "dessert_on": rep["ar_on"]["dessert_attach"], "dessert_off": rep["ar_off"]["dessert_attach"],
                "uplift_dessert_pp": rep["uplift_dessert_pp"], "checks_with_scan": rep["checks_with_scan"],
                "unmatched_lines": rep["unmatched_lines"], "leaks": leak_names,
                "found_planted_leak": leak_names.contains(&polvo_name),
                "weeks": rep["weeks"],
            },
        });
        println!(
            "  {slug} [{mode}] captured {:.0}% · ticket uplift R$ {:.2} (CI {:?}) · dessert {:+.1} pp · leak found: {}",
            res["capture_rate"].as_f64().unwrap() * 100.0,
            res["measured"]["uplift_ticket_brl"].as_f64().unwrap_or(f64::NAN),
            res["measured"]["ci95_brl"],
            res["measured"]["uplift_dessert_pp"].as_f64().unwrap_or(f64::NAN),
            res["measured"]["found_planted_leak"]
        );
        results.push(res);
    }
    let truth_json = json!({
        "uplift_ticket_brl": truth.diff_ticket / truth.n / 100.0,
        "uplift_dessert_pp": truth.diff_dessert / truth.n * 100.0,
        "planted_leak": menu.get(polvo).name,
        "weeks": truth.weeks.iter().map(|(on, off, n)| json!({"dessert_if_on": on / n, "dessert_if_off": off / n})).collect::<Vec<_>>(),
    });
    println!(
        "TRUTH: ticket uplift R$ {:.2} · dessert {:+.1} pp   ({:.1}s)",
        truth_json["uplift_ticket_brl"].as_f64().unwrap(),
        truth_json["uplift_dessert_pp"].as_f64().unwrap(),
        started.elapsed().as_secs_f64()
    );
    let doc = json!({ "days": days, "from": ymd(start_day), "to": ymd(end_day), "seed": seed, "truth": truth_json, "modes": results,
        "assumptions": {
            "scan_rate": p::SCAN, "ios_share": p::IOS, "android_arcore_share": p::ANDROID_ARCORE, "old_browser": p::OLD_BROWSER,
            "base_dessert": p::BASE_DESSERT, "ar_dessert_lift": p::AR_DESSERT_LIFT, "novelty_floor": p::NOVELTY_FLOOR,
            "novelty_weeks": p::NOVELTY_WEEKS, "phone_order_share": p::PHONE_ORDER, "pos_table_typo": p::POS_TABLE_TYPO,
            "waiter_compliance_week1": p::WAITER_START, "waiter_decay_per_week": p::WAITER_DECAY, "waiter_forgets_dessert": p::WAITER_FORGETS_DESSERT
        }});
    if let Some(dir) = std::path::Path::new(out).parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    std::fs::write(out, serde_json::to_string_pretty(&doc).unwrap()).unwrap();
    println!("wrote {out}");
}

// ---------------------------------------------------------------- load test

fn percentile(v: &mut [f64], p: f64) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[((v.len() as f64 - 1.0) * p).round() as usize]
}

async fn load(base: &str, stages: &[usize], secs: u64, out: &str) {
    let c = client();
    let mut report = Vec::new();
    for &users in stages {
        let deadline = Instant::now() + std::time::Duration::from_secs(secs);
        let tasks: Vec<_> = (0..users)
            .map(|u| {
                let c = c.clone();
                let base = base.to_string();
                tokio::spawn(async move {
                    let mut r = StdRng::seed_from_u64(u as u64 * 7919 + 1);
                    let mut lat: HashMap<&'static str, Vec<f64>> = HashMap::new();
                    let mut errors = 0u64;
                    while Instant::now() < deadline {
                        let table = r.gen_range(1..=40);
                        let t = Instant::now();
                        let page = c.get(format!("{base}/m/casa-oliva?mesa={table}")).send().await;
                        let body = match page {
                            Ok(p) if p.status().is_success() => p.text().await.unwrap_or_default(),
                            _ => {
                                errors += 1;
                                continue;
                            }
                        };
                        lat.entry("menu_page").or_default().push(t.elapsed().as_secs_f64() * 1000.0);
                        let sid = body.split("\"sid\":\"").nth(1).and_then(|s| s.split('"').next()).unwrap_or("x").to_string();
                        let ev: Vec<Value> = (0..5)
                            .map(|i| json!({"id": format!("{sid}e{i}"), "kind": if i == 0 {"menu_open"} else {"dish_open"}, "d": if i == 0 {Value::Null} else {json!(r.gen_range(1..=13))}}))
                            .collect();
                        let t = Instant::now();
                        match c.post(format!("{base}/api/events")).body(json!({"s": {"id": sid, "r": "casa-oliva", "t": table}, "e": ev}).to_string()).send().await {
                            Ok(x) if x.status().is_success() => lat.entry("events").or_default().push(t.elapsed().as_secs_f64() * 1000.0),
                            _ => errors += 1,
                        }
                        if r.gen::<f64>() < 0.1 {
                            let t = Instant::now();
                            let o = json!({"id": format!("load{u}{}", r.gen::<u32>()), "r": "casa-oliva", "s": sid, "t": table, "lines": [{"d": 1, "q": 1}, {"d": 9, "q": 1}]});
                            match c.post(format!("{base}/api/orders")).body(o.to_string()).send().await {
                                Ok(x) if x.status().is_success() => lat.entry("order").or_default().push(t.elapsed().as_secs_f64() * 1000.0),
                                _ => errors += 1,
                            }
                        }
                        // A diner reads for a moment before the next action.
                        tokio::time::sleep(std::time::Duration::from_millis(r.gen_range(200..800))).await;
                    }
                    (lat, errors)
                })
            })
            .collect();
        let mut all: HashMap<&'static str, Vec<f64>> = HashMap::new();
        let mut errors = 0;
        for t in tasks {
            let (lat, e) = t.await.unwrap();
            errors += e;
            for (k, v) in lat {
                all.entry(k).or_default().extend(v);
            }
        }
        let total: usize = all.values().map(|v| v.len()).sum();
        let mut row = json!({"users": users, "secs": secs, "requests": total, "rps": total as f64 / secs as f64, "errors": errors});
        for (k, v) in all.iter_mut() {
            row[*k] = json!({"n": v.len(), "p50_ms": percentile(v, 0.5), "p95_ms": percentile(v, 0.95), "p99_ms": percentile(v, 0.99)});
        }
        println!(
            "{users:>5} users: {:>7.0} req/s · errors {errors} · menu p95 {:.1} ms · events p95 {:.1} ms · order p95 {:.1} ms",
            row["rps"].as_f64().unwrap(),
            row["menu_page"]["p95_ms"].as_f64().unwrap_or(0.0),
            row["events"]["p95_ms"].as_f64().unwrap_or(0.0),
            row["order"]["p95_ms"].as_f64().unwrap_or(0.0)
        );
        report.push(row);
    }
    if let Some(dir) = std::path::Path::new(out).parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    std::fs::write(out, serde_json::to_string_pretty(&json!({"stages": report})).unwrap()).unwrap();
    println!("wrote {out}");
}
