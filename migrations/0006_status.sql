-- Live status for waiter calls and phone orders: the diner follows it on the phone, the waiter
-- and kitchen move it along, the owner watches it live.
-- calls.status:  novo -> visto -> a_caminho -> feito
--                (done stays 1 exactly when status='feito', so older code reading `done` still works)
-- orders.status: novo -> confirmado -> preparando -> pronto -> a_caminho -> entregue
--                (mode B imports keep 'visto'; it is never shown to diners)
-- Each step records when it happened (response times on the live board).
ALTER TABLE calls ADD COLUMN status TEXT NOT NULL DEFAULT 'novo';
ALTER TABLE calls ADD COLUMN seen_at INTEGER;
ALTER TABLE calls ADD COLUMN onway_at INTEGER;
ALTER TABLE calls ADD COLUMN done_at INTEGER;
UPDATE calls SET status='feito' WHERE done=1;
ALTER TABLE orders ADD COLUMN confirmed_at INTEGER;
ALTER TABLE orders ADD COLUMN prep_at INTEGER;
ALTER TABLE orders ADD COLUMN ready_at INTEGER;
ALTER TABLE orders ADD COLUMN onway_at INTEGER;
ALTER TABLE orders ADD COLUMN delivered_at INTEGER;
-- Staff feeds (every 4-5 s) read only open calls/orders through these, never the whole history.
CREATE INDEX IF NOT EXISTS calls_open ON calls(restaurant_id, status, table_no);
CREATE INDEX IF NOT EXISTS orders_status ON orders(restaurant_id, status, ts);
CREATE INDEX IF NOT EXISTS calls_r ON calls(restaurant_id, ts);
-- What happened, newest first, for the owner's live board (one row per change).
CREATE TABLE IF NOT EXISTS status_events(
  id INTEGER PRIMARY KEY, restaurant_id INTEGER NOT NULL, ts INTEGER NOT NULL,
  kind TEXT NOT NULL, ref_id TEXT NOT NULL, table_no INTEGER NOT NULL, status TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS status_events_r ON status_events(restaurant_id, ts);
