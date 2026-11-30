-- Tenancy and roles.
--   users.superadmin = 1   may open and change every restaurant and sees the demo list on /
--                          (the founders).
--   user_restaurants       per-restaurant role:
--     owner  dashboard, WhatsApp summary, QR sheets, settings, POS import, reset + staff pages
--     staff  staff tablet page and its APIs (feed, ack, tap, sold-out) only
-- Manage from the terminal: mesaviva-admin user grant|revoke|super ... (see src/bin/admin.rs).
ALTER TABLE users ADD COLUMN superadmin INTEGER NOT NULL DEFAULT 0;

CREATE TABLE IF NOT EXISTS user_restaurants(
  user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  restaurant_id INTEGER NOT NULL REFERENCES restaurants(id) ON DELETE CASCADE,
  role TEXT NOT NULL CHECK(role IN ('owner','staff')),
  PRIMARY KEY(user_id, restaurant_id));
CREATE INDEX IF NOT EXISTS user_restaurants_r ON user_restaurants(restaurant_id);

-- Backfill: every account that exists today (any account, e.g. a test user)
-- becomes superadmin, so nobody is locked out by this release. Accounts created afterwards
-- start with no access until granted. Review with `mesaviva-admin user list` and demote
-- shared logins (a staff tablet, say) with `user super <name> off` + `user grant`.
UPDATE users SET superadmin=1;

-- Login lockout: "has this IP signed in as this user in the last 30 days?" (worker/src/auth.rs).
CREATE INDEX IF NOT EXISTS login_events_user_ip ON login_events(username, ip, ts);
