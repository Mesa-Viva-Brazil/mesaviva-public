//! Mesa Viva accounts, from the terminal, against the Cloudflare D1 database (through wrangler).
//! Passwords are typed hidden, hashed here (PBKDF2-HMAC-SHA256, 100 000 iterations, the same
//! format the Worker verifies with WebCrypto) and only the hash is sent to Cloudflare.
//!
//!   mesaviva-admin user set <name>                     create a user or change the password
//!   mesaviva-admin user list | log | delete <name> | logout-all
//!   mesaviva-admin user grant <name> <slug> owner|staff   access to one restaurant
//!   mesaviva-admin user revoke <name> <slug>
//!   mesaviva-admin user super <name> on|off            everything, every restaurant
//!   mesaviva-admin restaurant logo <slug> <file.svg>   QR mark (cleaned: shapes only, no scripts)
//!   add --local to work on the `wrangler dev` database instead of the live one.
//!   A second deploy (e.g. `mesaviva-v2`) is picked with MV_WRANGLER_CONFIG=wrangler.v2.toml:
//!   its `database_name` is used and the config is passed to wrangler (default: `mesaviva`).
//!
//! Roles: owner = dashboard, QR, settings, POS import, reset + the staff tablet;
//! staff = the staff tablet only. New users have no access until granted.

use serde_json::Value;
use std::{io::Write, process::Command};

const ITER: u32 = 100_000;
const DEFAULT_DB: &str = "mesaviva";

/// `database_name` from a wrangler config (first `[[d1_databases]]` entry).
fn db_name_in(config: &str) -> Option<String> {
    config.lines().map(str::trim).find_map(|l| {
        let v = l.strip_prefix("database_name")?.trim_start().strip_prefix('=')?.trim();
        let v = v.split('#').next()?.trim().trim_matches('"');
        (!v.is_empty()).then(|| v.to_string())
    })
}

/// `d1 execute <db> [--config <file>]` for wrangler. With MV_WRANGLER_CONFIG set, the database
/// named in that file is used, so a second deploy never writes to the first one's database.
fn d1_target() -> Result<Vec<String>, String> {
    match std::env::var("MV_WRANGLER_CONFIG").ok().filter(|s| !s.is_empty()) {
        None => Ok(vec![DEFAULT_DB.into()]),
        Some(cfg) => {
            let path = project_root().join(&cfg);
            let text = std::fs::read_to_string(&path).map_err(|e| format!("MV_WRANGLER_CONFIG {}: {e}", path.display()))?;
            let db = db_name_in(&text).ok_or_else(|| format!("no database_name in {}", path.display()))?;
            Ok(vec![db, "--config".into(), cfg])
        }
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn valid_username(u: &str) -> bool {
    (2..=32).contains(&u.len()) && u.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
}

/// Minimum policy (NIST 800-63B style): length over complexity, block the obvious.
fn password_problem(user: &str, pw: &str) -> Option<&'static str> {
    let lower = pw.to_lowercase();
    const COMMON: &[&str] = &["password", "senha", "123456", "qwerty", "mesaviva", "letmein", "admin"];
    let n = pw.chars().count();
    if n < 12 {
        return Some("use at least 12 characters (a short sentence works well)");
    }
    if n > 128 {
        return Some("use at most 128 characters");
    }
    if lower.contains(user) {
        return Some("don't include the username");
    }
    if COMMON.iter().any(|c| lower.contains(c)) {
        return Some("avoid common words like password/senha/123456/mesaviva");
    }
    if pw.chars().collect::<std::collections::HashSet<_>>().len() < 6 {
        return Some("too repetitive");
    }
    None
}

fn hash_password(pw: &str) -> String {
    let mut salt = [0u8; 16];
    getrandom::getrandom(&mut salt).expect("random");
    let mut out = [0u8; 32];
    pbkdf2::pbkdf2_hmac::<sha2::Sha256>(pw.as_bytes(), &salt, ITER, &mut out);
    format!("pbkdf2-sha256${ITER}${}${}", hex(&salt), hex(&out))
}

fn sql_str(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// Read-only SQL (no secrets) through wrangler; returns rows.
fn d1_read(sql: &str, local: bool) -> Result<Vec<Value>, String> {
    let out = Command::new("npx")
        .args(["-y", "wrangler@4", "d1", "execute"])
        .args(d1_target()?)
        .args([if local { "--local" } else { "--remote" }, "--json", "--yes", "--command", sql])
        .current_dir(project_root())
        .output()
        .map_err(|e| format!("could not run npx wrangler: {e}"))?;
    if !out.status.success() {
        return Err(format!("wrangler failed:\n{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)));
    }
    let v: Value = serde_json::from_slice(&out.stdout).map_err(|e| format!("unexpected wrangler output ({e})"))?;
    Ok(v.as_array().cloned().unwrap_or_default())
}

/// Write SQL through wrangler. Statements (they may contain a password hash) go in a private
/// temp file, never on the command line.
fn d1(sql: &str, local: bool) -> Result<Vec<Value>, String> {
    let dir = std::env::temp_dir().join(format!("mv-admin-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    let f = dir.join("q.sql");
    std::fs::File::create(&f).and_then(|mut h| h.write_all(sql.as_bytes())).map_err(|e| e.to_string())?;
    let out = Command::new("npx")
        .args(["-y", "wrangler@4", "d1", "execute"])
        .args(d1_target()?)
        .args([if local { "--local" } else { "--remote" }, "--json", "--yes", "--file"])
        .arg(&f)
        .current_dir(project_root())
        .output();
    let _ = std::fs::remove_dir_all(&dir);
    let out = out.map_err(|e| format!("could not run npx wrangler: {e}"))?;
    if !out.status.success() {
        return Err(format!("wrangler failed:\n{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)));
    }
    // Remote file runs print progress lines before the JSON; start at the first '['.
    let txt = String::from_utf8_lossy(&out.stdout);
    let json = txt.find("\n[").map(|i| &txt[i + 1..]).or_else(|| txt.strip_prefix('[').map(|_| &txt[..])).unwrap_or(&txt);
    let v: Value = serde_json::from_str(json).map_err(|e| format!("unexpected wrangler output ({e})"))?;
    Ok(v.as_array().cloned().unwrap_or_default())
}

fn project_root() -> std::path::PathBuf {
    // the checkout you run it from wins (worktrees, CI); else the one holding this binary
    if std::path::Path::new("wrangler.toml").exists() {
        return ".".into();
    }
    let exe = std::env::current_exe().unwrap_or_default();
    // bin/mesaviva-admin -> project root; fall back to the current directory.
    exe.parent().and_then(|p| p.parent()).filter(|p| p.join("wrangler.toml").exists()).map(|p| p.to_path_buf()).unwrap_or_else(|| ".".into())
}

fn rows(res: &[Value]) -> Vec<Value> {
    res.last().and_then(|r| r["results"].as_array().cloned()).unwrap_or_default()
}

const USAGE: &str = "usage: mesaviva-admin user set <name> | list | log | delete <name> | logout-all
       mesaviva-admin user grant <name> <slug> owner|staff | revoke <name> <slug> | super <name> on|off
       mesaviva-admin restaurant logo <slug> <file.svg>
       (add --local for the wrangler dev database)";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).filter(|a| a != "--local" && a != "--stdin").collect();
    let local = std::env::args().any(|a| a == "--local");
    let stdin = std::env::args().any(|a| a == "--stdin");
    let a = |i: usize| args.get(i).map(|s| s.as_str());
    if a(0) == Some("restaurant") {
        let code = match (a(1), a(2), a(3)) {
            (Some("logo"), Some(slug), Some(file)) => logo(slug, file, local),
            _ => {
                eprintln!("{USAGE}");
                std::process::exit(2);
            }
        };
        if let Err(e) = code {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    if a(0) != Some("user") {
        eprintln!("{USAGE}");
        std::process::exit(2);
    }
    let code = match (args.get(1).map(|s| s.as_str()), args.get(2)) {
        (Some("set"), Some(user)) => set(&user.to_lowercase(), local, stdin),
        (Some("grant"), Some(user)) => match (a(3), a(4)) {
            (Some(slug), Some(role @ ("owner" | "staff"))) => grant(&user.to_lowercase(), slug, role, local),
            _ => Err(format!("usage: mesaviva-admin user grant <name> <slug> owner|staff")),
        },
        (Some("revoke"), Some(user)) => match a(3) {
            Some(slug) => user_and_restaurant(&user.to_lowercase(), slug, local).and_then(|(u, r)| {
                d1(&format!("DELETE FROM user_restaurants WHERE user_id={u} AND restaurant_id={r};"), local).map(|_| println!("'{user}' has no access to {slug} now."))
            }),
            None => Err("usage: mesaviva-admin user revoke <name> <slug>".into()),
        },
        (Some("super"), Some(user)) => match a(3) {
            Some(v @ ("on" | "off")) => {
                let u = user.to_lowercase();
                user_id(&u, local).and_then(|id| {
                    d1(&format!("UPDATE users SET superadmin={} WHERE id={id};", (v == "on") as i32), local)
                        .map(|_| println!("'{u}' {}", if v == "on" { "is superadmin: every restaurant, every page." } else { "is no longer superadmin (keeps any restaurant grants)." }))
                })
            }
            _ => Err("usage: mesaviva-admin user super <name> on|off".into()),
        },
        (Some("list"), _) => d1_read(
            &format!(
                "SELECT u.username, u.superadmin, datetime(u.updated_at/1000,'unixepoch') AS changed,
                 (SELECT COUNT(*) FROM auth_sessions s WHERE s.user_id=u.id AND s.expires_at>{}) AS sessions,
                 (SELECT datetime(MAX(ts)/1000,'unixepoch') FROM login_events e WHERE e.username=u.username AND ok=1) AS last_login,
                 (SELECT group_concat(r.slug || ':' || ur.role, ' ') FROM user_restaurants ur JOIN restaurants r ON r.id=ur.restaurant_id WHERE ur.user_id=u.id) AS roles
                 FROM users u ORDER BY u.username;",
                now_ms()
            ),
            local,
        )
        .map(|r| {
            println!("{:<12} {:<20} {:>8}  {:<20} {}", "user", "password set (UTC)", "sessions", "last login (UTC)", "access");
            for x in rows(&r) {
                let access = if x["superadmin"] == 1 { "SUPERADMIN (all)".to_string() } else { x["roles"].as_str().unwrap_or("none").to_string() };
                println!(
                    "{:<12} {:<20} {:>8}  {:<20} {}",
                    x["username"].as_str().unwrap_or(""),
                    x["changed"].as_str().unwrap_or(""),
                    x["sessions"].to_string(),
                    x["last_login"].as_str().unwrap_or("never"),
                    access
                );
            }
        }),
        (Some("log"), _) => d1_read("SELECT datetime(ts/1000,'unixepoch') AS at, username, ip, ok FROM login_events ORDER BY ts DESC LIMIT 30;", local).map(|r| {
            for x in rows(&r) {
                println!("{}  {:<10} {:<40} {}", x["at"].as_str().unwrap_or(""), x["username"].as_str().unwrap_or(""), x["ip"].as_str().unwrap_or(""), if x["ok"] == 1 { "ok" } else { "FAILED" });
            }
        }),
        (Some("delete"), Some(user)) => d1(&format!("DELETE FROM users WHERE username={};", sql_str(&user.to_lowercase())), local).map(|_| println!("Deleted (if it existed).")),
        (Some("logout-all"), _) => d1("DELETE FROM auth_sessions;", local).map(|_| println!("Signed out every session.")),
        _ => {
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    };
    if let Err(e) = code {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn user_id(user: &str, local: bool) -> Result<i64, String> {
    let r = d1_read(&format!("SELECT id FROM users WHERE username={};", sql_str(user)), local)?;
    rows(&r).first().and_then(|x| x["id"].as_i64()).ok_or_else(|| format!("No user '{user}' (create it with: mesaviva-admin user set {user})"))
}

fn user_and_restaurant(user: &str, slug: &str, local: bool) -> Result<(i64, i64), String> {
    let u = user_id(user, local)?;
    let r = d1_read(&format!("SELECT id FROM restaurants WHERE slug={};", sql_str(slug)), local)?;
    let r = rows(&r).first().and_then(|x| x["id"].as_i64()).ok_or_else(|| format!("No restaurant '{slug}'"))?;
    Ok((u, r))
}

fn grant(user: &str, slug: &str, role: &str, local: bool) -> Result<(), String> {
    let (u, r) = user_and_restaurant(user, slug, local)?;
    d1(
        &format!(
            "INSERT INTO user_restaurants(user_id,restaurant_id,role) VALUES({u},{r},'{role}')
               ON CONFLICT(user_id,restaurant_id) DO UPDATE SET role=excluded.role;"
        ),
        local,
    )?;
    println!("'{user}' is {role} of {slug}.");
    Ok(())
}

/// Sets the mark in the middle of the restaurant's table QR codes. The file is cleaned to an
/// allow-list (shapes and presentation attributes; no scripts, handlers, styles, links,
/// images or external references) before it is stored; anything unsafe is refused.
fn logo(slug: &str, file: &str, local: bool) -> Result<(), String> {
    let src = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
    let clean = mesaviva_core::sec::sanitize_svg_mark(&src).map_err(|e| format!("Logo refused: {e}."))?;
    let r = d1_read(&format!("SELECT id FROM restaurants WHERE slug={};", sql_str(slug)), local)?;
    let id = rows(&r).first().and_then(|x| x["id"].as_i64()).ok_or_else(|| format!("No restaurant '{slug}'"))?;
    d1(&format!("UPDATE restaurants SET logo_svg={} WHERE id={id};", sql_str(&clean)), local)?;
    println!("Logo saved for {slug} ({} bytes after cleaning). Check it on /admin/{slug}/qr.", clean.len());
    Ok(())
}

fn set(user: &str, local: bool, stdin: bool) -> Result<(), String> {
    if !valid_username(user) {
        return Err("Username must be 2-32 chars: a-z 0-9 . _ -".into());
    }
    let pw = if stdin {
        // automated tests only; people use the hidden prompt
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).map_err(|e| e.to_string())?;
        let p = line.trim_end_matches(['\r', '\n']).to_string();
        if let Some(e) = password_problem(user, &p) {
            return Err(format!("Not accepted: {e}."));
        }
        p
    } else {
        println!("Setting the password for '{user}'{}. Typing is hidden.", if local { " (local test database)" } else { "" });
        println!("Use 12+ characters; a short sentence is easiest to remember.");
        loop {
            let a = rpassword::prompt_password("New password: ").map_err(|_| "Run this in a terminal.".to_string())?;
            if let Some(p) = password_problem(user, &a) {
                eprintln!("Not accepted: {p}. Try again.");
                continue;
            }
            let b = rpassword::prompt_password("Repeat password: ").unwrap_or_default();
            if a != b {
                eprintln!("The two entries differ. Try again.");
                continue;
            }
            break a;
        }
    };
    let (h, now, u) = (hash_password(&pw), now_ms(), sql_str(user));
    println!("Saving to Cloudflare…");
    d1(
        &format!(
            "INSERT INTO users(username,pass_hash,created_at,updated_at) VALUES({u},'{h}',{now},{now})
               ON CONFLICT(username) DO UPDATE SET pass_hash=excluded.pass_hash, updated_at=excluded.updated_at;
             DELETE FROM auth_sessions WHERE user_id=(SELECT id FROM users WHERE username={u});"
        ),
        local,
    )?;
    println!("Password saved for '{user}'. Existing sessions for this user were signed out.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::db_name_in;

    #[test]
    fn reads_database_name_from_wrangler_config() {
        let cfg = "name = \"mesaviva-v2\"\n[[d1_databases]]\nbinding = \"DB\"\ndatabase_name = \"mesaviva-v2\"   # comment\ndatabase_id = \"x\"\n";
        assert_eq!(db_name_in(cfg).as_deref(), Some("mesaviva-v2"));
        assert_eq!(db_name_in("name = \"x\"\n"), None);
    }
}
