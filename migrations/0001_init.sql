-- Mesa Viva on Cloudflare D1 (SQLite). Applied with: npx wrangler d1 migrations apply mesaviva --remote
CREATE TABLE IF NOT EXISTS restaurants(
  id INTEGER PRIMARY KEY, slug TEXT UNIQUE NOT NULL, name TEXT NOT NULL,
  tagline TEXT NOT NULL DEFAULT '', mode_a INTEGER NOT NULL DEFAULT 1,
  mode_b INTEGER NOT NULL DEFAULT 1, mode_c INTEGER NOT NULL DEFAULT 1,
  ar_schedule TEXT NOT NULL DEFAULT 'switchback',
  data_version INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS dishes(
  id INTEGER PRIMARY KEY, restaurant_id INTEGER NOT NULL REFERENCES restaurants(id),
  slug TEXT NOT NULL, name TEXT NOT NULL, category TEXT NOT NULL, description TEXT NOT NULL,
  portion TEXT NOT NULL DEFAULT '', price_cents INTEGER NOT NULL, margin_pct INTEGER NOT NULL DEFAULT 65,
  model TEXT, size_cm INTEGER, sold_out INTEGER NOT NULL DEFAULT 0, position INTEGER NOT NULL DEFAULT 0,
  photo TEXT,
  UNIQUE(restaurant_id, slug));
CREATE TABLE IF NOT EXISTS sessions(
  id TEXT PRIMARY KEY, restaurant_id INTEGER NOT NULL, table_no INTEGER NOT NULL,
  started_at INTEGER NOT NULL, arm INTEGER NOT NULL, tier TEXT NOT NULL DEFAULT 'desconhecido', load_ms INTEGER);
CREATE INDEX IF NOT EXISTS sessions_r ON sessions(restaurant_id, started_at);
CREATE TABLE IF NOT EXISTS events(
  id TEXT PRIMARY KEY, session_id TEXT NOT NULL, ts INTEGER NOT NULL, ts_server INTEGER NOT NULL,
  kind TEXT NOT NULL, dish_id INTEGER, value REAL);
CREATE INDEX IF NOT EXISTS events_s ON events(session_id);
CREATE TABLE IF NOT EXISTS orders(
  id TEXT PRIMARY KEY, restaurant_id INTEGER NOT NULL, session_id TEXT, table_no INTEGER NOT NULL,
  source TEXT NOT NULL, ts INTEGER NOT NULL, status TEXT NOT NULL DEFAULT 'novo');
CREATE INDEX IF NOT EXISTS orders_r ON orders(restaurant_id, ts);
CREATE TABLE IF NOT EXISTS order_lines(
  order_id TEXT NOT NULL REFERENCES orders(id) ON DELETE CASCADE, dish_id INTEGER,
  item_name TEXT NOT NULL, qty INTEGER NOT NULL, price_cents INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS lines_o ON order_lines(order_id);
CREATE TABLE IF NOT EXISTS calls(
  id TEXT PRIMARY KEY, restaurant_id INTEGER NOT NULL, table_no INTEGER NOT NULL,
  ts INTEGER NOT NULL, done INTEGER NOT NULL DEFAULT 0);
-- accounts (passwords are set from the terminal only: tools/admin, never over the web)
CREATE TABLE IF NOT EXISTS users(
  id INTEGER PRIMARY KEY, username TEXT UNIQUE NOT NULL, pass_hash TEXT NOT NULL,
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS auth_sessions(
  token_hash TEXT PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  created_at INTEGER NOT NULL, last_seen INTEGER NOT NULL, expires_at INTEGER NOT NULL, ip TEXT, ua TEXT);
CREATE TABLE IF NOT EXISTS login_events(ts INTEGER NOT NULL, username TEXT NOT NULL, ip TEXT, ok INTEGER NOT NULL);
-- brute-force windows (per IP and per username), shared by every Worker instance
CREATE TABLE IF NOT EXISTS login_throttle(key TEXT PRIMARY KEY, n INTEGER NOT NULL, since INTEGER NOT NULL);
