-- Type D 4.1: the sold-everything ledger (Mesa Viva works BESIDE the till) and the daily
-- rollups the owner screens read. See docs/superpowers/specs/2026-11-27-type-d-design.md §4.1
-- and worker/src/ledger.rs.
--
-- Raw:     sale_lines (every item sold: POS/till CSV = B, iFood portal report = I,
--          waiter tablet = C, diner phone = A). One natural key per line, so re-importing is idempotent.
-- Rollups: r_item_day, r_check, r_day, r_dish_views_day, r_sessions_day. Dashboards read only these.
--          They are recomputed per (restaurant, day) listed in ledger_dirty, never with += deltas.

CREATE TABLE IF NOT EXISTS import_batches(
  id INTEGER PRIMARY KEY, restaurant_id INTEGER NOT NULL, source TEXT NOT NULL,
  file_name TEXT NOT NULL DEFAULT '', file_hash TEXT NOT NULL DEFAULT '',
  period_from INTEGER, period_to INTEGER,                 -- local days covered by the file
  rows_ok INTEGER NOT NULL DEFAULT 0, rows_skipped INTEGER NOT NULL DEFAULT 0,
  rows_unmapped INTEGER NOT NULL DEFAULT 0, revenue_cents INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL, status TEXT NOT NULL DEFAULT 'ok');   -- importando | ok | erro
CREATE INDEX IF NOT EXISTS import_batches_r ON import_batches(restaurant_id, created_at);

-- One row per item sold. check_key: dine-in = '<table>-<day>-<meal>' (today's check identity);
-- iFood/balcão = '<channel>:<day>:<external check id>' (never merges with dine-in).
-- Within a check the most authoritative source wins: B/I (till, portal) > C (waiter) > A (phone).
CREATE TABLE IF NOT EXISTS sale_lines(
  line_key TEXT PRIMARY KEY, restaurant_id INTEGER NOT NULL, batch_id INTEGER,
  source TEXT NOT NULL, channel TEXT NOT NULL DEFAULT 'salao', check_key TEXT NOT NULL,
  table_no INTEGER, local_day INTEGER NOT NULL, meal INTEGER NOT NULL,   -- meal: 0 lunch (<16h), 1 dinner
  ts INTEGER NOT NULL, item_key TEXT NOT NULL, item_name TEXT NOT NULL, dish_id INTEGER,
  qty REAL NOT NULL, unit_price_cents INTEGER NOT NULL, discount_cents INTEGER NOT NULL DEFAULT 0,
  total_cents INTEGER NOT NULL,                            -- round(qty * unit price) - discount
  cancelled INTEGER NOT NULL DEFAULT 0) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS sale_lines_day ON sale_lines(restaurant_id, local_day, source);
CREATE INDEX IF NOT EXISTS sale_lines_unmapped ON sale_lines(restaurant_id, source, item_key) WHERE dish_id IS NULL;

-- POS item name/code -> dish. dish_id NULL and ignored = 0: waiting in the owner's "Associar" queue.
CREATE TABLE IF NOT EXISTS pos_item_map(
  restaurant_id INTEGER NOT NULL, source TEXT NOT NULL, item_key TEXT NOT NULL, item_name TEXT NOT NULL,
  dish_id INTEGER, ignored INTEGER NOT NULL DEFAULT 0, seen_at INTEGER NOT NULL,
  PRIMARY KEY(restaurant_id, source, item_key)) WITHOUT ROWID;

-- The column mapping last used for a source's export file (field -> normalised header).
CREATE TABLE IF NOT EXISTS import_mappings(
  restaurant_id INTEGER NOT NULL, source TEXT NOT NULL, map TEXT NOT NULL, updated_at INTEGER NOT NULL,
  PRIMARY KEY(restaurant_id, source)) WITHOUT ROWID;

-- The till's daily close (fechamento de caixa), typed by the owner.
CREATE TABLE IF NOT EXISTS day_close(
  restaurant_id INTEGER NOT NULL, local_day INTEGER NOT NULL, till_total_cents INTEGER NOT NULL,
  updated_at INTEGER NOT NULL, PRIMARY KEY(restaurant_id, local_day)) WITHOUT ROWID;

-- Rollups.
CREATE TABLE IF NOT EXISTS r_item_day(
  restaurant_id INTEGER NOT NULL, local_day INTEGER NOT NULL, meal INTEGER NOT NULL, channel TEXT NOT NULL,
  source TEXT NOT NULL, dish_id INTEGER, item_key TEXT NOT NULL, item_name TEXT NOT NULL,   -- item_*: unmapped only
  qty REAL NOT NULL, revenue_cents INTEGER NOT NULL, discount_cents INTEGER NOT NULL, lines INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS r_item_day_r ON r_item_day(restaurant_id, local_day);
-- One row per check (the design's check_totals): ticket, dessert attach and AR arm for the switchback CI.
CREATE TABLE IF NOT EXISTS r_check(
  restaurant_id INTEGER NOT NULL, local_day INTEGER NOT NULL, check_key TEXT NOT NULL, meal INTEGER NOT NULL,
  channel TEXT NOT NULL, table_no INTEGER, source TEXT NOT NULL, total_cents INTEGER NOT NULL,
  discount_cents INTEGER NOT NULL, items REAL NOT NULL, dessert INTEGER NOT NULL, arm INTEGER,  -- arm NULL: nobody scanned
  PRIMARY KEY(restaurant_id, local_day, check_key)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS r_day(
  restaurant_id INTEGER NOT NULL, local_day INTEGER NOT NULL, meal INTEGER NOT NULL, channel TEXT NOT NULL,
  revenue_cents INTEGER NOT NULL, outside_till_cents INTEGER NOT NULL,   -- outside: iFood portal (paid in the app)
  discount_cents INTEGER NOT NULL, cancelled_cents INTEGER NOT NULL, checks INTEGER NOT NULL, items REAL NOT NULL,
  PRIMARY KEY(restaurant_id, local_day, meal, channel)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS r_dish_views_day(
  restaurant_id INTEGER NOT NULL, local_day INTEGER NOT NULL, dish_id INTEGER NOT NULL, arm INTEGER NOT NULL,
  views INTEGER NOT NULL, v3d INTEGER NOT NULL, ar INTEGER NOT NULL, dwell_sum REAL NOT NULL,
  dwell_n INTEGER NOT NULL, converted INTEGER NOT NULL,
  PRIMARY KEY(restaurant_id, local_day, dish_id, arm)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS r_sessions_day(
  restaurant_id INTEGER NOT NULL, local_day INTEGER NOT NULL, tier TEXT NOT NULL, n INTEGER NOT NULL,
  load_sum REAL NOT NULL, load_n INTEGER NOT NULL,
  PRIMARY KEY(restaurant_id, local_day, tier)) WITHOUT ROWID;

-- r_check finds the AR arm of a check's table and meal in a couple of rows.
CREATE INDEX IF NOT EXISTS sessions_t ON sessions(restaurant_id, table_no, started_at);

-- (restaurant, day) pairs whose rollups must be recomputed before the next read.
CREATE TABLE IF NOT EXISTS ledger_dirty(
  restaurant_id INTEGER NOT NULL, local_day INTEGER NOT NULL,
  PRIMARY KEY(restaurant_id, local_day)) WITHOUT ROWID;

-- BEGIN BACKFILL (also run by tests/load-fixture.sh after loading demo activity)
-- Orders captured so far (A phone, C waiter, and mode B imports of the old importer) become ledger
-- lines; every day with sales, menu sessions or rollups is marked dirty, and the first read of
-- the dashboard or the Vendas page recomputes those days (worker/src/ledger.rs, refresh).
DELETE FROM sale_lines WHERE line_key LIKE 'o:%';
INSERT INTO sale_lines(line_key, restaurant_id, batch_id, source, channel, check_key, table_no, local_day, meal, ts,
                       item_key, item_name, dish_id, qty, unit_price_cents, discount_cents, total_cents, cancelled)
SELECT 'o:' || ol.order_id || ':' || ol.rowid, o.restaurant_id, NULL, o.source, 'salao',
       o.table_no || '-' || ((o.ts - 10800000) / 86400000) || '-' || (CASE WHEN ((o.ts - 10800000) % 86400000) < 57600000 THEN 0 ELSE 1 END),
       o.table_no, (o.ts - 10800000) / 86400000,
       CASE WHEN ((o.ts - 10800000) % 86400000) < 57600000 THEN 0 ELSE 1 END, o.ts,
       CASE WHEN ol.dish_id IS NULL THEN 'n:' || lower(ol.item_name) ELSE 'd:' || ol.dish_id END,
       ol.item_name, ol.dish_id, ol.qty, ol.price_cents, 0, ol.qty * ol.price_cents, 0
FROM orders o JOIN order_lines ol ON ol.order_id = o.id;
INSERT OR IGNORE INTO pos_item_map(restaurant_id, source, item_key, item_name, dish_id, ignored, seen_at)
SELECT restaurant_id, source, item_key, MIN(item_name), NULL, 0, MAX(ts) FROM sale_lines WHERE dish_id IS NULL GROUP BY 1, 2, 3;
INSERT OR IGNORE INTO ledger_dirty SELECT DISTINCT restaurant_id, local_day FROM sale_lines;
INSERT OR IGNORE INTO ledger_dirty SELECT DISTINCT restaurant_id, (started_at - 10800000) / 86400000 FROM sessions;
INSERT OR IGNORE INTO ledger_dirty SELECT DISTINCT restaurant_id, local_day FROM r_check;
INSERT OR IGNORE INTO ledger_dirty SELECT DISTINCT restaurant_id, local_day FROM r_item_day;
INSERT OR IGNORE INTO ledger_dirty SELECT DISTINCT restaurant_id, local_day FROM r_day;
INSERT OR IGNORE INTO ledger_dirty SELECT DISTINCT restaurant_id, local_day FROM r_dish_views_day;
INSERT OR IGNORE INTO ledger_dirty SELECT DISTINCT restaurant_id, local_day FROM r_sessions_day;
-- END BACKFILL
