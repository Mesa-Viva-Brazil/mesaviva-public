//! Owner analytics. Every metric joins menu behaviour (sessions/events) to what was
//! actually sold (the ledger: B till export, A phone orders, C waiter taps) through the same
//! key: table + local day + meal.
//!
//! `build` reads only the daily rollups kept by `ledger.rs` (r_check, r_item_day,
//! r_dish_views_day, r_sessions_day): a 28-day view reads a few thousand rows instead of
//! scanning every order line and menu event. `build_raw` is the previous SQL over the raw
//! tables, kept for development only (`report.json?engine=raw` with MV_DEV=1): CI compares the
//! two reports on the demo data.

use crate::q;
use mesaviva_core::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use worker::{D1Database, Result};

use crate::db::Menu;

#[derive(Serialize, Deserialize, Default, Clone)]
pub struct DishStat {
    pub id: i64,
    pub name: String,
    pub category: String,
    pub has_3d: bool,
    pub price_cents: i64,
    pub views: i64,
    pub views_3d: i64,
    pub ar_opens: i64,
    pub avg_dwell_s: f64,
    pub converted: i64,
    pub conversion: f64,
    pub qty_sold: i64,
    pub revenue_cents: i64,
    pub view_share: f64,
    pub quadrant: String,
    pub leak_hint: Option<String>,
}

#[derive(Serialize, Deserialize, Default, Clone)]
pub struct Arm {
    pub checks: i64,
    pub avg_ticket_cents: f64,
    pub dessert_attach: f64,
    pub sd_ticket: f64,
}

#[derive(Serialize, Deserialize, Default, Clone)]
pub struct Week {
    pub label: String,
    pub attach_on: f64,
    pub attach_off: f64,
    pub checks_on: i64,
    pub checks_off: i64,
}

#[derive(Serialize, Deserialize, Default)]
pub struct Report {
    /// When the numbers were computed (ms); reports are cached for a few minutes.
    #[serde(default)]
    pub generated_ms: i64,
    pub restaurant: String,
    pub name: String,
    pub from_day: String,
    pub to_day: String,
    pub sessions: i64,
    pub checks: i64,
    pub checks_with_scan: f64,
    pub revenue_cents: i64,
    pub sources: BTreeMap<String, i64>,
    pub unmatched_lines: i64,
    pub dishes: Vec<DishStat>,
    pub leaks: Vec<DishStat>,
    pub ar_on: Arm,
    pub ar_off: Arm,
    pub uplift_ticket_cents: f64,
    #[serde(with = "nan_pair")]
    pub uplift_ci95: (f64, f64),
    pub uplift_dessert_pp: f64,
    pub incremental_revenue_cents: f64,
    #[serde(with = "nan_pair")]
    pub incremental_ci95: (f64, f64),
    pub weeks: Vec<Week>,
    pub tiers: Vec<(String, i64, f64)>,
}


// Raw-table SQL (build_raw, dev only). Local time is UTC-3 (no DST): local ms = ts - 10 800 000.
// A check = table + local day + meal (lunch before 16h). Within a check the best source wins:
// B (till) > C (waiter) > A (phone), as in the ledger.
const LINES: &str = "l AS (
  SELECT o.table_no AS t, (o.ts - 10800000) / 86400000 AS day,
         CASE WHEN ((o.ts - 10800000) % 86400000) < 57600000 THEN 0 ELSE 1 END AS meal,
         o.source AS src, ol.dish_id AS dish, ol.qty AS qty, ol.price_cents AS price
  FROM orders o JOIN order_lines ol ON ol.order_id = o.id
  WHERE o.restaurant_id = ?1 AND o.ts >= ?2 AND o.ts < ?3),
-- one pass (window function) instead of joining every line against the B checks:
-- the join cost ~10k x 1k row reads per query on D1 and blew the free daily read quota
lb AS (SELECT l.*, CASE src WHEN 'A' THEN 1 WHEN 'C' THEN 2 ELSE 3 END AS p FROM l),
lm AS (SELECT lb.*, MAX(p) OVER (PARTITION BY t, day, meal) AS mp FROM lb),
eff AS (SELECT t, day, meal, src, dish, qty, price FROM lm WHERE p = mp)";
const SESS: &str = "s AS (
  SELECT id, table_no AS t, (started_at - 10800000) / 86400000 AS day,
         CASE WHEN ((started_at - 10800000) % 86400000) < 57600000 THEN 0 ELSE 1 END AS meal, arm
  FROM sessions WHERE restaurant_id = ?1 AND started_at >= ?2 AND started_at < ?3)";

#[derive(Deserialize)]
struct CheckRow {
    day: f64,
    total: f64,
    dessert: f64,
    arm: Option<f64>,
}
#[derive(Deserialize)]
struct SaleRow {
    src: String,
    dish: Option<f64>,
    qty: f64,
    rev: f64,
}
#[derive(Deserialize)]
struct DishEv {
    dish: f64,
    views: f64,
    v3d: f64,
    ar: f64,
    dwell: Option<f64>,
    dwell_n: f64,
    conv: f64,
}
#[derive(Deserialize)]
struct TierRow {
    tier: String,
    n: f64,
    load: Option<f64>,
}

/// Minutes a computed report is reused (Workers Cache API: free, no D1 reads).
pub const CACHE_MIN: i64 = 10;

/// The report for a date range, from the edge cache when fresh, else computed and cached.
/// The key includes the restaurant's data_version, so a POS import or reset shows at once.
pub async fn cached(db: &D1Database, menu: &Menu, from_day: i64, to_day: i64) -> Result<Report> {
    let r = &menu.restaurant;
    let key = format!("https://cache.mesaviva.internal/report/{}/{}/{}/{}", r.slug, from_day, to_day, r.data_version);
    let cache = worker::Cache::default();
    if let Ok(Some(mut hit)) = cache.get(&key, false).await {
        if let Ok(rep) = hit.json::<Report>().await {
            return Ok(rep);
        }
    }
    crate::ledger::refresh(db, r.id).await?;
    let rep = build(db, menu, from_day, to_day).await?;
    if let Ok(mut res) = worker::Response::from_json(&rep) {
        let _ = res.headers_mut().set("cache-control", &format!("public, max-age={}", CACHE_MIN * 60));
        let _ = cache.put(&key, res).await;
    }
    Ok(rep)
}

/// The report from the daily rollups (call `ledger::refresh` first).
pub async fn build(db: &D1Database, menu: &Menu, from_day: i64, to_day: i64) -> Result<Report> {
    let rid = menu.restaurant.id;
    let stmts = vec![
        // 0: one row per dine-in check (switchback arms, ticket CI, dessert attach)
        q!(db, "SELECT local_day AS day, total_cents AS total, dessert, arm FROM r_check
                WHERE restaurant_id = ?1 AND local_day BETWEEN ?2 AND ?3 AND channel = 'salao'", rid, from_day, to_day)?,
        // 1: sales by source x dish (every channel)
        q!(db, "SELECT source AS src, dish_id AS dish, SUM(qty) AS qty, SUM(revenue_cents) AS rev FROM r_item_day
                WHERE restaurant_id = ?1 AND local_day BETWEEN ?2 AND ?3 GROUP BY source, dish_id", rid, from_day, to_day)?,
        // 2: per-dish menu behaviour and conversion
        q!(db, "SELECT dish_id AS dish, SUM(views) AS views, SUM(v3d) AS v3d, SUM(ar) AS ar, SUM(dwell_sum) AS dwell,
                       SUM(dwell_n) AS dwell_n, SUM(converted) AS conv
                FROM r_dish_views_day WHERE restaurant_id = ?1 AND local_day BETWEEN ?2 AND ?3 GROUP BY dish_id", rid, from_day, to_day)?,
        // 3: device tiers and load time
        q!(db, "SELECT tier, SUM(n) AS n, SUM(load_sum) / NULLIF(SUM(load_n), 0) AS load FROM r_sessions_day
                WHERE restaurant_id = ?1 AND local_day BETWEEN ?2 AND ?3 GROUP BY tier ORDER BY n DESC", rid, from_day, to_day)?,
        // 4: real cost of a portion from the fichas técnicas (custos.rs)
        crate::custos::cost_stmt(db, rid)?,
    ];
    let res = crate::db::batch(db, stmts).await?;
    let costs = crate::custos::cost_map(res[4].results()?);
    Ok(compute(menu, from_day, to_day, res[0].results()?, res[1].results()?, res[2].results()?, res[3].results()?, &costs))
}

/// The same report straight from the raw tables (orders, order_lines, sessions, events).
/// Development only: it scans every row of the period (this is what blew the D1 read quota).
pub async fn build_raw(db: &D1Database, menu: &Menu, from_day: i64, to_day: i64) -> Result<Report> {
    let rid = menu.restaurant.id;
    let from_ms = from_day * DAY_MS - TZ_OFFSET_MS;
    let to_ms = (to_day + 1) * DAY_MS - TZ_OFFSET_MS;
    let stmts = vec![
        // 0: one row per check
        q!(db, &format!(
            "WITH {LINES}, {SESS},
             ck AS (SELECT eff.t, eff.day, eff.meal, SUM(eff.qty * eff.price) AS total,
                           MAX(CASE WHEN d.category = ?4 THEN 1 ELSE 0 END) AS dessert
                    FROM eff LEFT JOIN dishes d ON d.id = eff.dish GROUP BY eff.t, eff.day, eff.meal),
             sa AS (SELECT t, day, meal, MAX(arm) AS arm FROM s GROUP BY t, day, meal)
             SELECT ck.day, ck.total, ck.dessert, sa.arm FROM ck LEFT JOIN sa USING (t, day, meal)"),
            rid, from_ms, to_ms, DESSERT_CATEGORY)?,
        // 1: sales by source x dish
        q!(db, &format!("WITH {LINES} SELECT src, dish, SUM(qty) AS qty, SUM(qty * price) AS rev FROM eff GROUP BY src, dish"),
            rid, from_ms, to_ms)?,
        // 2: per-dish menu behaviour, and how many viewing sessions ended with the dish on their check
        q!(db, &format!(
            "WITH {LINES},
             ev AS (SELECT e.session_id AS sid, e.kind, e.dish_id AS dish, e.value,
                           (ss.table_no * 100000 + (ss.started_at - 10800000) / 86400000) * 2
                             + CASE WHEN ((ss.started_at - 10800000) % 86400000) < 57600000 THEN 0 ELSE 1 END AS ck
                    FROM sessions ss JOIN events e ON e.session_id = ss.id
                    WHERE ss.restaurant_id = ?1 AND ss.started_at >= ?2 AND ss.started_at < ?3 AND e.dish_id IS NOT NULL),
             v AS (SELECT DISTINCT sid, dish, ck FROM ev WHERE kind = 'dish_open'),
             -- (check, dish) as one number so SQLite answers the IN from a temporary index
             conv AS (SELECT dish, COUNT(*) AS n FROM v
                      WHERE ck * 100000 + dish IN (SELECT ((t * 100000 + day) * 2 + meal) * 100000 + dish FROM eff WHERE dish IS NOT NULL)
                      GROUP BY dish),
             agg AS (SELECT dish,
                       COUNT(DISTINCT CASE WHEN kind = 'dish_open' THEN sid END) AS views,
                       SUM(kind = 'view3d') AS v3d, SUM(kind = 'ar_launch') AS ar,
                       SUM(CASE WHEN kind = 'dish_close' AND value IS NOT NULL THEN MIN(MAX(value, 0), 600) END) AS dwell,
                       SUM(kind = 'dish_close' AND value IS NOT NULL) AS dwell_n
                     FROM ev GROUP BY dish)
             SELECT agg.dish, agg.views, agg.v3d, agg.ar, agg.dwell, agg.dwell_n, COALESCE(conv.n, 0) AS conv
             FROM agg LEFT JOIN conv ON conv.dish = agg.dish"),
            rid, from_ms, to_ms)?,
        // 3: device tiers and load time
        q!(db, "SELECT tier, COUNT(*) AS n, AVG(load_ms) AS load FROM sessions
                WHERE restaurant_id = ?1 AND started_at >= ?2 AND started_at < ?3 GROUP BY tier ORDER BY n DESC",
            rid, from_ms, to_ms)?,
        // 4: real cost of a portion (the same in both engines)
        crate::custos::cost_stmt(db, rid)?,
    ];
    let res = crate::db::batch(db, stmts).await?;
    let check_rows: Vec<CheckRow> = res[0].results()?;
    let sales: Vec<SaleRow> = res[1].results()?;
    let evs: Vec<DishEv> = res[2].results()?;
    let tier_rows: Vec<TierRow> = res[3].results()?;
    let costs = crate::custos::cost_map(res[4].results()?);
    Ok(compute(menu, from_day, to_day, check_rows, sales, evs, tier_rows, &costs))
}

/// JSON has no NaN: store a missing confidence interval as null and read it back as NaN.
mod nan_pair {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    pub fn serialize<S: Serializer>(v: &(f64, f64), s: S) -> Result<S::Ok, S::Error> {
        let f = |x: f64| if x.is_finite() { Some(x) } else { None };
        (f(v.0), f(v.1)).serialize(s)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<(f64, f64), D::Error> {
        let (a, b): (Option<f64>, Option<f64>) = Deserialize::deserialize(d)?;
        Ok((a.unwrap_or(f64::NAN), b.unwrap_or(f64::NAN)))
    }
}

struct Check {
    day: i64,
    total: i64,
    dessert: bool,
    arm: bool,
}

/// `costs`: dish id -> real cost of a portion (complete fichas técnicas, custos.rs). The
/// menu-engineering matrix uses price − cost for those dishes and price × margin_pct otherwise.
#[allow(clippy::too_many_arguments)]
fn compute(menu: &Menu, from_day: i64, to_day: i64, check_rows: Vec<CheckRow>, sales: Vec<SaleRow>, evs: Vec<DishEv>, tier_rows: Vec<TierRow>, costs: &HashMap<i64, f64>) -> Report {
    let known: HashSet<i64> = menu.dishes.iter().map(|d| d.id).collect();
    let mut scanned = 0;
    let checks: Vec<Check> = check_rows
        .into_iter()
        .map(|r| {
            let day = r.day as i64;
            // Checks without any scan get the day's arm (switchback is per day; under "on" they count as on).
            let arm = match r.arm {
                Some(a) => {
                    scanned += 1;
                    a != 0.0
                }
                None => arm_on(&menu.restaurant.ar_schedule, day, 1),
            };
            Check { day, total: r.total as i64, dessert: r.dessert != 0.0, arm }
        })
        .collect();

    let mut sources: BTreeMap<String, i64> = BTreeMap::new();
    let (mut unmatched, mut total_revenue) = (0, 0);
    let mut qty_sold: HashMap<i64, i64> = HashMap::new();
    let mut revenue: HashMap<i64, i64> = HashMap::new();
    for s in sales {
        *sources.entry(s.src).or_default() += s.qty as i64;
        total_revenue += s.rev as i64;
        match s.dish.map(|d| d as i64).filter(|d| known.contains(d)) {
            Some(d) => {
                *qty_sold.entry(d).or_default() += s.qty as i64;
                *revenue.entry(d).or_default() += s.rev as i64;
            }
            None => unmatched += s.qty as i64,
        }
    }
    let ev: HashMap<i64, DishEv> = evs.into_iter().map(|e| (e.dish as i64, e)).collect();

    let total_views: i64 = ev.values().map(|e| e.views as i64).sum();
    let mut dishes: Vec<DishStat> = menu
        .dishes
        .iter()
        .map(|d| {
            let e = ev.get(&d.id);
            let views = e.map(|e| e.views as i64).unwrap_or(0);
            let conv = e.map(|e| e.conv as i64).unwrap_or(0);
            let dn = e.map(|e| e.dwell_n).unwrap_or(0.0);
            DishStat {
                id: d.id,
                name: d.name.clone(),
                category: d.category.clone(),
                has_3d: d.model.is_some(),
                price_cents: d.price_cents,
                views,
                views_3d: e.map(|e| e.v3d as i64).unwrap_or(0),
                ar_opens: e.map(|e| e.ar as i64).unwrap_or(0),
                avg_dwell_s: if dn > 0.0 { e.and_then(|e| e.dwell).unwrap_or(0.0) / dn } else { 0.0 },
                converted: conv,
                conversion: if views > 0 { conv as f64 / views as f64 } else { 0.0 },
                qty_sold: qty_sold.get(&d.id).copied().unwrap_or(0),
                revenue_cents: revenue.get(&d.id).copied().unwrap_or(0),
                view_share: if total_views > 0 { views as f64 / total_views as f64 } else { 0.0 },
                ..Default::default()
            }
        })
        .collect();

    // Menu-engineering quadrants (popularity x contribution margin), within category. The margin
    // is the real one (price − cost of the ficha técnica) when the dish has a complete recipe.
    let cats: HashSet<String> = dishes.iter().map(|d| d.category.clone()).collect();
    for cat in &cats {
        let idx: Vec<usize> = (0..dishes.len()).filter(|&i| &dishes[i].category == cat).collect();
        let n = idx.len() as f64;
        let qty_avg = idx.iter().map(|&i| dishes[i].qty_sold as f64).sum::<f64>() / n;
        let cms: Vec<f64> = idx
            .iter()
            .map(|&i| {
                let d = menu.dishes.iter().find(|x| x.id == dishes[i].id).unwrap();
                match costs.get(&d.id) {
                    Some(c) => d.price_cents as f64 - c,
                    None => d.price_cents as f64 * d.margin_pct as f64 / 100.0,
                }
            })
            .collect();
        let cm_avg = cms.iter().sum::<f64>() / n;
        for (k, &i) in idx.iter().enumerate() {
            // Kasavana & Smith use 70% of the average share as the popularity line.
            let popular = dishes[i].qty_sold as f64 >= 0.7 * qty_avg;
            let profitable = cms[k] >= cm_avg;
            dishes[i].quadrant = match (popular, profitable) {
                (true, true) => "Estrela",
                (true, false) => "Burro de carga",
                (false, true) => "Quebra-cabeça",
                (false, false) => "Cão",
            }
            .to_string();
        }
    }

    // Leak list, within each category (desserts naturally convert less than mains):
    // views at/above the category median and conversion clearly below it (min 20 views).
    let median = |mut v: Vec<f64>| -> f64 {
        if v.is_empty() {
            return 0.0;
        }
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        v[v.len() / 2]
    };
    let mut leaks: Vec<DishStat> = Vec::new();
    for cat in &cats {
        let group: Vec<&DishStat> = dishes.iter().filter(|d| &d.category == cat && d.views >= 20).collect();
        if group.len() < 3 {
            continue;
        }
        let med_views = median(group.iter().map(|d| d.views as f64).collect());
        let med_conv = median(group.iter().map(|d| d.conversion).collect());
        let med_dwell = median(group.iter().map(|d| d.avg_dwell_s).collect());
        for d in group {
            if (d.views as f64) < med_views || d.conversion >= med_conv * 0.75 {
                continue;
            }
            let mut d = d.clone();
            d.leak_hint = Some(if d.has_3d && d.views_3d as f64 > d.views as f64 * 0.3 {
                "Muita gente viu em 3D e não pediu: confira se o modelo bate com o prato servido.".into()
            } else if d.avg_dwell_s > med_dwell * 1.3 {
                "Clientes leem com atenção e desistem: revise preço ou porção.".into()
            } else {
                "Chama atenção mas não convence: revise descrição e foto.".into()
            });
            leaks.push(d);
        }
    }
    leaks.sort_by(|a, b| a.conversion.partial_cmp(&b.conversion).unwrap());

    // Arms: AR on vs off (switchback), ticket and dessert attach, with Welch CI.
    let arm_stats = |on: bool| -> Arm {
        let v: Vec<&Check> = checks.iter().filter(|c| c.arm == on).collect();
        let n = v.len() as f64;
        if v.is_empty() {
            return Arm::default();
        }
        let mean = v.iter().map(|c| c.total as f64).sum::<f64>() / n;
        let var = v.iter().map(|c| (c.total as f64 - mean).powi(2)).sum::<f64>() / (n - 1.0).max(1.0);
        Arm {
            checks: v.len() as i64,
            avg_ticket_cents: mean,
            dessert_attach: v.iter().filter(|c| c.dessert).count() as f64 / n,
            sd_ticket: var.sqrt(),
        }
    };
    let (on, off) = (arm_stats(true), arm_stats(false));
    let diff = on.avg_ticket_cents - off.avg_ticket_cents;
    let se = if on.checks > 1 && off.checks > 1 {
        (on.sd_ticket.powi(2) / on.checks as f64 + off.sd_ticket.powi(2) / off.checks as f64).sqrt()
    } else {
        f64::NAN
    };
    let ci = (diff - 1.96 * se, diff + 1.96 * se);

    // Weekly curve (novelty decay).
    let mut weeks: BTreeMap<i64, (i64, i64, i64, i64)> = BTreeMap::new();
    for ck in &checks {
        let w = weeks.entry((ck.day - from_day) / 7).or_default();
        if ck.arm {
            w.0 += 1;
            w.1 += ck.dessert as i64;
        } else {
            w.2 += 1;
            w.3 += ck.dessert as i64;
        }
    }
    let weeks = weeks
        .into_iter()
        .map(|(w, (n_on, d_on, n_off, d_off))| Week {
            label: format!("Sem {} ({})", w + 1, dm(from_day + w * 7)),
            attach_on: if n_on > 0 { d_on as f64 / n_on as f64 } else { 0.0 },
            attach_off: if n_off > 0 { d_off as f64 / n_off as f64 } else { 0.0 },
            checks_on: n_on,
            checks_off: n_off,
        })
        .collect();

    let sessions: i64 = tier_rows.iter().map(|t| t.n as i64).sum();
    let tiers: Vec<(String, i64, f64)> = tier_rows.into_iter().map(|t| (t.tier, t.n as i64, t.load.unwrap_or(0.0))).collect();
    let n_checks = checks.len() as i64;

    Report {
        generated_ms: crate::now_ms(),
        restaurant: menu.restaurant.slug.clone(),
        name: menu.restaurant.name.clone(),
        from_day: ymd(from_day),
        to_day: ymd(to_day),
        sessions,
        checks: n_checks,
        checks_with_scan: if n_checks == 0 { 0.0 } else { scanned as f64 / n_checks as f64 },
        revenue_cents: total_revenue,
        sources,
        unmatched_lines: unmatched,
        dishes,
        leaks,
        uplift_ticket_cents: diff,
        uplift_ci95: ci,
        uplift_dessert_pp: (on.dessert_attach - off.dessert_attach) * 100.0,
        incremental_revenue_cents: diff * on.checks as f64,
        incremental_ci95: (ci.0 * on.checks as f64, ci.1 * on.checks as f64),
        ar_on: on,
        ar_off: off,
        weeks,
        tiers,
    }
}

fn pct(x: f64) -> String {
    format!("{:.0}%", x * 100.0)
}

/// Weekly owner summary in Portuguese, ready to paste into WhatsApp.
pub fn whatsapp_text(r: &Report) -> String {
    let mut s = format!(
        "*Mesa Viva · {}*\nPeríodo: {} a {}\n\n",
        r.name,
        r.from_day.split('-').rev().collect::<Vec<_>>().join("/"),
        r.to_day.split('-').rev().collect::<Vec<_>>().join("/")
    );
    s += &format!("Mesas atendidas: {} · Faturamento medido: {}\n", r.checks, brl(r.revenue_cents));
    s += &format!("Mesas que abriram o cardápio: {}\n\n", pct(r.checks_with_scan));
    s += &format!(
        "*Sobremesa por mesa*\nDias com 3D: {} · Dias sem 3D: {} ({:+.1} p.p.)\n\n",
        pct(r.ar_on.dessert_attach),
        pct(r.ar_off.dessert_attach),
        r.uplift_dessert_pp
    );
    if r.uplift_ci95.0.is_finite() {
        s += &format!(
            "*Ticket médio*\nCom 3D: {} · Sem 3D: {}\nReceita extra estimada: {} (faixa {} a {})\n\n",
            brl(r.ar_on.avg_ticket_cents as i64),
            brl(r.ar_off.avg_ticket_cents as i64),
            brl(r.incremental_revenue_cents as i64),
            brl(r.incremental_ci95.0 as i64),
            brl(r.incremental_ci95.1 as i64)
        );
    }
    if let Some(top) = r.dishes.iter().max_by_key(|d| d.views) {
        s += &format!("Prato mais visto: {} ({} visualizações, {} pediram)\n", top.name, top.views, pct(top.conversion));
    }
    if let Some(l) = r.leaks.first() {
        s += &format!(
            "*Atenção:* olharam muito e pediram pouco: *{}* ({} viram, {} pediram). {}\n",
            l.name,
            l.views,
            pct(l.conversion),
            l.leak_hint.clone().unwrap_or_default()
        );
    }
    s += "\nComparação justa: o 3D liga e desliga em dias alternados.";
    s
}
