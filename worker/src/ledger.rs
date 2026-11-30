//! The sold-everything ledger (Type D 4.1). Mesa Viva works BESIDE the till: it reads what the
//! till sold (CSV export, mode B), what iFood sold (portal report) and what it captured itself
//! (A phone orders, C waiter taps) into one table, `sale_lines`, and keeps daily rollups that the
//! owner screens read instead of raw rows.
//!
//! Dedupe rule (design §4.1):
//! 1. every line has a natural key, so re-importing a file upserts and changes nothing;
//! 2. a dine-in check is table + local day + meal; inside a check the most authoritative source
//!    wins: till/portal (B, I) > waiter (C) > phone (A); iFood and balcão never merge with dine-in;
//! 3. a file replaces that source's lines for the days it covers (it never appends).
//!
//! Rollups (strategy (c)): writers only mark (restaurant, day) dirty; `refresh` recomputes the
//! dirty days in SQL (one atomic batch: delete the day's rollup rows, insert them again), before the
//! next read of the dashboard or the Vendas page, after an import, and nightly from the cron job.

use crate::db::{self, Menu};
use crate::q;
use mesaviva_core::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use worker::{D1Database, D1PreparedStatement, Result};

/// Raw menu events are kept this many days (the nightly job deletes older ones). View rollups of
/// older days are never recomputed, so they are kept forever like every rollup.
pub const EVENTS_KEEP_DAYS: i64 = 90;
/// Import limits (Workers free plan: 10 ms CPU per request, 100k D1 writes a day).
pub const MAX_IMPORT_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_IMPORT_LINES: usize = 20_000;

// Local time is UTC-3 (no DST): local ms = ts - 10 800 000. Lunch is before 16h.
const DAY_OF: &str = "((X - 10800000) / 86400000)";
const MEAL_OF: &str = "(CASE WHEN ((X - 10800000) % 86400000) < 57600000 THEN 0 ELSE 1 END)";
fn day_of(col: &str) -> String {
    DAY_OF.replace('X', col)
}
fn meal_of(col: &str) -> String {
    MEAL_OF.replace('X', col)
}

/// Effective lines of restaurant ?1 for local days ?2..?3: only the best source of each check.
fn eff_cte() -> String {
    let p = "CASE s.source WHEN 'A' THEN 1 WHEN 'C' THEN 2 ELSE 3 END";
    format!(
        "eff AS (SELECT * FROM (SELECT s.*, {p} AS p, MAX({p}) OVER (PARTITION BY s.check_key) AS mp
                 FROM sale_lines s WHERE s.restaurant_id = ?1 AND s.local_day BETWEEN ?2 AND ?3) WHERE p = mp)"
    )
}

fn day_ms(day: i64) -> i64 {
    day * DAY_MS - TZ_OFFSET_MS
}

// ---------- writers ----------

/// Ledger lines for one A/C order, right after its order_lines were inserted (same batch).
/// Same SQL as the backfill in migrations/0007_ledger.sql, so keys match.
pub fn order_stmts(db: &D1Database, order_id: &str, rid: i64, ts: i64) -> Result<Vec<D1PreparedStatement>> {
    let sql = format!(
        "INSERT OR REPLACE INTO sale_lines(line_key, restaurant_id, batch_id, source, channel, check_key, table_no, local_day, meal, ts,
                       item_key, item_name, dish_id, qty, unit_price_cents, discount_cents, total_cents, cancelled)
         SELECT 'o:' || ol.order_id || ':' || ol.rowid, o.restaurant_id, NULL, o.source, 'salao',
                o.table_no || '-' || {d} || '-' || {m}, o.table_no, {d}, {m}, o.ts,
                CASE WHEN ol.dish_id IS NULL THEN 'n:' || lower(ol.item_name) ELSE 'd:' || ol.dish_id END,
                ol.item_name, ol.dish_id, ol.qty, ol.price_cents, 0, ol.qty * ol.price_cents, 0
         FROM orders o JOIN order_lines ol ON ol.order_id = o.id WHERE o.id = ?1",
        d = day_of("o.ts"),
        m = meal_of("o.ts")
    );
    Ok(vec![q!(db, &sql, order_id)?, dirty_stmt(db, rid, local_day(ts))?])
}

pub fn dirty_stmt(db: &D1Database, rid: i64, day: i64) -> Result<D1PreparedStatement> {
    q!(db, "INSERT OR IGNORE INTO ledger_dirty(restaurant_id, local_day) VALUES(?1, ?2)", rid, day)
}

/// Menu events change the view rollups of the session's (start) day: one row read, and at most
/// one write per restaurant and day.
pub fn session_dirty_stmt(db: &D1Database, session_id: &str) -> Result<D1PreparedStatement> {
    q!(db, &format!("INSERT OR IGNORE INTO ledger_dirty(restaurant_id, local_day) SELECT restaurant_id, {} FROM sessions WHERE id = ?1", day_of("started_at")), session_id)
}

/// Everything the ledger holds for a restaurant (demo reset).
pub fn reset_stmts(db: &D1Database, rid: i64) -> Result<Vec<D1PreparedStatement>> {
    ["sale_lines", "import_batches", "pos_item_map", "day_close", "r_item_day", "r_check", "r_day", "r_dish_views_day", "r_sessions_day", "ledger_dirty"]
        .iter()
        .map(|t| q!(db, &format!("DELETE FROM {t} WHERE restaurant_id = ?1"), rid))
        .collect()
}

/// Dev only: mark every day with ledger data or rollups dirty, then recompute.
pub async fn rebuild(db: &D1Database, rid: i64) -> Result<usize> {
    let mut st = Vec::new();
    for t in ["sale_lines", "r_check", "r_item_day", "r_day", "r_dish_views_day", "r_sessions_day"] {
        st.push(q!(db, &format!("INSERT OR IGNORE INTO ledger_dirty SELECT DISTINCT restaurant_id, local_day FROM {t} WHERE restaurant_id = ?1"), rid)?);
    }
    st.push(q!(db, &format!("INSERT OR IGNORE INTO ledger_dirty SELECT DISTINCT restaurant_id, {} FROM sessions WHERE restaurant_id = ?1", day_of("started_at")), rid)?);
    db::batch(db, st).await?;
    refresh(db, rid).await
}

// ---------- rollups ----------

/// Recompute the rollups of every dirty day of a restaurant. Returns how many days.
pub async fn refresh(db: &D1Database, rid: i64) -> Result<usize> {
    #[derive(Deserialize)]
    struct D {
        local_day: f64,
    }
    let days: Vec<D> = db::all(q!(db, "SELECT local_day FROM ledger_dirty WHERE restaurant_id = ?1 ORDER BY local_day", rid)).await?;
    if days.is_empty() {
        return Ok(0);
    }
    let days: Vec<i64> = days.into_iter().map(|d| d.local_day as i64).collect();
    // contiguous runs (gaps of a week or less are cheap to recompute: empty days read nothing)
    let mut runs: Vec<(i64, i64)> = Vec::new();
    for &d in &days {
        match runs.last_mut() {
            Some((_, hi)) if d - *hi <= 7 => *hi = d,
            _ => runs.push((d, d)),
        }
    }
    let keep_from = local_day(crate::now_ms()) - EVENTS_KEEP_DAYS;
    let mut st = Vec::new();
    for (lo, hi) in runs {
        st.extend(recompute(db, rid, lo, hi, keep_from)?);
    }
    db::batch(db, st).await?;
    Ok(days.len())
}

/// Statements that rebuild the rollups of local days lo..=hi (one atomic batch with the others).
fn recompute(db: &D1Database, rid: i64, lo: i64, hi: i64, keep_from: i64) -> Result<Vec<D1PreparedStatement>> {
    let eff = eff_cte();
    let (lo_ms, hi_ms) = (day_ms(lo), day_ms(hi + 1));
    let sess_day = day_of("started_at");
    let mut st = Vec::new();
    for t in ["r_item_day", "r_check", "r_day", "r_sessions_day"] {
        st.push(q!(db, &format!("DELETE FROM {t} WHERE restaurant_id = ?1 AND local_day BETWEEN ?2 AND ?3"), rid, lo, hi)?);
    }
    // what sold, per dish (or unmapped item) and source
    st.push(q!(db, &format!(
        "INSERT INTO r_item_day(restaurant_id, local_day, meal, channel, source, dish_id, item_key, item_name, qty, revenue_cents, discount_cents, lines)
         WITH {eff}
         SELECT ?1, local_day, meal, channel, source, dish_id, CASE WHEN dish_id IS NULL THEN item_key ELSE '' END AS ik,
                CASE WHEN dish_id IS NULL THEN MIN(item_name) ELSE '' END, SUM(qty), SUM(total_cents), SUM(discount_cents), COUNT(*)
         FROM eff WHERE cancelled = 0 GROUP BY local_day, meal, channel, source, dish_id, ik"),
        rid, lo, hi)?);
    // one row per check: ticket, dessert, and the AR arm of the sessions at that table and meal
    // (index sessions_t: a couple of rows per check)
    st.push(q!(db, &format!(
        "INSERT INTO r_check(restaurant_id, local_day, check_key, meal, channel, table_no, source, total_cents, discount_cents, items, dessert, arm)
         WITH {eff},
         ck AS (SELECT e.local_day, e.check_key, e.meal, e.channel, e.table_no, e.source, SUM(e.total_cents) AS tot,
                       SUM(e.discount_cents) AS disc, SUM(e.qty) AS items,
                       MAX(CASE WHEN e.dish_id IN (SELECT id FROM dishes WHERE restaurant_id = ?1 AND category = ?4) THEN 1 ELSE 0 END) AS dessert
                FROM eff e WHERE e.cancelled = 0 GROUP BY e.check_key)
         SELECT ?1, local_day, check_key, meal, channel, table_no, source, tot, disc, items, dessert,
                CASE WHEN channel = 'salao' THEN (SELECT MAX(arm) FROM sessions ss WHERE ss.restaurant_id = ?1 AND ss.table_no = ck.table_no
                    AND ss.started_at >= ck.local_day * 86400000 + 10800000 + ck.meal * 57600000
                    AND ss.started_at < ck.local_day * 86400000 + 10800000 + 57600000 + ck.meal * 28800000) END
         FROM ck"),
        rid, lo, hi, DESSERT_CATEGORY)?);
    // day totals per meal and channel (Vendas page)
    st.push(q!(db, &format!(
        "INSERT INTO r_day(restaurant_id, local_day, meal, channel, revenue_cents, outside_till_cents, discount_cents, cancelled_cents, checks, items)
         WITH {eff}
         SELECT ?1, local_day, meal, channel,
                SUM(CASE WHEN cancelled = 0 THEN total_cents ELSE 0 END),
                SUM(CASE WHEN cancelled = 0 AND source = 'I' THEN total_cents ELSE 0 END),
                SUM(CASE WHEN cancelled = 0 THEN discount_cents ELSE 0 END),
                SUM(CASE WHEN cancelled = 1 THEN total_cents ELSE 0 END),
                COUNT(DISTINCT CASE WHEN cancelled = 0 THEN check_key END),
                SUM(CASE WHEN cancelled = 0 THEN qty ELSE 0 END)
         FROM eff GROUP BY local_day, meal, channel"),
        rid, lo, hi)?);
    // diners' phones (sessions are kept forever, so any day can be recomputed)
    st.push(q!(db, &format!(
        "INSERT INTO r_sessions_day(restaurant_id, local_day, tier, n, load_sum, load_n)
         SELECT ?1, {sess_day}, tier, COUNT(*), COALESCE(SUM(load_ms), 0), COUNT(load_ms) FROM sessions
         WHERE restaurant_id = ?1 AND started_at >= ?2 AND started_at < ?3 GROUP BY 2, 3"),
        rid, lo_ms, hi_ms)?);
    // menu behaviour per dish and arm, and how many viewing sessions had the dish on their check.
    // Raw events older than EVENTS_KEEP_DAYS are gone, so those days keep their rollup.
    let vlo = lo.max(keep_from);
    if vlo <= hi {
        let (vlo_ms, _) = (day_ms(vlo), 0);
        st.push(q!(db, "DELETE FROM r_dish_views_day WHERE restaurant_id = ?1 AND local_day BETWEEN ?2 AND ?3", rid, vlo, hi)?);
        st.push(q!(db, &format!(
            "INSERT INTO r_dish_views_day(restaurant_id, local_day, dish_id, arm, views, v3d, ar, dwell_sum, dwell_n, converted)
             WITH {eff},
             ev AS MATERIALIZED (SELECT e.session_id AS sid, e.kind, e.dish_id AS dish, e.value, ss.arm AS arm, {d} AS day,
                           ss.table_no || '-' || {d} || '-' || {m} AS ck
                    FROM sessions ss JOIN events e ON e.session_id = ss.id
                    WHERE ss.restaurant_id = ?1 AND ss.started_at >= ?4 AND ss.started_at < ?5 AND e.dish_id IS NOT NULL),
             v AS (SELECT DISTINCT sid, dish, ck, day, arm FROM ev WHERE kind = 'dish_open'),
             -- (check, dish) as one string so SQLite answers the IN from a temporary index
             conv AS (SELECT day, dish, arm, COUNT(*) AS n FROM v
                      WHERE ck || '#' || dish IN (SELECT check_key || '#' || dish_id FROM eff WHERE cancelled = 0 AND dish_id IS NOT NULL AND channel = 'salao')
                      GROUP BY day, dish, arm),
             agg AS (SELECT day, dish, arm,
                       COUNT(DISTINCT CASE WHEN kind = 'dish_open' THEN sid END) AS views,
                       SUM(kind = 'view3d') AS v3d, SUM(kind = 'ar_launch') AS ar,
                       COALESCE(SUM(CASE WHEN kind = 'dish_close' AND value IS NOT NULL THEN MIN(MAX(value, 0), 600) END), 0) AS dwell,
                       SUM(kind = 'dish_close' AND value IS NOT NULL) AS dwell_n
                     FROM ev GROUP BY day, dish, arm)
             SELECT ?1, agg.day, agg.dish, agg.arm, agg.views, agg.v3d, agg.ar, agg.dwell, agg.dwell_n, COALESCE(conv.n, 0)
             FROM agg LEFT JOIN conv ON conv.day = agg.day AND conv.dish = agg.dish AND conv.arm = agg.arm",
            d = day_of("ss.started_at"),
            m = meal_of("ss.started_at")),
            rid, vlo, hi, vlo_ms, hi_ms)?);
    }
    st.push(q!(db, "DELETE FROM ledger_dirty WHERE restaurant_id = ?1 AND local_day BETWEEN ?2 AND ?3", rid, lo, hi)?);
    Ok(st)
}

/// Nightly (cron): repair yesterday's rollups (and any day left dirty), drop raw menu events
/// older than EVENTS_KEEP_DAYS and waiter calls answered more than a day ago. Every statement is
/// bounded by an index range, so a run reads about one day of data per restaurant.
pub async fn nightly(db: &D1Database) -> Result<()> {
    #[derive(Deserialize)]
    struct R {
        id: i64,
    }
    let now = crate::now_ms();
    let today = local_day(now);
    let rs: Vec<R> = db::all(q!(db, "SELECT id FROM restaurants")).await?;
    // events of sessions that started in the week before the cutoff (a missed night is caught up)
    let cut = day_ms(today - EVENTS_KEEP_DAYS);
    for r in &rs {
        db::batch(db, vec![
            dirty_stmt(db, r.id, today - 1)?,
            q!(db, "DELETE FROM events WHERE session_id IN (SELECT id FROM sessions WHERE restaurant_id = ?1 AND started_at >= ?2 AND started_at < ?3)",
                r.id, cut - 7 * DAY_MS, cut)?,
            q!(db, "DELETE FROM calls WHERE restaurant_id = ?1 AND ts < ?2 AND status = 'feito'", r.id, now - DAY_MS)?,
        ]).await?;
        refresh(db, r.id).await?;
    }
    Ok(())
}

// ---------- mode B / iFood import ----------

/// Accent-free, lower-case, alphanumeric only ("Filé à Parmegiana" -> "fileaparmegiana").
pub fn norm(s: &str) -> String {
    let map = |c: char| match c {
        'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
        'é' | 'ê' | 'è' => 'e',
        'í' | 'î' => 'i',
        'ó' | 'ô' | 'õ' | 'ö' => 'o',
        'ú' | 'ü' => 'u',
        'ç' => 'c',
        c => c,
    };
    s.trim().to_lowercase().chars().map(map).filter(|c| c.is_ascii_alphanumeric()).collect()
}

/// "1.234,56" (BR), "1,234.56" and "1234.56" (US), "R$ 12,50", "-3,00".
pub fn parse_num(s: &str) -> Option<f64> {
    let s: String = s.trim().trim_start_matches("R$").trim().chars().filter(|c| !c.is_whitespace()).collect();
    if s.is_empty() {
        return None;
    }
    let (c, d) = (s.rfind(','), s.rfind('.'));
    let t = match (c, d) {
        (Some(c), Some(d)) if c > d => s.replace('.', "").replace(',', "."),
        (Some(_), Some(_)) => s.replace(',', ""),
        (Some(_), None) => s.replace(',', "."),
        _ => s,
    };
    t.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// Exports from Brazilian tills are often Windows-1252, not UTF-8.
pub fn decode_text(b: &[u8]) -> String {
    let b = b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(b);
    match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        Err(_) => b
            .iter()
            .map(|&x| match x {
                0x80 => '€',
                0x96 => '–',
                0x97 => '—',
                0x91 | 0x92 => '\'',
                0x93 | 0x94 => '"',
                0x80..=0x9F => ' ',
                x => x as char, // ISO-8859-1 = first 256 code points
            })
            .collect(),
    }
}

/// Columns an export can map, with the header names we recognise (normalised).
pub const FIELDS: &[(&str, &str, bool, &[&str])] = &[
    ("check", "Comanda / pedido", true, &["checkid", "comanda", "conta", "check", "pedido", "npedido", "numeropedido", "numerodopedido", "idpedido", "cupom", "venda", "ncomanda", "numerocomanda"]),
    ("datetime", "Data e hora", false, &["datetime", "datahora", "dataehora", "datahoravenda", "datadopedido", "horariodopedido"]),
    ("date", "Data", false, &["data", "date", "dia", "datavenda", "datadavenda", "dtvenda"]),
    ("time", "Hora", false, &["hora", "horario", "time", "horavenda"]),
    ("table", "Mesa", false, &["table", "mesa", "nmesa", "numeromesa", "mesacomanda"]),
    ("item", "Item / produto", true, &["item", "produto", "prato", "descricao", "nomeproduto", "descricaoproduto", "descricaodoproduto", "nomedoitem", "itens"]),
    ("code", "Código do produto", false, &["codigo", "cod", "codproduto", "codigoproduto", "sku", "codigodoproduto", "plu"]),
    ("qty", "Quantidade", false, &["qty", "qtd", "qtde", "quantidade", "quant"]),
    ("price", "Preço unitário", false, &["unitprice", "preco", "valor", "price", "precounitario", "valorunitario", "vlunit", "vlunitario", "precounit"]),
    ("total", "Valor total do item", false, &["total", "valortotal", "vltotal", "subtotal", "totalitem", "valoritem"]),
    ("discount", "Desconto", false, &["desconto", "discount", "vldesconto", "valordesconto"]),
    ("cancelled", "Cancelado", false, &["cancelado", "cancelada", "cancelled", "status", "situacao", "estornado"]),
    ("channel", "Canal (salão, iFood, balcão)", false, &["canal", "origem", "channel", "tipodevenda", "tipovenda", "modalidade"]),
];

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct ImportResult {
    pub ok: bool,
    pub duplicate: bool,
    pub batch: i64,
    pub checks: usize,
    pub lines: usize,
    pub unmatched: usize,
    pub skipped: usize,
    pub days: usize,
    pub from: String,
    pub to: String,
    pub revenue_cents: i64,
}

pub enum Import {
    Done(ImportResult),
    /// The file's columns could not be resolved (or a preview was asked): show the mapping form.
    NeedMap(Value),
}

struct Row {
    ext: String,
    ts: i64,
    table: Option<i64>,
    channel: &'static str,
    item_key: String,
    item_name: String,
    qty: f64,
    unit: i64,
    discount: i64,
    cancelled: bool,
}

fn channel_of(s: &str) -> Option<&'static str> {
    let n = norm(s);
    if n.is_empty() {
        None
    } else if n.contains("ifood") {
        Some("ifood")
    } else if ["balc", "retira", "viagem", "delivery", "entrega", "takeaway", "levar"].iter().any(|k| n.contains(k)) {
        Some("balcao")
    } else {
        Some("salao")
    }
}

fn truthy(s: &str) -> bool {
    let n = norm(s);
    matches!(n.as_str(), "1" | "s" | "sim" | "x" | "true" | "yes" | "y") || n.contains("cancel") || n.contains("estorn")
}

/// Import a till (source "B") or iFood portal (source "I") export.
/// `map`: field -> header chosen by the owner (saved for next time); `preview`: only resolve columns.
pub async fn import(db: &D1Database, m: &Menu, body: &[u8], source: &str, file_name: &str, map: Option<HashMap<String, String>>, preview: bool) -> Result<Import> {
    let rid = m.restaurant.id;
    let text = decode_text(body);
    let first = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let delim = [b';', b',', b'\t'].into_iter().max_by_key(|&d| first.matches(d as char).count()).unwrap_or(b',');
    let mut rdr = csv::ReaderBuilder::new().delimiter(delim).flexible(true).from_reader(text.as_bytes());
    let headers: Vec<String> = rdr.headers().map_err(|_| crate::bad("não consegui ler o cabeçalho do arquivo"))?.iter().map(|h| h.trim().to_string()).collect();
    let hn: Vec<String> = headers.iter().map(|h| norm(h)).collect();
    let find = |h: &str| hn.iter().position(|x| *x == norm(h));

    // resolve columns: the owner's choice > the mapping saved last time > recognised names
    let saved: Option<HashMap<String, String>> = if map.is_none() {
        #[derive(Deserialize)]
        struct S {
            map: String,
        }
        db::first::<S>(q!(db, "SELECT map FROM import_mappings WHERE restaurant_id = ?1 AND source = ?2", rid, source)).await?.and_then(|s| serde_json::from_str(&s.map).ok())
    } else {
        None
    };
    let mut cols: HashMap<&str, usize> = HashMap::new();
    for (f, _, _, names) in FIELDS {
        let pick = match (&map, &saved) {
            (Some(mm), _) => mm.get(*f).filter(|h| !h.is_empty()).and_then(|h| find(h)),
            (None, Some(sv)) => sv.get(*f).and_then(|h| find(h)).or_else(|| hn.iter().position(|h| names.contains(&h.as_str()))),
            (None, None) => hn.iter().position(|h| names.contains(&h.as_str())),
        };
        if let Some(i) = pick {
            cols.insert(f, i);
        }
    }
    let mut missing: Vec<&str> = FIELDS.iter().filter(|f| f.2 && !cols.contains_key(f.0)).map(|f| f.0).collect();
    if !cols.contains_key("datetime") && !cols.contains_key("date") {
        missing.push("date");
    }
    if preview || !missing.is_empty() {
        let guess: BTreeMap<&str, &str> = cols.iter().map(|(f, &i)| (*f, headers[i].as_str())).collect();
        let fields: Vec<Value> = FIELDS.iter().map(|(k, label, req, _)| json!({ "key": k, "label": label, "required": req })).collect();
        return Ok(Import::NeedMap(json!({ "need_map": true, "headers": headers, "guess": guess, "missing": missing, "fields": fields })));
    }

    // items: the owner's mapping first, then the menu's names and slugs
    #[derive(Deserialize)]
    struct MapRow {
        item_key: String,
        dish_id: Option<i64>,
    }
    let known: HashMap<String, Option<i64>> = db::all::<MapRow>(q!(db, "SELECT item_key, dish_id FROM pos_item_map WHERE restaurant_id = ?1 AND source = ?2", rid, source))
        .await?
        .into_iter()
        .map(|r| (r.item_key, r.dish_id))
        .collect();
    let by_name: HashMap<String, (i64, i64)> = m.dishes.iter().flat_map(|d| [(norm(&d.name), (d.id, d.price_cents)), (norm(&d.slug), (d.id, d.price_cents))]).collect();
    let price_of: HashMap<i64, i64> = m.dishes.iter().map(|d| (d.id, d.price_cents)).collect();

    let mut rows: Vec<Row> = Vec::new();
    let mut skipped = 0usize;
    for rec in rdr.records() {
        let Ok(rec) = rec else {
            skipped += 1;
            continue;
        };
        if rows.len() + skipped >= MAX_IMPORT_LINES {
            return Err(crate::bad(&format!("arquivo com mais de {MAX_IMPORT_LINES} linhas: exporte períodos menores (por exemplo, um mês por arquivo)")));
        }
        let get = |f: &str| cols.get(f).and_then(|&i| rec.get(i)).unwrap_or("").trim();
        let when = if cols.contains_key("datetime") { get("datetime").to_string() } else { format!("{} {}", get("date"), get("time")).trim().to_string() };
        let name: String = get("item").chars().take(80).collect();
        let ext: String = get("check").chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(40).collect();
        let Some(ts) = parse_local_datetime(&when) else {
            skipped += 1;
            continue;
        };
        if name.is_empty() || ext.is_empty() {
            skipped += 1;
            continue;
        }
        let qty = parse_num(get("qty")).unwrap_or(1.0);
        if !(qty > 0.0 && qty <= 1000.0) {
            skipped += 1;
            continue;
        }
        let code = get("code");
        let item_key = if code.is_empty() { format!("n:{}", norm(&name)) } else { format!("c:{}", norm(code)) };
        let table = get("table").parse::<i64>().ok().filter(|t| (1..=999).contains(t));
        let mut channel = if source == "I" { "ifood" } else { channel_of(get("channel")).unwrap_or("salao") };
        if channel == "salao" && table.is_none() {
            channel = "balcao"; // no table: counter sale
        }
        let unit = parse_num(get("price")).map(|v| (v * 100.0).round() as i64).or_else(|| parse_num(get("total")).map(|v| (v * 100.0 / qty).round() as i64));
        rows.push(Row {
            ext,
            ts,
            table,
            channel,
            item_name: name,
            qty,
            unit: unit.unwrap_or(-1),
            discount: parse_num(get("discount")).map(|v| (v.abs() * 100.0).round() as i64).unwrap_or(0),
            cancelled: cols.contains_key("cancelled") && truthy(get("cancelled")),
            item_key,
        });
    }
    if rows.is_empty() {
        return Err(crate::bad("nenhuma linha válida no arquivo (confira as colunas de data, comanda e item)"));
    }

    // idempotency: the same file as the last import of this source changes nothing
    let hash = {
        let mut h = Sha256::new();
        h.update(source.as_bytes());
        h.update(body);
        h.finalize().iter().take(16).map(|b| format!("{b:02x}")).collect::<String>()
    };
    #[derive(Deserialize)]
    struct Last {
        id: i64,
        file_hash: String,
        status: String,
    }
    if let Some(last) = db::first::<Last>(q!(db, "SELECT id, file_hash, status FROM import_batches WHERE restaurant_id = ?1 AND source = ?2 ORDER BY created_at DESC, id DESC LIMIT 1", rid, source)).await? {
        if last.file_hash == hash && last.status == "ok" && map.is_none() {
            #[derive(Deserialize)]
            struct B {
                rows_ok: i64,
                rows_skipped: i64,
                rows_unmapped: i64,
                revenue_cents: i64,
                period_from: Option<i64>,
                period_to: Option<i64>,
            }
            let b: Option<B> = db::first(q!(db, "SELECT rows_ok, rows_skipped, rows_unmapped, revenue_cents, period_from, period_to FROM import_batches WHERE id = ?1", last.id)).await?;
            let b = b.ok_or_else(|| crate::bad("lote"))?;
            return Ok(Import::Done(ImportResult {
                ok: true,
                duplicate: true,
                batch: last.id,
                lines: b.rows_ok as usize,
                skipped: b.rows_skipped as usize,
                unmatched: b.rows_unmapped as usize,
                revenue_cents: b.revenue_cents,
                from: b.period_from.map(ymd).unwrap_or_default(),
                to: b.period_to.map(ymd).unwrap_or_default(),
                ..Default::default()
            }));
        }
    }

    // a check's day and meal come from its first line (a comanda number repeats on other days)
    let mut first_ts: HashMap<(String, i64), i64> = HashMap::new();
    for r in &rows {
        first_ts.entry((r.ext.clone(), local_day(r.ts))).or_insert(r.ts);
    }
    let now = crate::now_ms();
    #[derive(Deserialize)]
    struct Id {
        id: i64,
    }
    let batch_id = db::first::<Id>(q!(db, "INSERT INTO import_batches(restaurant_id, source, file_name, file_hash, created_at, status) VALUES(?1, ?2, ?3, ?4, ?5, 'importando') RETURNING id",
        rid, source, file_name.chars().take(120).collect::<String>(), hash.as_str(), now)).await?.ok_or_else(|| crate::bad("lote"))?.id;

    let mut by_day: BTreeMap<i64, Vec<D1PreparedStatement>> = BTreeMap::new();
    let mut occurrences: HashMap<String, i64> = HashMap::new();
    let (mut checks, mut unmatched, mut revenue) = (BTreeSet::new(), BTreeSet::new(), 0i64);
    let mut n_unmatched = 0usize;
    let mut new_items: BTreeMap<String, String> = BTreeMap::new();
    let n_lines = rows.len();
    for r in rows {
        let ts = first_ts[&(r.ext.clone(), local_day(r.ts))];
        let (day, meal) = (local_day(ts), if local_hour(ts) < 16 { 0 } else { 1 });
        let check_key = match (r.channel, r.table) {
            ("salao", Some(t)) => format!("{t}-{day}-{meal}"),
            (ch, _) => format!("{ch}:{day}:{}", r.ext),
        };
        let dish: Option<i64> = match known.get(&r.item_key) {
            Some(d) => *d,
            None => by_name.get(&norm(&r.item_name)).map(|h| h.0),
        };
        if dish.is_none() {
            n_unmatched += 1;
            unmatched.insert(r.item_key.clone());
            if !known.contains_key(&r.item_key) {
                new_items.entry(r.item_key.clone()).or_insert(r.item_name.clone());
            }
        }
        let unit = if r.unit >= 0 { r.unit } else { dish.and_then(|d| price_of.get(&d).copied()).unwrap_or(0) };
        let total = (r.qty * unit as f64).round() as i64 - r.discount;
        let base = format!("{rid}|{source}|{day}|{}|{}|{}|{unit}", r.ext, r.item_key, r.qty);
        let n = occurrences.entry(base.clone()).or_insert(0);
        *n += 1;
        let key = format!("{}:{}", source.to_lowercase(), Sha256::digest(format!("{base}|{n}").as_bytes()).iter().take(12).map(|b| format!("{b:02x}")).collect::<String>());
        if !r.cancelled {
            revenue += total;
            checks.insert(check_key.clone());
        }
        by_day.entry(day).or_default().push(q!(db,
            "INSERT OR REPLACE INTO sale_lines(line_key, restaurant_id, batch_id, source, channel, check_key, table_no, local_day, meal, ts,
                    item_key, item_name, dish_id, qty, unit_price_cents, discount_cents, total_cents, cancelled)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
            key, rid, batch_id, source, r.channel, check_key, r.table, day, meal as i64, ts,
            r.item_key, r.item_name, dish, r.qty, unit, r.discount, total, r.cancelled)?);
    }
    let (from, to) = (*by_day.keys().next().unwrap(), *by_day.keys().last().unwrap());

    // Each day goes in ONE batch with its delete (a file replaces this source's lines for the
    // days it covers), so a failure can never leave a day or a check half-replaced.
    let mut pending: Vec<D1PreparedStatement> = Vec::new();
    for (day, ins) in by_day.iter_mut() {
        if !pending.is_empty() && pending.len() + ins.len() > 400 {
            db::batch(db, std::mem::take(&mut pending)).await?;
        }
        pending.push(q!(db, "DELETE FROM sale_lines WHERE restaurant_id = ?1 AND source = ?2 AND local_day = ?3", rid, source, *day)?);
        pending.append(ins);
        pending.push(dirty_stmt(db, rid, *day)?);
    }
    for (k, name) in &new_items {
        pending.push(q!(db, "INSERT OR IGNORE INTO pos_item_map(restaurant_id, source, item_key, item_name, dish_id, ignored, seen_at) VALUES(?1, ?2, ?3, ?4, NULL, 0, ?5)", rid, source, k.as_str(), name.as_str(), now)?);
    }
    if let Some(mm) = &map {
        let names: BTreeMap<&str, &str> = mm.iter().filter(|(f, h)| FIELDS.iter().any(|x| x.0 == f.as_str()) && find(h).is_some()).map(|(f, h)| (f.as_str(), h.as_str())).collect();
        pending.push(q!(db, "INSERT OR REPLACE INTO import_mappings(restaurant_id, source, map, updated_at) VALUES(?1, ?2, ?3, ?4)", rid, source, serde_json::to_string(&names).unwrap_or_default(), now)?);
    }
    pending.push(q!(db, "UPDATE import_batches SET status = 'ok', period_from = ?2, period_to = ?3, rows_ok = ?4, rows_skipped = ?5, rows_unmapped = ?6, revenue_cents = ?7 WHERE id = ?1",
        batch_id, from, to, n_lines as i64, skipped as i64, n_unmatched as i64, revenue)?);
    pending.push(q!(db, "UPDATE restaurants SET data_version = data_version + 1 WHERE id = ?1", rid)?);
    db::batch(db, pending).await?;
    refresh(db, rid).await?;
    Ok(Import::Done(ImportResult {
        ok: true,
        duplicate: false,
        batch: batch_id,
        checks: checks.len(),
        lines: n_lines,
        unmatched: n_unmatched,
        skipped,
        days: by_day.len(),
        from: ymd(from),
        to: ymd(to),
        revenue_cents: revenue,
    }))
}

/// Owner's answer for one unmapped POS item: a dish (past lines are updated and their days
/// recomputed) or "not a dish" (couvert, service charge, packaging: leaves the queue).
pub async fn map_item(db: &D1Database, rid: i64, source: &str, key: &str, dish: Option<i64>) -> Result<()> {
    let mut st = vec![q!(db, "UPDATE pos_item_map SET dish_id = ?4, ignored = ?5 WHERE restaurant_id = ?1 AND source = ?2 AND item_key = ?3", rid, source, key, dish, dish.is_none())?];
    if let Some(d) = dish {
        st.push(q!(db, "INSERT OR IGNORE INTO ledger_dirty SELECT DISTINCT ?1, local_day FROM sale_lines WHERE restaurant_id = ?1 AND source = ?2 AND item_key = ?3 AND dish_id IS NULL", rid, source, key)?);
        st.push(q!(db, "UPDATE sale_lines SET dish_id = ?4 WHERE restaurant_id = ?1 AND source = ?2 AND item_key = ?3 AND dish_id IS NULL", rid, source, key, d)?);
        st.push(q!(db, "UPDATE restaurants SET data_version = data_version + 1 WHERE id = ?1", rid)?);
    }
    db::batch(db, st).await?;
    refresh(db, rid).await?;
    Ok(())
}

/// The till's close for a day (None clears it).
pub async fn set_day_close(db: &D1Database, rid: i64, day: i64, cents: Option<i64>) -> Result<()> {
    match cents {
        Some(c) => db::run(q!(db, "INSERT OR REPLACE INTO day_close(restaurant_id, local_day, till_total_cents, updated_at) VALUES(?1, ?2, ?3, ?4)", rid, day, c, crate::now_ms())).await?,
        None => db::run(q!(db, "DELETE FROM day_close WHERE restaurant_id = ?1 AND local_day = ?2", rid, day)).await?,
    };
    Ok(())
}

// ---------- Vendas page data ----------

#[derive(Default, Clone)]
pub struct DayRow {
    pub day: i64,
    pub revenue: i64,
    /// Revenue the till never sees (iFood portal orders are paid in the app).
    pub outside: i64,
    pub checks: i64,
    pub by_channel: BTreeMap<String, i64>,
    pub till: Option<i64>,
}

pub struct QueueItem {
    pub source: String,
    pub key: String,
    pub name: String,
    pub qty: f64,
    pub revenue: i64,
}

#[derive(Deserialize)]
pub struct Batch {
    pub source: String,
    pub file_name: String,
    pub period_from: Option<i64>,
    pub period_to: Option<i64>,
    pub rows_ok: i64,
    pub rows_skipped: i64,
    pub rows_unmapped: i64,
    pub revenue_cents: i64,
    pub created_at: i64,
    pub status: String,
}

pub struct Sales {
    pub from: i64,
    pub to: i64,
    pub days: Vec<DayRow>,
    pub queue: Vec<QueueItem>,
    pub batches: Vec<Batch>,
}

pub async fn sales(db: &D1Database, rid: i64, from: i64, to: i64) -> Result<Sales> {
    refresh(db, rid).await?;
    let res = db::batch(db, vec![
        q!(db, "SELECT local_day, channel, SUM(revenue_cents) AS rev, SUM(outside_till_cents) AS outside, SUM(checks) AS checks
                FROM r_day WHERE restaurant_id = ?1 AND local_day BETWEEN ?2 AND ?3 GROUP BY local_day, channel", rid, from, to)?,
        q!(db, "SELECT local_day, till_total_cents FROM day_close WHERE restaurant_id = ?1 AND local_day BETWEEN ?2 AND ?3", rid, from, to)?,
        q!(db, "SELECT source, item_key, item_name FROM pos_item_map WHERE restaurant_id = ?1 AND dish_id IS NULL AND ignored = 0", rid)?,
        q!(db, "SELECT source, item_key, SUM(qty) AS qty, SUM(revenue_cents) AS rev FROM r_item_day
                WHERE restaurant_id = ?1 AND local_day BETWEEN ?2 AND ?3 AND dish_id IS NULL GROUP BY source, item_key", rid, from, to)?,
        q!(db, "SELECT source, file_name, period_from, period_to, rows_ok, rows_skipped, rows_unmapped, revenue_cents, created_at, status
                FROM import_batches WHERE restaurant_id = ?1 ORDER BY created_at DESC LIMIT 10", rid)?,
    ]).await?;
    #[derive(Deserialize)]
    struct DR {
        local_day: i64,
        channel: String,
        rev: f64,
        outside: f64,
        checks: f64,
    }
    #[derive(Deserialize)]
    struct DC {
        local_day: i64,
        till_total_cents: i64,
    }
    #[derive(Deserialize)]
    struct Q {
        source: String,
        item_key: String,
        item_name: String,
    }
    #[derive(Deserialize)]
    struct U {
        source: String,
        item_key: String,
        qty: f64,
        rev: f64,
    }
    let mut days: BTreeMap<i64, DayRow> = BTreeMap::new();
    for r in res[0].results::<DR>()? {
        let d = days.entry(r.local_day).or_insert_with(|| DayRow { day: r.local_day, ..Default::default() });
        d.revenue += r.rev as i64;
        d.outside += r.outside as i64;
        d.checks += r.checks as i64;
        *d.by_channel.entry(r.channel).or_default() += r.rev as i64;
    }
    for c in res[1].results::<DC>()? {
        days.entry(c.local_day).or_insert_with(|| DayRow { day: c.local_day, ..Default::default() }).till = Some(c.till_total_cents);
    }
    let sold: HashMap<(String, String), (f64, i64)> = res[3].results::<U>()?.into_iter().map(|u| ((u.source, u.item_key), (u.qty, u.rev as i64))).collect();
    let mut queue: Vec<QueueItem> = res[2]
        .results::<Q>()?
        .into_iter()
        .map(|q| {
            let (qty, revenue) = sold.get(&(q.source.clone(), q.item_key.clone())).copied().unwrap_or((0.0, 0));
            QueueItem { source: q.source, key: q.item_key, name: q.item_name, qty, revenue }
        })
        .collect();
    queue.sort_by(|a, b| b.revenue.cmp(&a.revenue).then(a.name.cmp(&b.name)));
    Ok(Sales { from, to, days: days.into_values().collect(), queue, batches: res[4].results()? })
}
