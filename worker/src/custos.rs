//! Owner's "Custos" pages (`/admin/<slug>/custos`, Type D 4.2): fichas técnicas (recipe cards) with
//! the cost of one portion (CMV), ingredient prices over time (and a bulk paste of a supplier's
//! price list), stock counts, and the theoretical vs actual use of every ingredient between two
//! counts. Spec: docs/superpowers/specs/2026-11-27-type-d-design.md §4.2; schema and Casa Oliva
//! demo estimates: migrations/0011_costs.sql.
//!
//! Cost of one portion, every quantity in the ingredient's unit (kg, l or un):
//!   line    = qty / (1 − waste%) × price per unit / aproveitamento%
//!   portion = Σ lines / (portions × (1 − prep loss%))
//! The same formula runs in SQL (`COST_SQL`: the dashboard's menu-engineering matrix and
//! `GET /api/admin/<slug>/custos`) and in Rust (`line_cost`: these pages and the editor).
//! A recipe whose ingredients all have a price replaces `dishes.margin_pct` in the matrix.

use crate::pages::{back_link, layout_with, leaf, logout_form, settings, urlenc};
use crate::{auth::Role, db, i18n::Lang, ledger, q, App};
use maud::{html, Markup, PreEscaped};
use mesaviva_core::*;
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;
use worker::{D1Database, D1PreparedStatement, Method, Request, Response, Result};

/// Days of sales behind the CMV and margin numbers of the Pratos tab.
const SALES_DAYS: i64 = 28;
/// Food cost (CMV %) bands: up to CMV_OK healthy, up to CMV_WARN attention, above that high.
const CMV_OK: f64 = 32.0;
const CMV_WARN: f64 = 40.0;
/// Actual vs theoretical use: within VAR_OK % as expected, within VAR_WARN % attention, above that high.
const VAR_OK: f64 = 5.0;
const VAR_WARN: f64 = 10.0;
/// A pasted price this much above or below the current one is flagged (box vs kg mix-ups).
const JUMP_PCT: f64 = 30.0;
const MAX_LIST_BYTES: usize = 64 * 1024;
const MAX_LIST_LINES: usize = 500;
const MAX_RECIPE_LINES: usize = 60;
/// Supplier of the seeded Casa Oliva estimates: the page says they are demo values.
const DEMO_SUPPLIER: &str = "Estimativa demo";

/// Cost of one portion per dish (cents, fractional). `unpriced`: lines whose ingredient has no price.
pub const COST_SQL: &str = "SELECT r.dish_id AS dish,
       SUM(ri.qty / (1 - ri.waste_pct / 100.0) * i.price_cents / (i.yield_pct / 100.0)) / (r.portions * (1 - r.prep_loss_pct / 100.0)) AS cost,
       COUNT(*) AS n, SUM(CASE WHEN i.price_cents > 0 THEN 0 ELSE 1 END) AS unpriced
FROM recipes r JOIN recipe_items ri ON ri.dish_id = r.dish_id JOIN ingredients i ON i.id = ri.ingredient_id
WHERE r.restaurant_id = ?1 GROUP BY r.dish_id";

pub fn cost_stmt(db: &D1Database, rid: i64) -> Result<D1PreparedStatement> {
    q!(db, COST_SQL, rid)
}

#[derive(Deserialize)]
pub struct CostRow {
    pub dish: f64,
    pub cost: Option<f64>,
    pub n: f64,
    pub unpriced: f64,
}

/// dish id -> cost of one portion, for complete recipes only (every ingredient priced).
pub fn cost_map(rows: Vec<CostRow>) -> HashMap<i64, f64> {
    rows.into_iter().filter(|r| r.n > 0.0 && r.unpriced == 0.0).filter_map(|r| Some((r.dish as i64, r.cost?))).collect()
}

pub fn line_cost(qty: f64, waste_pct: f64, price_cents: f64, yield_pct: f64) -> f64 {
    qty / (1.0 - waste_pct / 100.0) * price_cents / (yield_pct / 100.0)
}

#[derive(Deserialize, Clone, Debug)]
pub struct Ing {
    pub id: i64,
    pub name: String,
    pub unit: String,
    pub price_cents: f64,
    pub supplier: String,
    pub yield_pct: f64,
    pub category: String,
}

#[derive(Deserialize, Clone)]
struct Recipe {
    dish_id: i64,
    portions: f64,
    prep_loss_pct: f64,
}

#[derive(Deserialize, Clone)]
struct Item {
    dish_id: i64,
    ingredient_id: i64,
    qty: f64,
    waste_pct: f64,
}

/// Everything costing needs for one restaurant (a few hundred rows at most).
struct Book {
    ings: Vec<Ing>,
    recipes: Vec<Recipe>,
    items: Vec<Item>,
}

struct DishCost {
    portion: f64,
    unpriced: usize,
}

impl Book {
    fn ing(&self, id: i64) -> Option<&Ing> {
        self.ings.iter().find(|i| i.id == id)
    }
    fn by_name(&self, name: &str) -> Option<&Ing> {
        let k = ledger::norm(name);
        self.ings.iter().find(|i| ledger::norm(&i.name) == k)
    }
    fn recipe(&self, dish: i64) -> Option<&Recipe> {
        self.recipes.iter().find(|r| r.dish_id == dish)
    }
    fn lines(&self, dish: i64) -> Vec<&Item> {
        self.items.iter().filter(|i| i.dish_id == dish).collect()
    }
    fn cost(&self, dish: i64) -> Option<DishCost> {
        let r = self.recipe(dish)?;
        let (mut sum, mut lines, mut unpriced) = (0.0, 0, 0);
        for it in self.lines(dish) {
            let Some(g) = self.ing(it.ingredient_id) else { continue };
            lines += 1;
            if g.price_cents <= 0.0 {
                unpriced += 1;
            }
            sum += line_cost(it.qty, it.waste_pct, g.price_cents, g.yield_pct);
        }
        (lines > 0).then(|| DishCost { portion: sum / (r.portions * (1.0 - r.prep_loss_pct / 100.0)), unpriced })
    }
    fn used_in(&self, ing: i64) -> usize {
        self.items.iter().filter(|i| i.ingredient_id == ing).count()
    }
    fn demo(&self) -> bool {
        self.ings.iter().any(|i| i.supplier == DEMO_SUPPLIER)
    }
}

async fn load_book(db: &D1Database, rid: i64) -> Result<Book> {
    let res = db::batch(db, vec![
        q!(db, "SELECT id, name, unit, price_cents, supplier, yield_pct, category FROM ingredients WHERE restaurant_id = ?1", rid)?,
        q!(db, "SELECT dish_id, portions, prep_loss_pct FROM recipes WHERE restaurant_id = ?1", rid)?,
        q!(db, "SELECT ri.dish_id, ri.ingredient_id, ri.qty, ri.waste_pct FROM recipe_items ri JOIN recipes r ON r.dish_id = ri.dish_id
                WHERE r.restaurant_id = ?1 ORDER BY ri.dish_id, ri.position", rid)?,
    ]).await?;
    let mut ings: Vec<Ing> = res[0].results()?;
    ings.sort_by_key(|i| ledger::norm(&i.name));
    Ok(Book { ings, recipes: res[1].results()?, items: res[2].results()? })
}

// ---------- formatting ----------

/// Up to `dec` decimals, trailing zeros dropped, Brazilian comma: 0.4 -> "0,4", 12.0 -> "12".
fn num(x: f64, dec: usize) -> String {
    let s = format!("{:.*}", dec, x);
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
    let s = if s == "-0" { "0".to_string() } else { s };
    s.replace('.', ",").replace('-', "−")
}

fn pct(x: f64) -> String {
    format!("{x:.1}%").replace('.', ",").replace('-', "−")
}

fn spct(x: f64) -> String {
    format!("{x:+.1}%").replace('.', ",").replace('-', "−")
}

fn money(cents: f64) -> String {
    brl(cents.round() as i64)
}

fn smoney(cents: f64) -> String {
    let c = cents.round() as i64;
    format!("{}{}", if c < 0 { "−" } else { "+" }, brl(c.abs()))
}

fn per_unit(cents: f64, unit: &str) -> String {
    format!("{}/{}", money(cents), unit)
}

/// What a kitchen writes: 0.4 kg -> (400, "g"), 0.05 l -> (50, "ml").
fn friendly(qty: f64, unit: &str) -> (f64, &'static str) {
    match unit {
        "kg" if qty < 1.0 => (qty * 1000.0, "g"),
        "kg" => (qty, "kg"),
        "l" if qty < 1.0 => (qty * 1000.0, "ml"),
        "l" => (qty, "l"),
        _ => (qty, "un"),
    }
}

fn qty_unit(qty: f64, unit: &str) -> String {
    let (v, u) = friendly(qty, unit);
    format!("{} {u}", num(v, if u == "un" { 2 } else { 3 }))
}

fn category_label(c: &str) -> &'static str {
    match c {
        "drink" => "Bebidas",
        "packaging" => "Embalagens",
        _ => "Alimentos",
    }
}

fn cmv_band(p: f64) -> (&'static str, &'static str) {
    if p <= CMV_OK {
        ("ok", "saudável")
    } else if p <= CMV_WARN {
        ("warn", "atenção")
    } else {
        ("err", "alto")
    }
}

fn ico(kind: &str) -> Markup {
    let d = match kind {
        "ok" => "M5 12.5 10 17 19 7",
        "warn" => "M12 4 2.8 20h18.4L12 4Zm0 6v4.5m0 3v.01",
        "err" => "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18Zm0 5v5m0 3v.01",
        _ => "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18Zm0 8v5m0-8v.01",
    };
    html! { svg class="v-ico" viewBox="0 0 24 24" aria-hidden="true" { path d=(d) fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" {} } }
}

fn today() -> i64 {
    local_day(crate::now_ms())
}

fn parse_day(s: Option<&String>) -> Option<i64> {
    s.and_then(|d| parse_local_datetime(&format!("{} 12:00", d.trim()))).map(local_day)
}

fn base(slug: &str) -> String {
    format!("/admin/{slug}/custos")
}

fn back(slug: &str, query: &str) -> Result<Response> {
    crate::redirect(&format!("{}?{query}", base(slug)), 303)
}

fn back_err(slug: &str, aba: &str, msg: &str, anchor: &str) -> Result<Response> {
    back(slug, &format!("aba={aba}&erro={}#{anchor}", urlenc(msg)))
}

fn bump(db: &D1Database, rid: i64) -> Result<D1PreparedStatement> {
    // the dashboard report (menu-engineering matrix) is cached per data_version
    q!(db, "UPDATE restaurants SET data_version = data_version + 1 WHERE id = ?1", rid)
}

fn form_pairs(body: &str) -> Vec<(String, String)> {
    url::form_urlencoded::parse(body.as_bytes()).into_owned().collect()
}

// ---------- units and packs ----------

/// A unit word as written by a kitchen or a supplier -> canonical token.
fn unit_word(w: &str) -> Option<&'static str> {
    Some(match w {
        "kg" | "kgs" | "quilo" | "quilos" | "kilo" | "kilos" => "kg",
        "g" | "gr" | "grs" | "grama" | "gramas" => "g",
        "l" | "lt" | "lts" | "litro" | "litros" => "l",
        "ml" => "ml",
        "un" | "und" | "unid" | "unidade" | "unidades" | "u" | "pc" | "pcs" | "peca" | "pecas" => "un",
        "duzia" | "duzias" | "dz" => "dz",
        _ => return None,
    })
}

fn fold(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'ê' | 'è' => 'e',
            'í' | 'î' => 'i',
            'ó' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ü' => 'u',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

/// Number and letter runs: "cx 12x1l" -> ["cx", "12", "x", "1", "l"].
fn tokens(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut digit = false;
    for c in fold(s).chars() {
        let d = c.is_ascii_digit() || ((c == ',' || c == '.') && digit && !cur.is_empty());
        let a = c.is_alphabetic();
        if (!(d || a) || d != digit) && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        if d || a {
            digit = d;
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// A price list's unit or pack -> (base unit, how many base units it holds):
/// "kg" (kg, 1), "500 g" (kg, 0.5), "garrafa 750 ml" (l, 0.75), "cx 12x1 l" (l, 12), "dúzia" (un, 12), "cx 30" (un, 30).
pub fn pack(s: &str) -> Option<(&'static str, f64)> {
    let t = tokens(s);
    let isnum = |x: &str| x.chars().next().is_some_and(|c| c.is_ascii_digit());
    let n_at = |i: usize| -> Option<f64> { t.get(i).filter(|x| isnum(x)).and_then(|x| ledger::parse_num(x)) };
    let pos = t.iter().rposition(|w| unit_word(w).is_some());
    let (u, n) = match pos {
        Some(k) => {
            let mut n = if k > 0 { n_at(k - 1).unwrap_or(1.0) } else { 1.0 };
            if k >= 3 && t[k - 2] == "x" {
                n *= n_at(k - 3).unwrap_or(1.0);
            }
            (unit_word(&t[k]).unwrap(), n)
        }
        None => ("un", t.iter().rev().find(|x| isnum(x)).and_then(|x| ledger::parse_num(x))?),
    };
    if !(n > 0.0 && n.is_finite()) {
        return None;
    }
    Some(match u {
        "kg" => ("kg", n),
        "g" => ("kg", n / 1000.0),
        "l" => ("l", n),
        "ml" => ("l", n / 1000.0),
        "dz" => ("un", n * 12.0),
        _ => ("un", n),
    })
}

/// A recipe line's unit (g, kg, ml, l, un) -> factor into the ingredient's unit, or why not.
fn convert(line_unit: &str, ing_unit: &str) -> std::result::Result<f64, String> {
    match (line_unit, ing_unit) {
        ("g", "kg") | ("ml", "l") => Ok(0.001),
        ("kg", "kg") | ("l", "l") | ("un", "un") => Ok(1.0),
        (_, "kg") => Err("está cadastrado em kg: use g ou kg".into()),
        (_, "l") => Err("está cadastrado em litros: use ml ou l".into()),
        _ => Err("está cadastrado por unidade: use un".into()),
    }
}

fn base_unit(line_unit: &str) -> &'static str {
    match line_unit {
        "g" | "kg" => "kg",
        "ml" | "l" => "l",
        _ => "un",
    }
}

// ---------- routes ----------

/// /admin/<slug>/custos[/...]: the page (GET) and its forms (POST).
pub async fn route(app: &App, req: &mut Request, slug: &str, rest: &[&str], q: &HashMap<String, String>) -> Result<Response> {
    crate::require(app, req.headers(), slug, Role::Owner).await?;
    let get = matches!(req.method(), Method::Get | Method::Head);
    let post = req.method() == Method::Post;
    match (rest, get, post) {
        ([], true, _) => page(app, slug, q).await,
        (["prato", id], true, _) => editor_page(app, slug, id, q).await,
        (["prato", id], _, true) => save_recipe(app, req, slug, id).await,
        (["prato", id, "apagar"], _, true) => delete_recipe(app, slug, id).await,
        (["ingrediente"], _, true) => save_ingredient(app, req, slug).await,
        (["ingrediente", "apagar"], _, true) => delete_ingredient(app, req, slug).await,
        (["preco"], _, true) => set_price(app, req, slug).await,
        (["precos"], _, true) => paste_form(app, req, slug).await,
        (["contagem"], _, true) => save_count(app, req, slug).await,
        (["compra"], _, true) => save_purchase(app, req, slug).await,
        _ => crate::text(404, "Página não encontrada"),
    }
}

/// /api/admin/<slug>/custos[/...]: dish costs (GET), price-list paste (POST precos[?preview=1]),
/// and, in local development only, `limpar` (wipe this restaurant's costing data, for the e2e tests).
pub async fn api(app: &App, req: &mut Request, slug: &str, rest: &[&str], q: &HashMap<String, String>) -> Result<Response> {
    crate::require(app, req.headers(), slug, Role::Owner).await?;
    let get = matches!(req.method(), Method::Get | Method::Head);
    let post = req.method() == Method::Post;
    let m = crate::menu_or_400(app, slug).await?;
    let rid = m.restaurant.id;
    let db = &app.db;
    match (rest, get, post) {
        ([], true, _) => {
            let costs: HashMap<i64, CostRow> = db::all::<CostRow>(cost_stmt(db, rid)).await?.into_iter().map(|r| (r.dish as i64, r)).collect();
            let dishes: Vec<serde_json::Value> = m
                .dishes
                .iter()
                .map(|d| {
                    let c = costs.get(&d.id);
                    let cost = c.and_then(|c| c.cost);
                    json!({
                        "id": d.id, "name": d.name, "category": d.category, "price_cents": d.price_cents, "margin_pct": d.margin_pct,
                        "has_recipe": c.is_some(), "complete": c.is_some_and(|c| c.unpriced == 0.0),
                        "cost_cents": cost, "food_cost_pct": cost.map(|c| c * 100.0 / d.price_cents as f64),
                        "cm_cents": cost.map(|c| d.price_cents as f64 - c),
                    })
                })
                .collect();
            crate::ok_json(json!({ "restaurant": slug, "dishes": dishes }))
        }
        (["precos"], _, true) => {
            let body = req.text().await?;
            if body.len() > MAX_LIST_BYTES {
                return Err(crate::bad("lista grande demais (máximo 64 KB): cole em partes"));
            }
            let book = load_book(db, rid).await?;
            let rows = parse_list(&book, &body);
            let saved = if q.contains_key("preview") { 0 } else { apply_list(db, rid, &rows).await? };
            crate::ok_json(list_json(&rows, saved))
        }
        (["limpar"], _, true) if app.dev => {
            db::batch(db, vec![
                q!(db, "DELETE FROM recipe_items WHERE dish_id IN (SELECT dish_id FROM recipes WHERE restaurant_id = ?1)", rid)?,
                q!(db, "DELETE FROM recipes WHERE restaurant_id = ?1", rid)?,
                q!(db, "DELETE FROM stock_counts WHERE restaurant_id = ?1", rid)?,
                q!(db, "DELETE FROM ingredient_prices WHERE restaurant_id = ?1", rid)?,
                q!(db, "DELETE FROM ingredients WHERE restaurant_id = ?1", rid)?,
                bump(db, rid)?,
            ]).await?;
            crate::ok_json(json!({ "ok": true }))
        }
        _ => crate::text(404, "não encontrado"),
    }
}

// ---------- the page ----------

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Dishes,
    Ings,
    Stock,
}

async fn page(app: &App, slug: &str, q: &HashMap<String, String>) -> Result<Response> {
    let Some(m) = db::menu(&app.db, slug).await? else { return crate::text(404, "não encontrado") };
    let rid = m.restaurant.id;
    let db = &app.db;
    let tab = match q.get("aba").map(|s| s.as_str()) {
        Some("ingredientes") => Tab::Ings,
        Some("estoque") => Tab::Stock,
        _ => Tab::Dishes,
    };
    let book = load_book(db, rid).await?;
    let body = match tab {
        Tab::Dishes => {
            ledger::refresh(db, rid).await?;
            let t = today();
            let sales = dish_sales(db, rid, t - SALES_DAYS + 1, t).await?;
            dishes_tab(&m, &book, &sales)
        }
        Tab::Ings => {
            #[derive(Deserialize)]
            struct H {
                ingredient_id: i64,
                day: i64,
                price_cents: f64,
            }
            let hist: Vec<H> = db::all(q!(db, "SELECT ingredient_id, day, price_cents FROM ingredient_prices WHERE restaurant_id = ?1 AND day >= ?2 ORDER BY day, id",
                rid, today() - 365)).await?;
            let mut by: HashMap<i64, Vec<(i64, f64)>> = HashMap::new();
            for h in hist {
                by.entry(h.ingredient_id).or_default().push((h.day, h.price_cents));
            }
            let edit = q.get("editar").and_then(|s| s.parse::<i64>().ok()).and_then(|id| book.ing(id));
            ingredients_tab(slug, &book, &by, edit, q.contains_key("novo"))
        }
        Tab::Stock => {
            ledger::refresh(db, rid).await?;
            let v = stock_view(db, rid, &m, &book, q).await?;
            stock_tab(slug, &book, &v)
        }
    };
    crate::html(shell(&m, tab, book.demo(), q, body))
}

fn shell(m: &db::Menu, tab: Tab, demo: bool, q: &HashMap<String, String>, body: Markup) -> Markup {
    let r = &m.restaurant;
    let b = base(&r.slug);
    let tabs = [(Tab::Dishes, "pratos", "Pratos"), (Tab::Ings, "ingredientes", "Ingredientes"), (Tab::Stock, "estoque", "Estoque")];
    layout_with(
        &format!("Custos · {}", r.name),
        "page-admin page-custos",
        html! {
            header class="top" {
                div class="top-l" { (back_link(&format!("/admin/{}", r.slug), "Painel")) div class="brand" { (leaf()) span { (r.name) " · Custos" } } }
                nav class="range" aria-label="Atalhos" {
                    a class="chip" href={"/admin/" (r.slug) "/vendas"} { "Vendas" }
                    (settings(Lang::Pt, None))
                    (logout_form())
                }
            }
            main class="wrap admin custos" {
                h1 class="v-title" { "Custos e fichas técnicas" }
                p class="muted small" { "Quanto custa cada prato de verdade: ingredientes com preço atualizado, a ficha técnica de cada prato e o que o estoque mostra entre duas contagens." }
                @if demo {
                    p class="c-note" role="note" { (ico("info")) "Valores de demonstração: preços e fichas são estimativas de mercado (São Paulo, novembro de 2026), não preços de fornecedor. Cole a sua lista de preços em Ingredientes para substituir." }
                }
                (flash(q))
                nav class="c-tabs" aria-label="Seções de custos" {
                    @for (t, key, label) in tabs {
                        a href={(b) "?aba=" (key)} aria-current=[(t == tab).then_some("page")] { (label) }
                    }
                }
                (body)
            }
        },
        &["/static/custos.js"],
        &["/static/vendas.css", "/static/custos.css"],
    )
}

fn flash(q: &HashMap<String, String>) -> Markup {
    let n = q.get("n").and_then(|n| n.parse::<i64>().ok()).unwrap_or(0);
    let msg = match q.get("ok").map(|s| s.as_str()) {
        Some("ficha") => "Ficha técnica salva. O custo do prato e a matriz do painel já usam a ficha.".to_string(),
        Some("apagada") => "Ficha apagada: o prato volta a usar a margem estimada.".to_string(),
        Some("ingrediente") => "Ingrediente salvo.".to_string(),
        Some("removido") => "Ingrediente removido.".to_string(),
        Some("preco") => "Preço atualizado. Os custos dos pratos que usam este ingrediente mudaram junto.".to_string(),
        Some("lista") => format!("{n} {} da lista salvo{}.", if n == 1 { "preço" } else { "preços" }, if n == 1 { "" } else { "s" }),
        Some("contagem") => format!("Contagem salva ({n} {}).", if n == 1 { "item" } else { "itens" }),
        Some("compra") => "Compra lançada: entra no estoque e atualiza o preço.".to_string(),
        _ => String::new(),
    };
    html! {
        @if !msg.is_empty() { p class="ok" role="status" { (msg) } }
        @if let Some(e) = q.get("erro") { p class="c-err" role="alert" { (ico("err")) (e) } }
    }
}

async fn dish_sales(db: &D1Database, rid: i64, from: i64, to: i64) -> Result<HashMap<i64, (f64, f64)>> {
    #[derive(Deserialize)]
    struct S {
        dish: i64,
        qty: f64,
        rev: f64,
    }
    let rows: Vec<S> = db::all(q!(db, "SELECT dish_id AS dish, SUM(qty) AS qty, SUM(revenue_cents) AS rev FROM r_item_day
        WHERE restaurant_id = ?1 AND local_day BETWEEN ?2 AND ?3 AND dish_id IS NOT NULL GROUP BY dish_id", rid, from, to)).await?;
    Ok(rows.into_iter().map(|s| (s.dish, (s.qty, s.rev))).collect())
}

/// The period's CMV (cost of goods sold) in cents for local days `from..=to`: units sold × cost of a
/// portion, from the ledger rollup. Only when dishes with a complete ficha técnica carry at least 95%
/// of the dish revenue; otherwise None (a partial CMV would overstate the margin).
pub async fn cmv_for_month(db: &D1Database, rid: i64, from: i64, to: i64) -> Result<Option<i64>> {
    let costs = cost_map(db::all(cost_stmt(db, rid)).await?);
    let sales = dish_sales(db, rid, from, to).await?;
    let total: f64 = sales.values().map(|(_, rev)| rev).sum();
    if costs.is_empty() || total <= 0.0 {
        return Ok(None);
    }
    let (mut covered, mut cmv) = (0.0, 0.0);
    for (dish, (qty, rev)) in &sales {
        if let Some(c) = costs.get(dish) {
            covered += rev;
            cmv += qty * c;
        }
    }
    Ok((covered / total >= 0.95).then(|| cmv.round() as i64))
}

// ---------- Pratos ----------

fn dishes_tab(m: &db::Menu, book: &Book, sales: &HashMap<i64, (f64, f64)>) -> Markup {
    let slug = &m.restaurant.slug;
    let b = base(slug);
    let n = m.dishes.len();
    let costs: Vec<Option<DishCost>> = m.dishes.iter().map(|d| book.cost(d.id)).collect();
    let with = costs.iter().filter(|c| c.is_some()).count();
    let (mut cost_sold, mut rev_sold) = (0.0, 0.0);
    for (d, c) in m.dishes.iter().zip(&costs) {
        if let (Some(c), Some((qty, rev))) = (c, sales.get(&d.id)) {
            if c.unpriced == 0 {
                cost_sold += c.portion * qty;
                rev_sold += rev;
            }
        }
    }
    let worst = m
        .dishes
        .iter()
        .zip(&costs)
        .filter_map(|(d, c)| c.as_ref().filter(|c| c.unpriced == 0).map(|c| (d, c.portion * 100.0 / d.price_cents as f64)))
        .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap());
    let mut cats: Vec<&str> = Vec::new();
    for d in &m.dishes {
        if !cats.contains(&d.category.as_str()) {
            cats.push(&d.category);
        }
    }
    html! {
        section class="kpis" aria-label="Resumo" {
            div class="kpi" { span class="k" { "Fichas técnicas" } strong { (with) " de " (n) } span class="s" { @if with < n { (n - with) " prato" @if n - with > 1 { "s" } " sem ficha" } @else { "todos os pratos têm ficha" } } }
            div class="kpi" { span class="k" { "CMV dos últimos " (SALES_DAYS) " dias" } strong { @if rev_sold > 0.0 { (pct(cost_sold * 100.0 / rev_sold)) } @else { "—" } } span class="s" { "custo dos ingredientes ÷ vendas dos pratos com ficha" } }
            div class="kpi" { span class="k" { "Margem de contribuição" } strong { @if rev_sold > 0.0 { (brl0((rev_sold - cost_sold).round() as i64)) } @else { "—" } } span class="s" { "vendas menos ingredientes, " (SALES_DAYS) " dias" } }
            div class="kpi" { span class="k" { "Maior CMV" } strong { @if let Some((_, p)) = worst { (pct(p)) } @else { "—" } } span class="s" { @if let Some((d, _)) = worst { (d.name) } @else { "monte as fichas para ver" } } }
        }
        section class="panel c-dishes" id="pratos" {
            h2 { "Pratos e bebidas" }
            p class="muted small" { "Custo: ingredientes de uma porção. CMV = custo ÷ preço de venda: até " (num(CMV_OK, 0)) "% é saudável; acima de " (num(CMV_WARN, 0)) "% o prato quase não paga a casa. Antes: a margem que o cadastro do prato estimava. Sem ficha, o painel continua usando essa estimativa." }
            div class="scroll" tabindex="0" role="region" aria-label="Custo por prato (role para o lado para ver todas as colunas)" {
                table class="dt c-table c-dtable" {
                    thead { tr { th { "Prato" } th class="n" { "Preço" } th class="n" { "Custo" } th { "CMV" } th class="n" { "Margem" } th class="n" { "Antes" } th { span class="sr" { "Ficha" } } } }
                    @for cat in &cats {
                        tbody {
                            tr class="c-catrow" { th colspan="7" scope="colgroup" { (cat) } }
                            @for (d, c) in m.dishes.iter().zip(&costs).filter(|(d, _)| d.category == *cat) {
                                tr id={"p-" (d.id)} class=(if c.is_some() { "" } else { "none" }) {
                                    td data-l="Prato" { strong { (d.name) } @if let Some((q, _)) = sales.get(&d.id) { span class="muted small c-sub" { (num(*q, 0)) " vendidos em " (SALES_DAYS) " dias" } } }
                                    td class="n" data-l="Preço" { (brl(d.price_cents)) }
                                    @match c {
                                        Some(c) => {
                                            @let p = c.portion * 100.0 / d.price_cents as f64;
                                            @let (cls, word) = cmv_band(p);
                                            td class="n" data-l="Custo da porção" { (money(c.portion)) }
                                            td data-l="CMV" {
                                                span class={"c-st " (cls)} { (ico(cls)) (pct(p)) " · " (word) }
                                                @if c.unpriced > 0 { br; span class="c-st warn small" { (ico("warn")) (c.unpriced) " sem preço" } }
                                            }
                                            td class="n" data-l="Margem" { (money(d.price_cents as f64 - c.portion)) br; span class="muted small" { (pct(100.0 - p)) } }
                                        }
                                        None => {
                                            td class="n" data-l="Custo da porção" { span class="muted" { "—" } }
                                            td data-l="CMV" { span class="c-none" { "Sem ficha" } }
                                            td class="n" data-l="Margem" { span class="muted" { "—" } }
                                        }
                                    }
                                    td class="n" data-l="Margem antes" { span class="muted" { (d.margin_pct) "%" } }
                                    td class="c-act" {
                                        @if c.is_some() { a class="btn ghost" href={(b) "/prato/" (d.id)} aria-label={"Editar a ficha de " (d.name)} { "Editar" } }
                                        @else { a class="btn" href={(b) "/prato/" (d.id)} aria-label={"Montar a ficha de " (d.name)} { "Montar ficha" } }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

// ---------- ficha editor ----------

#[derive(Default, Clone)]
struct Row {
    name: String,
    qty: String,
    unit: String,
    waste: String,
}

#[derive(Default)]
struct EditorForm {
    portions: String,
    loss: String,
    rows: Vec<Row>,
}

/// One evaluated editor line.
struct Eval {
    /// Some: the ingredient exists (or will be created with this unit).
    target: Option<Target>,
    qty: f64,
    waste: f64,
    cost: Option<f64>,
    error: Option<String>,
}

#[derive(Clone)]
enum Target {
    Existing(i64),
    New(String, &'static str),
}

fn form_from_book(book: &Book, dish: i64) -> EditorForm {
    let r = book.recipe(dish);
    EditorForm {
        portions: num(r.map(|r| r.portions).unwrap_or(1.0), 2),
        loss: r.map(|r| if r.prep_loss_pct > 0.0 { num(r.prep_loss_pct, 1) } else { String::new() }).unwrap_or_default(),
        rows: book
            .lines(dish)
            .into_iter()
            .filter_map(|it| {
                let g = book.ing(it.ingredient_id)?;
                let (v, u) = friendly(it.qty, &g.unit);
                Some(Row { name: g.name.clone(), qty: num(v, 3), unit: u.to_string(), waste: if it.waste_pct > 0.0 { num(it.waste_pct, 1) } else { String::new() } })
            })
            .collect(),
    }
}

/// Editor form fields, in page order: portions, perda, then per line ing, qty, un, w;
/// `colar`: pasted lines "ingrediente; quantidade; unidade; perda %" appended as more lines.
fn form_from_pairs(pairs: &[(String, String)]) -> EditorForm {
    let mut f = EditorForm::default();
    let mut colar = String::new();
    for (k, v) in pairs {
        match k.as_str() {
            "porcoes" => f.portions = v.trim().to_string(),
            "perda" => f.loss = v.trim().to_string(),
            "ing" => f.rows.push(Row { name: v.trim().to_string(), ..Default::default() }),
            "qty" | "un" | "w" => {
                if let Some(r) = f.rows.last_mut() {
                    let v = v.trim().to_string();
                    match k.as_str() {
                        "qty" => r.qty = v,
                        "un" => r.unit = v,
                        _ => r.waste = v,
                    }
                }
            }
            "colar" => colar = v.clone(),
            _ => {}
        }
    }
    for line in colar.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let cols: Vec<&str> = if line.contains('\t') { line.split('\t').collect() } else { line.split(';').collect() };
        let cols: Vec<String> = cols.iter().map(|c| c.trim().to_string()).collect();
        let mut r = Row { name: cols.first().cloned().unwrap_or_default(), ..Default::default() };
        let qty = cols.get(1).cloned().unwrap_or_default();
        // "400 g" in the quantity column, unit column empty
        let t = tokens(&qty);
        r.qty = t.first().cloned().unwrap_or_default();
        r.unit = cols.get(2).filter(|u| !u.is_empty()).cloned().or_else(|| t.get(1).cloned()).unwrap_or_default();
        r.unit = unit_word(&fold(&r.unit)).map(|u| u.to_string()).unwrap_or(r.unit);
        r.waste = cols.get(3).cloned().unwrap_or_default().trim_end_matches('%').trim().to_string();
        f.rows.push(r);
    }
    f.rows.retain(|r| !(r.name.is_empty() && r.qty.is_empty()));
    f
}

fn eval_rows(book: &Book, f: &EditorForm) -> Vec<Eval> {
    let mut seen: Vec<String> = Vec::new();
    f.rows
        .iter()
        .map(|r| {
            let mut e = Eval { target: None, qty: 0.0, waste: 0.0, cost: None, error: None };
            let label = if r.name.is_empty() { "linha sem nome".to_string() } else { r.name.clone() };
            if r.name.is_empty() {
                e.error = Some("Falta o nome do ingrediente".into());
                return e;
            }
            let key = ledger::norm(&r.name);
            if key.is_empty() || r.name.chars().count() > 80 {
                e.error = Some(format!("{label}: nome inválido"));
                return e;
            }
            if seen.contains(&key) {
                e.error = Some(format!("{label} aparece em duas linhas: some as quantidades numa linha só"));
                return e;
            }
            seen.push(key.clone());
            let existing = book.by_name(&r.name);
            let unit = if r.unit.is_empty() {
                existing.map(|g| match g.unit.as_str() { "kg" => "g", "l" => "ml", _ => "un" }).unwrap_or("un")
            } else {
                match unit_word(&fold(&r.unit)) {
                    Some(u) if u != "dz" => u,
                    _ => {
                        e.error = Some(format!("{label}: unidade “{}” (use g, kg, ml, l ou un)", r.unit));
                        return e;
                    }
                }
            };
            let Some(qty) = ledger::parse_num(&r.qty).filter(|q| *q > 0.0 && *q < 1e6) else {
                e.error = Some(format!("{label}: quantidade"));
                return e;
            };
            let waste = if r.waste.is_empty() { Some(0.0) } else { ledger::parse_num(r.waste.trim_end_matches('%')) };
            let Some(waste) = waste.filter(|w| (0.0..95.0).contains(w)) else {
                e.error = Some(format!("{label}: perda entre 0 e 95%"));
                return e;
            };
            e.waste = waste;
            match existing {
                Some(g) => match convert(unit, &g.unit) {
                    Ok(k) => {
                        e.qty = qty * k;
                        e.target = Some(Target::Existing(g.id));
                        e.cost = Some(line_cost(e.qty, waste, g.price_cents, g.yield_pct));
                    }
                    Err(why) => e.error = Some(format!("{} {why}", g.name)),
                },
                None => {
                    let bu = base_unit(unit);
                    e.qty = qty * convert(unit, bu).unwrap_or(1.0);
                    e.target = Some(Target::New(r.name.clone(), bu));
                    e.cost = Some(0.0);
                }
            }
            e
        })
        .collect()
}

fn parse_portions(f: &EditorForm) -> std::result::Result<(f64, f64), String> {
    let portions = if f.portions.is_empty() { Some(1.0) } else { ledger::parse_num(&f.portions) };
    let portions = portions.filter(|p| *p > 0.0 && *p <= 1000.0).ok_or("Rendimento: número de porções entre 0,1 e 1000")?;
    let loss = if f.loss.is_empty() { Some(0.0) } else { ledger::parse_num(f.loss.trim_end_matches('%')) };
    let loss = loss.filter(|l| (0.0..95.0).contains(l)).ok_or("Perda no preparo: entre 0 e 95%")?;
    Ok((portions, loss))
}

async fn editor_page(app: &App, slug: &str, id: &str, q: &HashMap<String, String>) -> Result<Response> {
    let Some(m) = db::menu(&app.db, slug).await? else { return crate::text(404, "não encontrado") };
    let Some(dish) = id.parse::<i64>().ok().and_then(|id| m.dishes.iter().find(|d| d.id == id)) else { return crate::text(404, "Prato não encontrado") };
    let book = load_book(&app.db, m.restaurant.id).await?;
    let f = form_from_book(&book, dish.id);
    crate::html(editor(&m, &book, dish, &f, &[], q.get("ok").map(|s| s.as_str())))
}

fn editor(m: &db::Menu, book: &Book, dish: &db::Dish, f: &EditorForm, errors: &[String], saved: Option<&str>) -> Markup {
    let r = &m.restaurant;
    let b = base(&r.slug);
    let evals = eval_rows(book, f);
    let total: f64 = evals.iter().filter_map(|e| e.cost).sum();
    let (portions, loss) = parse_portions(f).unwrap_or((1.0, 0.0));
    let portion = total / (portions * (1.0 - loss / 100.0));
    let unpriced: Vec<&str> = f
        .rows
        .iter()
        .zip(&evals)
        .filter(|(_, e)| match &e.target {
            Some(Target::Existing(id)) => book.ing(*id).is_some_and(|g| g.price_cents <= 0.0),
            Some(Target::New(..)) => true,
            None => false,
        })
        .map(|(r, _)| r.name.as_str())
        .collect();
    let has = book.recipe(dish.id).is_some();
    let next = next_without(m, book, dish.id);
    let cmv = portion * 100.0 / dish.price_cents as f64;
    let (cls, word) = cmv_band(cmv);
    let blank = 4usize.max(6usize.saturating_sub(f.rows.len()));
    let cfg = json!({
        "price": dish.price_cents,
        "ings": book.ings.iter().map(|g| json!({ "k": ledger::norm(&g.name), "unit": g.unit, "price": g.price_cents, "yield": g.yield_pct })).collect::<Vec<_>>(),
    });
    let row = |i: usize, rw: &Row, e: Option<&Eval>| {
        html! {
            div class="c-line" data-line {
                label class="c-f c-f-name" { span class="c-lbl" { "Ingrediente" span class="sr" { " da linha " (i + 1) } }
                    input type="text" name="ing" list="c-ings" value=(rw.name) autocomplete="off" maxlength="80"; }
                label class="c-f c-f-qty" { span class="c-lbl" { "Quantidade" span class="sr" { " da linha " (i + 1) } }
                    input type="text" inputmode="decimal" name="qty" value=(rw.qty) autocomplete="off"; }
                label class="c-f c-f-un" { span class="c-lbl" { "Unidade" span class="sr" { " da linha " (i + 1) } }
                    select name="un" {
                        option value="" selected[rw.unit.is_empty()] { "—" }
                        @for u in ["g", "kg", "ml", "l", "un"] { option value=(u) selected[rw.unit == u] { (u) } }
                    }
                }
                label class="c-f c-f-w" { span class="c-lbl" { "Perda %" span class="sr" { " da linha " (i + 1) } }
                    input type="text" inputmode="decimal" name="w" value=(rw.waste) placeholder="0" autocomplete="off"; }
                div class="c-f c-f-cost" { span class="c-lbl" { "Custo" } output data-cost { @if let Some(c) = e.and_then(|e| e.cost) { (money(c)) } } }
                button class="c-rm" type="button" data-rm aria-label={"Tirar a linha " (i + 1)} { svg viewBox="0 0 24 24" aria-hidden="true" { path d="M6 6l12 12M18 6 6 18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" {} } }
            }
        }
    };
    layout_with(
        &format!("Ficha técnica · {}", dish.name),
        "page-admin page-custos",
        html! {
            header class="top" {
                div class="top-l" { (back_link(&format!("{b}?aba=pratos#p-{}", dish.id), "Custos")) div class="brand" { (leaf()) span { (r.name) " · Ficha técnica" } } }
                nav class="range" aria-label="Atalhos" { (settings(Lang::Pt, None)) (logout_form()) }
            }
            main class="wrap admin custos" {
                h1 class="v-title" { (dish.name) }
                p class="muted" { (dish.category) " · " (brl(dish.price_cents)) @if !dish.portion.is_empty() { " · " (dish.portion) } }
                @match saved {
                    Some("anterior") => p class="ok" role="status" { "Ficha anterior salva. Agora, a deste prato." },
                    Some(_) => p class="ok" role="status" { "Ficha salva." },
                    None => {},
                }
                @if !errors.is_empty() {
                    div class="c-err" role="alert" {
                        p { (ico("err")) "Não salvei: corrija " @if errors.len() == 1 { "a linha abaixo." } @else { "as linhas abaixo." } }
                        ul { @for e in errors { li { (e) } } }
                    }
                }
                form method="post" action={(b) "/prato/" (dish.id)} class="c-editor" id="c-editor" {
                    section class="panel" {
                        h2 { "Rendimento" }
                        div class="c-yield" {
                            label { "Porções que a receita rende" input type="text" inputmode="decimal" name="porcoes" value=(f.portions) required; }
                            label { "Perda no preparo (%)" input type="text" inputmode="decimal" name="perda" value=(f.loss) placeholder="0"; }
                        }
                        p class="muted small" { "Um prato feito na hora rende 1 porção. Uma receita de pudim que dá 10 fatias rende 10. A perda no preparo é o que se perde da receita inteira (sobras, quebra, evaporação)." }
                    }
                    section class="panel" {
                        h2 { "Ingredientes" }
                        p class="muted small" { "Quantidade limpa, como vai no prato (400 g de picanha já aparada). O aproveitamento de cada ingrediente (casca, osso, aparas) vem do cadastro em Ingredientes. Perda %: o que se perde só nesta linha. Para tirar uma linha, apague o nome." }
                        datalist id="c-ings" { @for g in &book.ings { option value=(g.name) {} } }
                        div class="c-lines" id="c-lines" {
                            div class="c-line c-head" aria-hidden="true" { span { "Ingrediente" } span { "Quantidade" } span { "Unidade" } span { "Perda %" } span { "Custo" } span {} }
                            @for (i, rw) in f.rows.iter().enumerate() { (row(i, rw, evals.get(i))) }
                            @for k in 0..blank { (row(f.rows.len() + k, &Row::default(), None)) }
                        }
                        template id="c-line-tpl" { (row(98, &Row::default(), None)) }
                        div class="links" { button class="btn ghost" type="button" id="c-add" { "Adicionar linha" } }
                        details class="c-paste" {
                            summary { "Colar várias linhas de uma planilha" }
                            label { "Uma linha por ingrediente: nome; quantidade; unidade; perda % (as colunas do Excel também servem)"
                                textarea name="colar" rows="5" placeholder="Picanha maturada; 400; g\nSal grosso; 5; g\nOvo; 1; un" {} }
                            p class="muted small" { "As linhas coladas entram na ficha quando você salvar. Ingredientes que ainda não existem são criados sem preço: depois é só colar a lista de preços." }
                        }
                    }
                    section class="panel c-sum" aria-live="polite" id="c-sum" {
                        h2 { "Custo" }
                        dl {
                            div { dt { "Receita inteira" } dd data-sum="total" { (money(total)) } }
                            div { dt { "Uma porção (CMV)" } dd data-sum="portion" { (money(portion)) } }
                            div { dt { "CMV % do preço" } dd data-sum="pct" { span class={"c-st " (cls)} { (ico(cls)) (pct(cmv)) " · " (word) } } }
                            div { dt { "Margem por porção" } dd data-sum="cm" { (money(dish.price_cents as f64 - portion)) } }
                        }
                        @if !unpriced.is_empty() {
                            p class="c-st warn" data-unpriced { (ico("warn")) "Sem preço ainda: " (unpriced.join(", ")) ". Até ter preço, o painel usa a margem estimada deste prato." }
                        }
                        p class="muted small" { "Margem estimada no cadastro do prato: " (dish.margin_pct) "%." }
                    }
                    div class="links c-save" {
                        button class="btn" type="submit" name="depois" value="lista" { "Salvar ficha" }
                        @if let Some(n) = next { button class="btn ghost" type="submit" name="depois" value=(n.id) { "Salvar e montar: " (n.name) } }
                    }
                }
                @if has {
                    details class="panel c-del" {
                        summary { "Apagar esta ficha" }
                        form method="post" action={(b) "/prato/" (dish.id) "/apagar"} {
                            p class="muted small" { "O prato volta a ficar sem ficha e o painel usa a margem estimada. Os ingredientes continuam cadastrados." }
                            button class="btn ghost" type="submit" { "Apagar ficha de " (dish.name) }
                        }
                    }
                }
                script id="c-cfg" type="application/json" { (PreEscaped(sec::json_for_script(&cfg.to_string()))) }
            }
        },
        &["/static/custos.js"],
        &["/static/vendas.css", "/static/custos.css"],
    )
}

/// The next dish (menu order, wrapping) without a recipe.
fn next_without<'a>(m: &'a db::Menu, book: &Book, after: i64) -> Option<&'a db::Dish> {
    let i = m.dishes.iter().position(|d| d.id == after).unwrap_or(0);
    m.dishes.iter().cycle().skip(i + 1).take(m.dishes.len()).find(|d| d.id != after && book.recipe(d.id).is_none())
}

async fn save_recipe(app: &App, req: &mut Request, slug: &str, id: &str) -> Result<Response> {
    let body = req.text().await?;
    if body.len() > MAX_LIST_BYTES {
        return Err(crate::bad("ficha grande demais"));
    }
    let pairs = form_pairs(&body);
    let m = crate::menu_or_400(app, slug).await?;
    let rid = m.restaurant.id;
    let Some(dish) = id.parse::<i64>().ok().and_then(|id| m.dishes.iter().find(|d| d.id == id)) else { return Err(crate::bad("prato")) };
    let db = &app.db;
    let book = load_book(db, rid).await?;
    let f = form_from_pairs(&pairs);
    let evals = eval_rows(&book, &f);
    let mut errors: Vec<String> = evals.iter().filter_map(|e| e.error.clone()).collect();
    let pl = parse_portions(&f);
    if let Err(e) = &pl {
        errors.push(e.clone());
    }
    if evals.is_empty() {
        errors.push("A ficha está vazia: preencha pelo menos um ingrediente (ou use “Apagar esta ficha”).".into());
    }
    if evals.len() > MAX_RECIPE_LINES {
        errors.push(format!("No máximo {MAX_RECIPE_LINES} linhas por ficha."));
    }
    if !errors.is_empty() {
        return crate::html(editor(&m, &book, dish, &f, &errors, None));
    }
    let (portions, loss) = pl.unwrap();
    let now = crate::now_ms();
    let mut st = Vec::new();
    let mut created: Vec<String> = Vec::new();
    for e in &evals {
        if let Some(Target::New(name, unit)) = &e.target {
            if !created.iter().any(|c| ledger::norm(c) == ledger::norm(name)) {
                created.push(name.clone());
                st.push(q!(db, "INSERT INTO ingredients(restaurant_id, name, unit, price_cents, supplier, yield_pct, category, updated_at) VALUES(?1, ?2, ?3, 0, '', 100, 'food', ?4)",
                    rid, name.as_str(), *unit, now)?);
            }
        }
    }
    st.push(q!(db, "INSERT INTO recipes(dish_id, restaurant_id, portions, prep_loss_pct, updated_at) VALUES(?1, ?2, ?3, ?4, ?5)
                    ON CONFLICT(dish_id) DO UPDATE SET portions = excluded.portions, prep_loss_pct = excluded.prep_loss_pct, updated_at = excluded.updated_at",
        dish.id, rid, portions, loss, now)?);
    st.push(q!(db, "DELETE FROM recipe_items WHERE dish_id = ?1", dish.id)?);
    for (pos, e) in evals.iter().enumerate() {
        match e.target.as_ref() {
            Some(Target::Existing(iid)) => st.push(q!(db, "INSERT INTO recipe_items(dish_id, ingredient_id, qty, waste_pct, position) VALUES(?1, ?2, ?3, ?4, ?5)",
                dish.id, *iid, e.qty, e.waste, pos as i64)?),
            Some(Target::New(name, _)) => st.push(q!(db, "INSERT INTO recipe_items(dish_id, ingredient_id, qty, waste_pct, position)
                    VALUES(?1, (SELECT id FROM ingredients WHERE restaurant_id = ?2 AND name = ?3 ORDER BY id DESC LIMIT 1), ?4, ?5, ?6)",
                dish.id, rid, created.iter().find(|c| ledger::norm(c) == ledger::norm(name)).cloned().unwrap_or_else(|| name.clone()), e.qty, e.waste, pos as i64)?),
            None => {}
        }
    }
    st.push(bump(db, rid)?);
    db::batch(db, st).await?;
    let after = pairs.iter().find(|(k, _)| k == "depois").map(|(_, v)| v.as_str()).unwrap_or("lista");
    match after.parse::<i64>().ok().filter(|n| m.dishes.iter().any(|d| d.id == *n)) {
        Some(n) => crate::redirect(&format!("{}/prato/{n}?ok=anterior", base(slug)), 303),
        None => back(slug, &format!("aba=pratos&ok=ficha#p-{}", dish.id)),
    }
}

async fn delete_recipe(app: &App, slug: &str, id: &str) -> Result<Response> {
    let m = crate::menu_or_400(app, slug).await?;
    let rid = m.restaurant.id;
    let Some(dish) = id.parse::<i64>().ok().filter(|id| m.dishes.iter().any(|d| d.id == *id)) else { return Err(crate::bad("prato")) };
    let db = &app.db;
    db::batch(db, vec![
        q!(db, "DELETE FROM recipe_items WHERE dish_id = ?1", dish)?,
        q!(db, "DELETE FROM recipes WHERE dish_id = ?1 AND restaurant_id = ?2", dish, rid)?,
        bump(db, rid)?,
    ]).await?;
    back(slug, &format!("aba=pratos&ok=apagada#p-{dish}"))
}

// ---------- Ingredientes ----------

/// Price history as a small inline SVG line (oldest to newest), with its reading in words.
fn sparkline(pts: &[(i64, f64)], unit: &str) -> Markup {
    if pts.is_empty() {
        return html! { span class="muted" { "—" } };
    }
    let (w, h, pad) = (96.0, 28.0, 3.0);
    let (d0, d1) = (pts[0].0 as f64, pts[pts.len() - 1].0 as f64);
    let lo = pts.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
    let hi = pts.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
    let x = |d: i64| if d1 > d0 { pad + (d as f64 - d0) / (d1 - d0) * (w - 2.0 * pad) } else { w / 2.0 };
    let y = |v: f64| if hi > lo { h - pad - (v - lo) / (hi - lo) * (h - 2.0 * pad) } else { h / 2.0 };
    let line: Vec<String> = pts.iter().map(|(d, v)| format!("{:.1},{:.1}", x(*d), y(*v))).collect();
    let (ld, lv) = pts[pts.len() - 1];
    let label = if pts.len() > 1 {
        format!("Preço de {} em {} a {} em {}", per_unit(pts[0].1, unit), dm(pts[0].0), per_unit(lv, unit), dm(ld))
    } else {
        format!("Um preço registrado: {} em {}", per_unit(lv, unit), dm(ld))
    };
    html! {
        svg class="c-spark" viewBox="0 0 96 28" width="96" height="28" role="img" aria-label=(label) {
            title { (label) }
            @if pts.len() > 1 { polyline points=(line.join(" ")) {} }
            circle cx=(format!("{:.1}", x(ld))) cy=(format!("{:.1}", y(lv))) r="2.6" {}
        }
    }
}

fn ingredients_tab(slug: &str, book: &Book, hist: &HashMap<i64, Vec<(i64, f64)>>, edit: Option<&Ing>, new: bool) -> Markup {
    let b = base(slug);
    let cats = ["food", "drink", "packaging"];
    let unpriced = book.ings.iter().filter(|g| g.price_cents <= 0.0).count();
    html! {
        section class="panel c-list" id="lista" {
            h2 { "Colar lista de preços" }
            form method="post" action={(b) "/precos"} id="lista-form" data-api={"/api/admin/" (slug) "/custos/precos"} {
                label for="lista-txt" { "Uma linha por item: nome; unidade ou embalagem; preço (e o fornecedor, se quiser)" }
                textarea id="lista-txt" name="lista" rows="6" required placeholder="Picanha maturada; kg; 89,90\nLeite condensado; lata 395 g; 7,90\nOvo; dúzia; 9,00; Granja Boa Vista" {}
                p class="muted small" { "Cole do Excel, do e-mail ou do WhatsApp do fornecedor. Embalagens viram preço por kg, litro ou unidade (lata 395 g a R$ 7,90 = R$ 20,00/kg). Preços que mudam mais de " (num(JUMP_PCT, 0)) "% são marcados para você conferir se a unidade é a mesma." }
                div class="links" {
                    button class="btn ghost" type="button" id="lista-conferir" { "Conferir antes de salvar" }
                    button class="btn" type="submit" { "Salvar preços" }
                }
                div id="lista-out" class="c-out" role="status" aria-live="polite" {}
            }
        }
        @if unpriced > 0 { p class="c-st warn" { (ico("warn")) (unpriced) " ingrediente" @if unpriced > 1 { "s" } " sem preço: as fichas que usam " @if unpriced > 1 { "eles" } @else { "ele" } " ficam com custo incompleto." } }
        section class="panel c-ings" id="ingredientes" {
            div class="c-h2row" {
                h2 { "Ingredientes (" (book.ings.len()) ")" }
                a class="btn ghost" href={(b) "?aba=ingredientes&novo=1#editar"} { "Novo ingrediente" }
            }
            @if book.ings.is_empty() { p class="muted" { "Nenhum ingrediente ainda. Cole a lista de preços do fornecedor acima, ou monte a primeira ficha técnica: os ingredientes são criados junto." } }
            @if !book.ings.is_empty() {
                div class="scroll" tabindex="0" role="region" aria-label="Ingredientes (role para o lado para ver todas as colunas)" {
                    table class="dt c-table c-itable" {
                        thead { tr { th { "Ingrediente" } th class="n" { "Preço atual" } th { "Últimos 12 meses" } th { "Novo preço" } } }
                        @for cat in cats {
                            @let list: Vec<&Ing> = book.ings.iter().filter(|g| g.category == cat).collect();
                            @if !list.is_empty() {
                                tbody {
                                    tr class="c-catrow" { th colspan="4" scope="colgroup" { (category_label(cat)) } }
                                    @for g in list {
                                        @let h = hist.get(&g.id).map(|v| v.as_slice()).unwrap_or(&[]);
                                        @let var = if h.len() > 1 && h[h.len() - 2].1 > 0.0 { Some((h[h.len() - 1].1 / h[h.len() - 2].1 - 1.0) * 100.0) } else { None };
                                        @let used = book.used_in(g.id);
                                        tr id={"i-" (g.id)} {
                                            td data-l="Ingrediente" {
                                                a href={(b) "?aba=ingredientes&editar=" (g.id) "#editar"} { (g.name) }
                                                span class="muted small c-sub" { "por " (g.unit) " · aproveitamento " (num(g.yield_pct, 1)) "%" @if used > 0 { " · em " (used) " ficha" @if used > 1 { "s" } } }
                                                @if !g.supplier.is_empty() { span class="muted small c-sub" { (g.supplier) } }
                                            }
                                            td class="n" data-l="Preço atual" {
                                                @if g.price_cents > 0.0 { (per_unit(g.price_cents, &g.unit)) } @else { span class="c-st warn" { (ico("warn")) "sem preço" } }
                                                @match var {
                                                    Some(v) if v.abs() >= 0.05 => span class={"c-sub small " (if v > 0.0 { "c-up" } else { "c-down" })} { (if v > 0.0 { "subiu " } else { "caiu " }) (pct(v.abs())) },
                                                    Some(_) => span class="c-sub small muted" { "sem mudança" },
                                                    None => {},
                                                }
                                            }
                                            td data-l="Últimos 12 meses" { (sparkline(h, &g.unit)) }
                                            td data-l="Novo preço" {
                                                form method="post" action={(b) "/preco"} class="c-inline" {
                                                    input type="hidden" name="id" value=(g.id);
                                                    label class="sr" for={"np-" (g.id)} { "Novo preço de " (g.name) " (R$ por " (g.unit) ")" }
                                                    input type="text" inputmode="decimal" name="preco" id={"np-" (g.id)} placeholder={"R$/" (g.unit)} required autocomplete="off";
                                                    button class="btn ghost" type="submit" { "Salvar" span class="sr" { " o preço de " (g.name) } }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        @if edit.is_some() || new {
            (ingredient_form(slug, book, edit))
        } @else {
            p class="muted small" { "Para mudar unidade, aproveitamento, fornecedor ou categoria, toque no nome do ingrediente." }
        }
    }
}

fn ingredient_form(slug: &str, book: &Book, g: Option<&Ing>) -> Markup {
    let b = base(slug);
    let used = g.map(|g| book.used_in(g.id)).unwrap_or(0);
    html! {
        section class="panel c-edit" id="editar" {
            h2 { @if let Some(g) = g { "Editar: " (g.name) } @else { "Novo ingrediente" } }
            form method="post" action={(b) "/ingrediente"} class="c-grid" {
                @if let Some(g) = g { input type="hidden" name="id" value=(g.id); }
                label class="c-wide" { "Nome" input type="text" name="nome" value=[g.map(|g| g.name.as_str())] required maxlength="80"; }
                label { "Unidade de compra"
                    select name="unidade" {
                        @for (u, l) in [("kg", "kg (quilo)"), ("l", "l (litro)"), ("un", "un (unidade)")] { option value=(u) selected[g.is_some_and(|g| g.unit == u)] { (l) } }
                    }
                }
                label { "Preço por unidade (R$)" input type="text" inputmode="decimal" name="preco" value=[g.filter(|g| g.price_cents > 0.0).map(|g| num(g.price_cents / 100.0, 4))] autocomplete="off"; }
                label { "Aproveitamento (%)" input type="text" inputmode="decimal" name="aproveitamento" value=(g.map(|g| num(g.yield_pct, 1)).unwrap_or_else(|| "100".into())); }
                label { "Categoria"
                    select name="categoria" {
                        @for c in ["food", "drink", "packaging"] { option value=(c) selected[g.is_some_and(|g| g.category == c)] { (category_label(c)) } }
                    }
                }
                label class="c-wide" { "Fornecedor" input type="text" name="fornecedor" value=[g.map(|g| g.supplier.as_str())] maxlength="80"; }
                p class="muted small c-wide" { "Aproveitamento: quanto do que se compra vai para o prato. Cebola de 1 kg rende 900 g limpa = 90%. Polvo cozido rende uns 65%. O custo da ficha divide pelo aproveitamento." }
                @if used > 0 { p class="muted small c-wide" { "Usado em " (used) " ficha" @if used > 1 { "s" } ". A unidade só muda se nenhuma ficha usar o ingrediente." } }
                div class="links c-wide" {
                    button class="btn" type="submit" { "Salvar ingrediente" }
                    a class="btn ghost" href={(b) "?aba=ingredientes"} { "Cancelar" }
                }
            }
            @if let Some(g) = g {
                @if used == 0 {
                    form method="post" action={(b) "/ingrediente/apagar"} class="c-delform" {
                        input type="hidden" name="id" value=(g.id);
                        button class="btn ghost" type="submit" { "Remover " (g.name) }
                    }
                }
            }
        }
    }
}

async fn save_ingredient(app: &App, req: &mut Request, slug: &str) -> Result<Response> {
    let f = crate::form(&req.text().await?);
    let m = crate::menu_or_400(app, slug).await?;
    let rid = m.restaurant.id;
    let db = &app.db;
    let book = load_book(db, rid).await?;
    let id = f.get("id").and_then(|s| s.parse::<i64>().ok());
    let cur = match id {
        Some(id) => Some(book.ing(id).ok_or_else(|| crate::bad("ingrediente"))?),
        None => None,
    };
    let anchor = "editar";
    let ret = |msg: &str| back_err(slug, &format!("ingredientes&{}", cur.map(|g| format!("editar={}", g.id)).unwrap_or_else(|| "novo=1".into())), msg, anchor);
    let name = f.get("nome").map(|s| s.trim().to_string()).unwrap_or_default();
    if ledger::norm(&name).is_empty() || name.chars().count() > 80 {
        return ret("Nome do ingrediente");
    }
    if let Some(o) = book.by_name(&name).filter(|o| Some(o.id) != id) {
        return ret(&format!("Já existe um ingrediente chamado “{}”", o.name));
    }
    let unit = f.get("unidade").map(|s| s.as_str()).filter(|u| ["kg", "l", "un"].contains(u)).unwrap_or("kg");
    if let Some(g) = cur {
        if g.unit != unit && book.used_in(g.id) > 0 {
            return ret(&format!("{} está em fichas técnicas medido em {}: a unidade não pode mudar", g.name, g.unit));
        }
    }
    let price = match f.get("preco").map(|s| s.trim()).filter(|s| !s.is_empty()) {
        None => 0.0,
        Some(p) => match ledger::parse_num(p).filter(|v| *v >= 0.0 && *v < 1e7) {
            Some(v) => (v * 100.0 * 100.0).round() / 100.0,
            None => return ret("Preço"),
        },
    };
    let Some(yld) = f.get("aproveitamento").and_then(|s| ledger::parse_num(s.trim_end_matches('%'))).filter(|y| *y > 0.0 && *y <= 100.0) else {
        return ret("Aproveitamento: entre 1 e 100%");
    };
    let cat = f.get("categoria").map(|s| s.as_str()).filter(|c| ["food", "drink", "packaging"].contains(c)).unwrap_or("food");
    let supplier: String = f.get("fornecedor").map(|s| s.trim().chars().take(80).collect()).unwrap_or_default();
    let now = crate::now_ms();
    let day = today();
    let mut st = Vec::new();
    match cur {
        Some(g) => {
            st.push(q!(db, "UPDATE ingredients SET name = ?2, unit = ?3, price_cents = ?4, supplier = ?5, yield_pct = ?6, category = ?7, updated_at = ?8 WHERE id = ?1",
                g.id, name.as_str(), unit, price, supplier.as_str(), yld, cat, now)?);
            if (price - g.price_cents).abs() > 0.004 && price > 0.0 {
                st.extend(price_point(db, rid, g.id, day, price, "manual", now)?);
            }
        }
        None => {
            st.push(q!(db, "INSERT INTO ingredients(restaurant_id, name, unit, price_cents, supplier, yield_pct, category, updated_at) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                rid, name.as_str(), unit, price, supplier.as_str(), yld, cat, now)?);
            if price > 0.0 {
                st.push(q!(db, "INSERT INTO ingredient_prices(restaurant_id, ingredient_id, day, price_cents, qty, source, created_at)
                    SELECT ?1, id, ?3, ?4, NULL, 'manual', ?5 FROM ingredients WHERE restaurant_id = ?1 AND name = ?2 ORDER BY id DESC LIMIT 1", rid, name.as_str(), day, price, now)?);
            }
        }
    }
    st.push(bump(db, rid)?);
    db::batch(db, st).await?;
    back(slug, "aba=ingredientes&ok=ingrediente#ingredientes")
}

/// Today's typed price replaces an earlier typed/pasted price of the same day (purchases stay).
fn price_point(db: &D1Database, rid: i64, id: i64, day: i64, price: f64, source: &str, now: i64) -> Result<Vec<D1PreparedStatement>> {
    Ok(vec![
        q!(db, "DELETE FROM ingredient_prices WHERE ingredient_id = ?1 AND day = ?2 AND qty IS NULL AND source IN ('manual', 'lista')", id, day)?,
        q!(db, "INSERT INTO ingredient_prices(restaurant_id, ingredient_id, day, price_cents, qty, source, created_at) VALUES(?1, ?2, ?3, ?4, NULL, ?5, ?6)",
            rid, id, day, price, source, now)?,
    ])
}

async fn delete_ingredient(app: &App, req: &mut Request, slug: &str) -> Result<Response> {
    let f = crate::form(&req.text().await?);
    let rid = crate::menu_or_400(app, slug).await?.restaurant.id;
    let db = &app.db;
    let book = load_book(db, rid).await?;
    let Some(g) = f.get("id").and_then(|s| s.parse::<i64>().ok()).and_then(|id| book.ing(id)) else { return Err(crate::bad("ingrediente")) };
    if book.used_in(g.id) > 0 {
        return back_err(slug, &format!("ingredientes&editar={}", g.id), &format!("{} está em fichas técnicas: tire das fichas antes de remover", g.name), "editar");
    }
    db::batch(db, vec![
        q!(db, "DELETE FROM ingredient_prices WHERE ingredient_id = ?1", g.id)?,
        q!(db, "DELETE FROM stock_counts WHERE ingredient_id = ?1", g.id)?,
        q!(db, "DELETE FROM ingredients WHERE id = ?1 AND restaurant_id = ?2", g.id, rid)?,
        bump(db, rid)?,
    ]).await?;
    back(slug, "aba=ingredientes&ok=removido#ingredientes")
}

async fn set_price(app: &App, req: &mut Request, slug: &str) -> Result<Response> {
    let f = crate::form(&req.text().await?);
    let rid = crate::menu_or_400(app, slug).await?.restaurant.id;
    let db = &app.db;
    let book = load_book(db, rid).await?;
    let Some(g) = f.get("id").and_then(|s| s.parse::<i64>().ok()).and_then(|id| book.ing(id)) else { return Err(crate::bad("ingrediente")) };
    let Some(v) = f.get("preco").and_then(|p| ledger::parse_num(p)).filter(|v| *v > 0.0 && *v < 1e7) else {
        return back_err(slug, "ingredientes", &format!("Preço de {}: digite um valor em reais, por exemplo 12,90", g.name), &format!("i-{}", g.id));
    };
    let price = (v * 100.0 * 100.0).round() / 100.0;
    let now = crate::now_ms();
    let mut st = vec![q!(db, "UPDATE ingredients SET price_cents = ?2, updated_at = ?3 WHERE id = ?1", g.id, price, now)?];
    st.extend(price_point(db, rid, g.id, today(), price, "manual", now)?);
    st.push(bump(db, rid)?);
    db::batch(db, st).await?;
    back(slug, &format!("aba=ingredientes&ok=preco#i-{}", g.id))
}

// ---------- price list paste ----------

struct PasteRow {
    line: usize,
    name: String,
    unit: &'static str,
    price_cents: f64,
    supplier: Option<String>,
    status: &'static str,
    msg: String,
    existing: Option<i64>,
}

/// "nome; unidade ou embalagem; preço[; fornecedor]" per line (also tabs, from a spreadsheet).
fn parse_list(book: &Book, text: &str) -> Vec<PasteRow> {
    let mut out: Vec<PasteRow> = Vec::new();
    for (i, raw) in text.lines().enumerate().take(MAX_LIST_LINES) {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let sep = if line.contains('\t') { '\t' } else if line.contains(';') { ';' } else { '|' };
        let cols: Vec<&str> = line.split(sep).map(str::trim).collect();
        let mut r = PasteRow { line: i + 1, name: cols[0].to_string(), unit: "kg", price_cents: 0.0, supplier: None, status: "erro", msg: String::new(), existing: None };
        if cols.len() < 3 {
            r.msg = "use nome; unidade; preço".into();
            out.push(r);
            continue;
        }
        let price = ledger::parse_num(cols[2]).filter(|v| *v > 0.0 && *v < 1e7);
        if price.is_none() && out.is_empty() && ledger::parse_num(cols[2]).is_none() && !cols[2].chars().any(|c| c.is_ascii_digit()) {
            r.status = "cabecalho";
            r.msg = "cabeçalho, ignorado".into();
            out.push(r);
            continue;
        }
        if ledger::norm(&r.name).is_empty() || r.name.chars().count() > 80 {
            r.msg = "nome".into();
            out.push(r);
            continue;
        }
        let Some(price) = price else {
            r.msg = format!("preço “{}”", cols[2]);
            out.push(r);
            continue;
        };
        let Some((unit, n)) = pack(cols[1]) else {
            r.msg = format!("unidade “{}” (use kg, g, l, ml, un ou uma embalagem como lata 395 g)", cols[1]);
            out.push(r);
            continue;
        };
        r.unit = unit;
        r.price_cents = (price * 100.0 / n * 100.0).round() / 100.0;
        r.supplier = cols.get(3).filter(|s| !s.is_empty()).map(|s| s.chars().take(80).collect());
        match book.by_name(&r.name) {
            Some(g) if g.unit != unit => {
                r.msg = format!("{} está cadastrado em {}: use {} ou uma embalagem", g.name, g.unit, match g.unit.as_str() { "kg" => "kg ou g", "l" => "l ou ml", _ => "un" });
            }
            Some(g) => {
                r.existing = Some(g.id);
                r.name = g.name.clone();
                if (g.price_cents - r.price_cents).abs() < 0.5 {
                    r.status = "igual";
                    r.msg = "mesmo preço".into();
                } else {
                    r.status = "atualiza";
                    if g.price_cents > 0.0 {
                        let ch = (r.price_cents / g.price_cents - 1.0) * 100.0;
                        r.msg = format!("antes {}", per_unit(g.price_cents, &g.unit));
                        if ch.abs() > JUMP_PCT {
                            r.msg = format!("{} {}: confira a unidade · antes {}", if ch > 0.0 { "subiu" } else { "caiu" }, pct(ch.abs()), per_unit(g.price_cents, &g.unit));
                        }
                    }
                }
            }
            None => {
                r.status = "novo";
                r.msg = "ingrediente novo".into();
            }
        }
        out.push(r);
    }
    // the same ingredient twice: the last line wins
    for i in 0..out.len() {
        if matches!(out[i].status, "novo" | "atualiza" | "igual") {
            let k = ledger::norm(&out[i].name);
            if out[i + 1..].iter().any(|o| matches!(o.status, "novo" | "atualiza" | "igual") && ledger::norm(&o.name) == k) {
                out[i].status = "repetido";
                out[i].msg = "repetido: vale a última linha".into();
            }
        }
    }
    out
}

async fn apply_list(db: &D1Database, rid: i64, rows: &[PasteRow]) -> Result<usize> {
    let now = crate::now_ms();
    let day = today();
    let mut st = Vec::new();
    let mut n = 0;
    for r in rows {
        match (r.status, r.existing) {
            ("atualiza", Some(id)) => {
                n += 1;
                st.push(match &r.supplier {
                    Some(s) => q!(db, "UPDATE ingredients SET price_cents = ?2, supplier = ?3, updated_at = ?4 WHERE id = ?1", id, r.price_cents, s.as_str(), now)?,
                    None => q!(db, "UPDATE ingredients SET price_cents = ?2, updated_at = ?3 WHERE id = ?1", id, r.price_cents, now)?,
                });
                st.extend(price_point(db, rid, id, day, r.price_cents, "lista", now)?);
            }
            ("novo", _) => {
                n += 1;
                let cat = if r.name.to_lowercase().contains("embalagem") { "packaging" } else { "food" };
                st.push(q!(db, "INSERT INTO ingredients(restaurant_id, name, unit, price_cents, supplier, yield_pct, category, updated_at) VALUES(?1, ?2, ?3, ?4, ?5, 100, ?6, ?7)",
                    rid, r.name.as_str(), r.unit, r.price_cents, r.supplier.clone().unwrap_or_default(), cat, now)?);
                st.push(q!(db, "INSERT INTO ingredient_prices(restaurant_id, ingredient_id, day, price_cents, qty, source, created_at)
                    SELECT ?1, id, ?3, ?4, NULL, 'lista', ?5 FROM ingredients WHERE restaurant_id = ?1 AND name = ?2 ORDER BY id DESC LIMIT 1", rid, r.name.as_str(), day, r.price_cents, now)?);
            }
            _ => {}
        }
    }
    if n > 0 {
        st.push(bump(db, rid)?);
        db::batch(db, st).await?;
    }
    Ok(n)
}

fn list_json(rows: &[PasteRow], saved: usize) -> serde_json::Value {
    let count = |s: &str| rows.iter().filter(|r| r.status == s).count();
    json!({
        "rows": rows.iter().map(|r| json!({ "line": r.line, "name": r.name, "unit": r.unit, "price_cents": r.price_cents, "status": r.status, "msg": r.msg })).collect::<Vec<_>>(),
        "novos": count("novo"), "atualizados": count("atualiza"), "iguais": count("igual"), "erros": count("erro"), "salvos": saved,
    })
}

async fn paste_form(app: &App, req: &mut Request, slug: &str) -> Result<Response> {
    let body = req.text().await?;
    if body.len() > MAX_LIST_BYTES * 3 {
        return Err(crate::bad("lista grande demais (máximo 64 KB): cole em partes"));
    }
    let text = crate::form(&body).get("lista").cloned().unwrap_or_default();
    let rid = crate::menu_or_400(app, slug).await?.restaurant.id;
    let book = load_book(&app.db, rid).await?;
    let rows = parse_list(&book, &text);
    let bad: Vec<String> = rows.iter().filter(|r| r.status == "erro").map(|r| format!("linha {} ({}): {}", r.line, r.name, r.msg)).collect();
    let n = apply_list(&app.db, rid, &rows).await?;
    if !bad.is_empty() {
        let msg = format!("{n} preço(s) salvos. Não entraram: {}", bad.iter().take(5).cloned().collect::<Vec<_>>().join("; "));
        return back_err(slug, "ingredientes", &msg, "lista");
    }
    back(slug, &format!("aba=ingredientes&ok=lista&n={n}#ingredientes"))
}

// ---------- Estoque ----------

struct VarRow {
    ing: Ing,
    open: f64,
    buy: f64,
    close: f64,
    theo: f64,
}

impl VarRow {
    fn actual(&self) -> f64 {
        self.open + self.buy - self.close
    }
    fn diff(&self) -> f64 {
        self.actual() - self.theo
    }
    fn pct(&self) -> Option<f64> {
        (self.theo > 1e-9).then(|| self.diff() * 100.0 / self.theo)
    }
    fn value(&self) -> f64 {
        self.diff() * self.ing.price_cents
    }
    /// (css class, words)
    fn flag(&self) -> (&'static str, String) {
        match self.pct() {
            None if self.actual() > 1e-9 => ("warn", "Saiu do estoque sem venda pela ficha".into()),
            None => ("ok", "Sem uso".into()),
            Some(p) if p.abs() <= VAR_OK => ("ok", "Dentro do esperado".into()),
            Some(p) => {
                let cls = if p.abs() <= VAR_WARN { "warn" } else { "err" };
                let lead = if cls == "warn" { "Atenção" } else { "Desvio alto" };
                (cls, format!("{lead}: {} {} que a ficha", pct(p.abs()), if p > 0.0 { "a mais" } else { "a menos" }))
            }
        }
    }
}

struct StockView {
    count_days: Vec<i64>,
    last_counts: HashMap<i64, (i64, f64)>,
    period: Option<(i64, i64)>,
    rows: Vec<VarRow>,
    one_side: Vec<String>,
    no_recipe: Vec<(String, f64)>,
}

async fn stock_view(db: &D1Database, rid: i64, m: &db::Menu, book: &Book, q: &HashMap<String, String>) -> Result<StockView> {
    #[derive(Deserialize)]
    struct D {
        day: i64,
    }
    #[derive(Deserialize)]
    struct C {
        ingredient_id: i64,
        day: i64,
        qty: f64,
    }
    let days: Vec<D> = db::all(q!(db, "SELECT DISTINCT day FROM stock_counts WHERE restaurant_id = ?1 ORDER BY day DESC LIMIT 120", rid)).await?;
    let count_days: Vec<i64> = days.into_iter().map(|d| d.day).collect();
    let pick = |k: &str| parse_day(q.get(k)).filter(|d| count_days.contains(d));
    let to = pick("ate").or(count_days.first().copied());
    let from = pick("de").filter(|f| Some(*f) < to).or_else(|| to.and_then(|t| count_days.iter().copied().find(|d| *d < t)));
    let mut v = StockView { count_days, last_counts: HashMap::new(), period: None, rows: Vec::new(), one_side: Vec::new(), no_recipe: Vec::new() };
    // the latest count of each ingredient (placeholders of the count form)
    if let Some(&last) = v.count_days.first() {
        let lc: Vec<C> = db::all(q!(db, "SELECT ingredient_id, day, qty FROM stock_counts WHERE restaurant_id = ?1 AND day >= ?2", rid, last - 60)).await?;
        for c in lc {
            let e = v.last_counts.entry(c.ingredient_id).or_insert((c.day, c.qty));
            if c.day >= e.0 {
                *e = (c.day, c.qty);
            }
        }
    }
    let (Some(from), Some(to)) = (from, to) else { return Ok(v) };
    v.period = Some((from, to));
    #[derive(Deserialize)]
    struct P {
        id: i64,
        q: f64,
    }
    #[derive(Deserialize)]
    struct T {
        id: i64,
        t: f64,
    }
    #[derive(Deserialize)]
    struct S {
        dish: i64,
        q: f64,
    }
    let res = db::batch(db, vec![
        q!(db, "SELECT ingredient_id, day, qty FROM stock_counts WHERE restaurant_id = ?1 AND day IN (?2, ?3)", rid, from, to)?,
        q!(db, "SELECT ingredient_id AS id, SUM(qty) AS q FROM ingredient_prices WHERE restaurant_id = ?1 AND qty IS NOT NULL AND day > ?2 AND day <= ?3 GROUP BY ingredient_id", rid, from, to)?,
        // theoretical use: dishes sold in the period (the ledger rollup) × their recipe, in purchase units
        q!(db, "WITH sold AS (SELECT dish_id, SUM(qty) AS q FROM r_item_day WHERE restaurant_id = ?1 AND local_day > ?2 AND local_day <= ?3 AND dish_id IS NOT NULL GROUP BY dish_id)
                SELECT ri.ingredient_id AS id,
                       SUM(sold.q * ri.qty / (1 - ri.waste_pct / 100.0) / (i.yield_pct / 100.0) / (r.portions * (1 - r.prep_loss_pct / 100.0))) AS t
                FROM sold JOIN recipes r ON r.dish_id = sold.dish_id JOIN recipe_items ri ON ri.dish_id = r.dish_id JOIN ingredients i ON i.id = ri.ingredient_id
                GROUP BY ri.ingredient_id", rid, from, to)?,
        q!(db, "SELECT dish_id AS dish, SUM(qty) AS q FROM r_item_day WHERE restaurant_id = ?1 AND local_day > ?2 AND local_day <= ?3 AND dish_id IS NOT NULL
                AND dish_id NOT IN (SELECT dish_id FROM recipes WHERE restaurant_id = ?1) GROUP BY dish_id", rid, from, to)?,
    ]).await?;
    let counts: Vec<C> = res[0].results()?;
    let buys: HashMap<i64, f64> = res[1].results::<P>()?.into_iter().map(|p| (p.id, p.q)).collect();
    let theo: HashMap<i64, f64> = res[2].results::<T>()?.into_iter().map(|t| (t.id, t.t)).collect();
    let open: HashMap<i64, f64> = counts.iter().filter(|c| c.day == from).map(|c| (c.ingredient_id, c.qty)).collect();
    let close: HashMap<i64, f64> = counts.iter().filter(|c| c.day == to).map(|c| (c.ingredient_id, c.qty)).collect();
    for g in &book.ings {
        match (open.get(&g.id), close.get(&g.id)) {
            (Some(&o), Some(&c)) => v.rows.push(VarRow { ing: g.clone(), open: o, buy: buys.get(&g.id).copied().unwrap_or(0.0), close: c, theo: theo.get(&g.id).copied().unwrap_or(0.0) }),
            (None, None) => {}
            _ => v.one_side.push(g.name.clone()),
        }
    }
    v.rows.sort_by(|a, b| b.value().abs().partial_cmp(&a.value().abs()).unwrap());
    v.no_recipe = res[3]
        .results::<S>()?
        .into_iter()
        .filter_map(|s| m.dishes.iter().find(|d| d.id == s.dish).map(|d| (d.name.clone(), s.q)))
        .collect();
    Ok(v)
}

fn stock_tab(slug: &str, book: &Book, v: &StockView) -> Markup {
    let b = base(slug);
    let t = today();
    let off: Vec<&VarRow> = v.rows.iter().filter(|r| r.flag().0 != "ok").collect();
    let total: f64 = v.rows.iter().map(|r| r.value()).sum();
    let worst = v.rows.iter().filter(|r| r.pct().is_some()).max_by(|a, b| a.value().abs().partial_cmp(&b.value().abs()).unwrap());
    // count form: what was counted before first (the "A items"), then the rest
    let mut counted: Vec<&Ing> = book.ings.iter().filter(|g| v.last_counts.contains_key(&g.id)).collect();
    counted.sort_by_key(|g| ledger::norm(&g.name));
    let others: Vec<&Ing> = book.ings.iter().filter(|g| !v.last_counts.contains_key(&g.id)).collect();
    let count_row = |g: &Ing| {
        html! {
            li {
                label for={"c-" (g.id)} { (g.name) span class="muted small c-sub" {
                    @if let Some((d, q)) = v.last_counts.get(&g.id) { "última: " (qty_unit(*q, &g.unit)) " em " (dm(*d)) } @else { "em " (g.unit) }
                } }
                span class="c-qty" { input type="text" inputmode="decimal" name={"c_" (g.id)} id={"c-" (g.id)} autocomplete="off"; span class="c-u" { (g.unit) } }
            }
        }
    };
    html! {
        section class="panel c-var" id="desvio" {
            h2 { "Teórico × real" }
            p class="muted small" { "Uso real = estoque inicial + compras − estoque final (os três números abaixo do uso). Uso pela ficha = pratos vendidos no período (registro de vendas) × ficha técnica. Conte no fim do dia, sempre na mesma unidade de compra." }
            @if v.count_days.len() >= 2 {
                form method="get" action=(b) class="c-period" {
                    input type="hidden" name="aba" value="estoque";
                    label { "Da contagem de"
                        select name="de" { @for d in &v.count_days { option value=(ymd(*d)) selected[v.period.is_some_and(|p| p.0 == *d)] { (dm(*d)) "/" (civil_from_days(*d).0) } } }
                    }
                    label { "até a de"
                        select name="ate" { @for d in &v.count_days { option value=(ymd(*d)) selected[v.period.is_some_and(|p| p.1 == *d)] { (dm(*d)) "/" (civil_from_days(*d).0) } } }
                    }
                    button class="btn ghost" type="submit" { "Ver período" }
                }
            }
            @match v.period {
                None => p class="c-empty" { "Faça duas contagens (por exemplo, numa segunda e na outra) para ver o que saiu do estoque comparado com o que as fichas dizem que deveria sair. Conte só os 15 ingredientes mais caros: é o que pesa no CMV." },
                Some((from, to)) => {
                    section class="kpis" aria-label="Resumo do período" {
                        div class="kpi" { span class="k" { "Período" } strong { (dm(from + 1)) " a " (dm(to)) } span class="s" { (to - from) " dia" @if to - from > 1 { "s" } " de vendas entre as contagens" } }
                        div class="kpi" { span class="k" { "Diferença em R$" } strong { (if total < 0.0 { "−" } else { "+" }) (brl0(total.abs().round() as i64)) } span class="s" { "uso real − ficha, a preço de hoje" } }
                        div class="kpi" { span class="k" { "Fora do esperado" } strong { (off.len()) " de " (v.rows.len()) } span class="s" { "itens contados nas duas datas" } }
                        div class="kpi" { span class="k" { "Maior diferença" } strong { @if let Some(w) = worst { (spct(w.pct().unwrap_or(0.0))) } @else { "—" } } span class="s" { @if let Some(w) = worst { (w.ing.name) " · " (smoney(w.value())) } } }
                    }
                    @if v.rows.is_empty() { p class="muted" { "Nenhum ingrediente foi contado nas duas datas." } }
                    @else {
                        div class="scroll" tabindex="0" role="region" aria-label="Teórico × real por ingrediente (role para o lado para ver todas as colunas)" {
                            table class="dt c-table c-vtable" {
                                thead { tr { th { "Ingrediente" } th class="n" { "Uso real" } th class="n" { "Pela ficha" } th class="n" { "Diferença" } th { "Situação" } } }
                                tbody {
                                    @for r in &v.rows {
                                        @let (cls, words) = r.flag();
                                        tr id={"v-" (r.ing.id)} class={"vr-" (cls)} data-flag=(cls) {
                                            td data-l="Ingrediente" { strong { (r.ing.name) } }
                                            td class="n" data-l="Uso real" data-v="actual" {
                                                (qty_unit(r.actual(), &r.ing.unit))
                                                span class="muted small c-sub" { (num(r.open, 3)) " + " (num(r.buy, 3)) " − " (num(r.close, 3)) }
                                            }
                                            td class="n" data-l="Pela ficha" data-v="theo" { (qty_unit(r.theo, &r.ing.unit)) }
                                            td class="n" data-l="Diferença" { @if let Some(p) = r.pct() { (spct(p)) br; } span class="muted small" { (smoney(r.value())) } }
                                            td data-l="Situação" class="c-flag" { span class={"c-st " (cls)} { (ico(cls)) (words) } }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    @if !v.no_recipe.is_empty() {
                        p class="c-st warn small" { (ico("warn")) "Vendidos sem ficha no período: "
                            @for (i, (n, q)) in v.no_recipe.iter().enumerate() { @if i > 0 { ", " } (n) " (" (num(*q, 0)) ")" }
                            ". O que eles gastaram aparece como diferença." }
                    }
                    @if !v.one_side.is_empty() { p class="muted small" { "Contados só numa das datas (fora da conta): " (v.one_side.join(", ")) "." } }
                    p class="muted small" { "Diferença para mais: porção servida maior que a ficha, desperdício, quebra ou desvio. Para menos: ficha exagerada ou erro de contagem. Até " (num(VAR_OK, 0)) "% é normal." }
                }
            }
        }
        section class="panel c-count" id="contagem" {
            h2 { "Nova contagem" }
            @if book.ings.is_empty() { p class="muted" { "Cadastre os ingredientes primeiro (aba Ingredientes)." } }
            @else {
                form method="post" action={(b) "/contagem"} {
                    label class="c-day" { "Dia da contagem (fim do dia)" input type="date" name="dia" value=(ymd(t)) max=(ymd(t)) required; }
                    p class="muted small" { "Deixe em branco o que não contou. Garrafa aberta conta como fração: meia garrafa de 750 ml = 0,375 l." }
                    @if !counted.is_empty() { ul class="c-counts" { @for g in &counted { (count_row(g)) } } }
                    @if !others.is_empty() {
                        @if counted.is_empty() { ul class="c-counts" { @for g in &others { (count_row(g)) } } }
                        @else {
                            details class="c-more" {
                                summary { "Outros ingredientes (" (others.len()) ")" }
                                ul class="c-counts" { @for g in &others { (count_row(g)) } }
                            }
                        }
                    }
                    div class="links" { button class="btn" type="submit" { "Salvar contagem" } }
                }
            }
        }
        section class="panel c-buy" id="compra" {
            h2 { "Lançar compra" }
            p class="muted small" { "O que chegou entre duas contagens entra no estoque. O preço pago vira o preço atual do ingrediente." }
            @if !book.ings.is_empty() {
                form method="post" action={(b) "/compra"} class="c-grid" {
                    label class="c-wide" { "Ingrediente"
                        select name="id" required {
                            option value="" { "Escolha" }
                            @for g in &book.ings { option value=(g.id) { (g.name) " (" (g.unit) ")" } }
                        }
                    }
                    label { "Quantidade (na unidade do ingrediente)" input type="text" inputmode="decimal" name="qtd" required autocomplete="off"; }
                    label { "Total pago (R$)" input type="text" inputmode="decimal" name="total" required autocomplete="off"; }
                    label { "Dia" input type="date" name="dia" value=(ymd(t)) max=(ymd(t)) required; }
                    div class="links c-wide" { button class="btn" type="submit" { "Lançar compra" } }
                }
            }
        }
    }
}

async fn save_count(app: &App, req: &mut Request, slug: &str) -> Result<Response> {
    let pairs = form_pairs(&req.text().await?);
    let rid = crate::menu_or_400(app, slug).await?.restaurant.id;
    let db = &app.db;
    let book = load_book(db, rid).await?;
    let day = pairs.iter().find(|(k, _)| k == "dia").and_then(|(_, v)| parse_day(Some(v)));
    let Some(day) = day.filter(|d| *d <= today() && *d > today() - 400) else { return back_err(slug, "estoque", "Dia da contagem", "contagem") };
    let now = crate::now_ms();
    let mut st = Vec::new();
    for (k, v) in &pairs {
        let Some(id) = k.strip_prefix("c_").and_then(|s| s.parse::<i64>().ok()) else { continue };
        if v.trim().is_empty() {
            continue;
        }
        let Some(g) = book.ing(id) else { continue };
        let Some(qty) = ledger::parse_num(v).filter(|q| *q >= 0.0 && *q < 1e6) else {
            return back_err(slug, "estoque", &format!("Quantidade de {}: “{}”", g.name, v), "contagem");
        };
        st.push(q!(db, "INSERT INTO stock_counts(restaurant_id, ingredient_id, day, qty, source, created_at) VALUES(?1, ?2, ?3, ?4, 'manual', ?5)
                        ON CONFLICT(restaurant_id, day, ingredient_id) DO UPDATE SET qty = excluded.qty, source = 'manual', created_at = excluded.created_at",
            rid, id, day, qty, now)?);
    }
    if st.is_empty() {
        return back_err(slug, "estoque", "Nenhuma quantidade digitada", "contagem");
    }
    let n = st.len();
    db::batch(db, st).await?;
    back(slug, &format!("aba=estoque&ok=contagem&n={n}#desvio"))
}

async fn save_purchase(app: &App, req: &mut Request, slug: &str) -> Result<Response> {
    let f = crate::form(&req.text().await?);
    let rid = crate::menu_or_400(app, slug).await?.restaurant.id;
    let db = &app.db;
    let book = load_book(db, rid).await?;
    let err = |m: &str| back_err(slug, "estoque", m, "compra");
    let Some(g) = f.get("id").and_then(|s| s.parse::<i64>().ok()).and_then(|id| book.ing(id)) else { return err("Escolha o ingrediente") };
    let Some(qty) = f.get("qtd").and_then(|s| ledger::parse_num(s)).filter(|q| *q > 0.0 && *q < 1e6) else { return err("Quantidade comprada") };
    let Some(total) = f.get("total").and_then(|s| ledger::parse_num(s)).filter(|t| *t > 0.0 && *t < 1e8) else { return err("Total pago") };
    let Some(day) = parse_day(f.get("dia")).filter(|d| *d <= today() && *d > today() - 400) else { return err("Dia da compra") };
    let price = (total * 100.0 / qty * 100.0).round() / 100.0;
    let now = crate::now_ms();
    db::batch(db, vec![
        // the newest price is the current one (a late entry of an old invoice does not override it)
        q!(db, "UPDATE ingredients SET price_cents = ?2, updated_at = ?3 WHERE id = ?1
                AND ?4 >= COALESCE((SELECT MAX(day) FROM ingredient_prices WHERE ingredient_id = ?1), 0)", g.id, price, now, day)?,
        q!(db, "INSERT INTO ingredient_prices(restaurant_id, ingredient_id, day, price_cents, qty, source, created_at) VALUES(?1, ?2, ?3, ?4, ?5, 'compra', ?6)",
            rid, g.id, day, price, qty, now)?,
        bump(db, rid)?,
    ]).await?;
    back(slug, "aba=estoque&ok=compra#desvio")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs() {
        assert_eq!(pack("kg"), Some(("kg", 1.0)));
        assert_eq!(pack("500 g"), Some(("kg", 0.5)));
        assert_eq!(pack("lata 395 g"), Some(("kg", 0.395)));
        assert_eq!(pack("garrafa 750 ml"), Some(("l", 0.75)));
        assert_eq!(pack("cx 12x1 l"), Some(("l", 12.0)));
        assert_eq!(pack("Dúzia"), Some(("un", 12.0)));
        assert_eq!(pack("cx 30"), Some(("un", 30.0)));
        assert_eq!(pack("1,5 L"), Some(("l", 1.5)));
        assert_eq!(pack("pacote"), None);
    }

    #[test]
    fn cost_line() {
        // 400 g of an 80 R$/kg cut with 80% yield = R$ 40,00
        assert!((line_cost(0.4, 0.0, 8000.0, 80.0) - 4000.0).abs() < 1e-9);
        // 2 eggs, 10% lost, R$ 1,00 each = R$ 2,22
        assert!((line_cost(2.0, 10.0, 100.0, 100.0) - 222.222).abs() < 1e-3);
    }
}
