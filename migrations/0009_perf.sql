-- Free-plan D1 budget (5M rows read/day): what the staff tablets ask every few seconds must read
-- only what is open right now, never the history.
-- Open waiter calls in arrival order. Without this the planner walked calls_r (restaurant_id, ts)
-- for the ORDER BY and read every call the restaurant ever had (calls are never deleted):
-- 5 002 rows per poll on a copy with 5 000 old calls, 0 with this partial index.
-- Queries must repeat this exact IN list for SQLite to use it (lib.rs: OPEN_CALLS).
CREATE INDEX IF NOT EXISTS calls_open_ts ON calls(restaurant_id, ts) WHERE status IN ('novo','visto','a_caminho');
-- Open phone/waiter orders of the last hours, same idea. orders_status (0006) needs one seek per
-- status in the IN list and D1 counts each one (12 rows read per poll with nothing open, 0 here).
-- Queries must repeat this exact IN list (lib.rs: OPEN_ORDERS).
CREATE INDEX IF NOT EXISTS orders_open_ts ON orders(restaurant_id, ts) WHERE status IN ('novo','confirmado','preparando','pronto','a_caminho');
-- Sold-out dish ids for the staff hub feed (reads only the sold-out rows, not the whole menu).
CREATE INDEX IF NOT EXISTS dishes_soldout ON dishes(restaurant_id) WHERE sold_out=1;
-- The menu in display order without a sort (db::menu: about half the rows read).
CREATE INDEX IF NOT EXISTS dishes_menu ON dishes(restaurant_id, position, id);
