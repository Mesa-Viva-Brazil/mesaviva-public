//! D1 access helpers and the menu model.

use serde::{Deserialize, Serialize};
use wasm_bindgen::JsValue;
use worker::{D1Database, D1PreparedStatement, D1Result, Result};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Dish {
    pub id: i64,
    pub slug: String,
    pub name: String,
    pub category: String,
    pub description: String,
    pub portion: String,
    pub price_cents: i64,
    pub margin_pct: i64,
    pub model: Option<String>,
    pub size_cm: Option<i64>,
    #[serde(deserialize_with = "int_bool")]
    pub sold_out: bool,
    /// Card/sheet photo: `static/photos/<photo>.webp`. Falls back to the 3D model's poster.
    pub photo: Option<String>,
    /// Portuguese name when `name` was translated by `localize` (the order API answers in Portuguese).
    /// Not a D1 column; kept in the cached menu payload (edge.rs).
    #[serde(default)]
    pub name_pt: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Restaurant {
    pub id: i64,
    pub slug: String,
    pub name: String,
    pub tagline: String,
    #[serde(deserialize_with = "int_bool")]
    pub mode_a: bool,
    #[serde(deserialize_with = "int_bool")]
    pub mode_b: bool,
    #[serde(deserialize_with = "int_bool")]
    pub mode_c: bool,
    pub ar_schedule: String,
    pub data_version: i64,
    /// Mark set into the middle of the table QR codes (inner SVG for a 48x48 viewBox).
    /// Trusted markup: set by migrations/admin only, never from a web form.
    pub logo_svg: Option<String>,
    /// Hero photo for the diner menu: `static/photos/<hero_photo>-800.webp` / `-1600.webp`.
    #[serde(default)]
    pub hero_photo: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Menu {
    pub restaurant: Restaurant,
    pub dishes: Vec<Dish>,
}

/// D1 gives 0/1; the cached menu payload (edge.rs) round-trips them as JSON booleans.
fn int_bool<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<bool, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum B {
        Bool(bool),
        Num(f64),
    }
    Ok(match B::deserialize(d)? {
        B::Bool(b) => b,
        B::Num(v) => v != 0.0,
    })
}

/// JS value for a bind parameter (D1 takes numbers as JS numbers; i64 values here are < 2^53).
pub trait Arg {
    fn js(&self) -> JsValue;
}
impl Arg for i64 {
    fn js(&self) -> JsValue {
        JsValue::from_f64(*self as f64)
    }
}
impl Arg for f64 {
    fn js(&self) -> JsValue {
        JsValue::from_f64(*self)
    }
}
impl Arg for bool {
    fn js(&self) -> JsValue {
        JsValue::from_f64(if *self { 1.0 } else { 0.0 })
    }
}
impl Arg for &str {
    fn js(&self) -> JsValue {
        JsValue::from_str(self)
    }
}
impl Arg for String {
    fn js(&self) -> JsValue {
        JsValue::from_str(self)
    }
}
impl<T: Arg> Arg for Option<T> {
    fn js(&self) -> JsValue {
        self.as_ref().map(|v| v.js()).unwrap_or(JsValue::NULL)
    }
}

/// `q!(db, "SQL ?1 ?2", a, b)` -> prepared + bound statement.
#[macro_export]
macro_rules! q {
    ($db:expr, $sql:expr $(, $arg:expr)* $(,)?) => {
        $db.prepare($sql).bind(&[$($crate::db::Arg::js(&$arg)),*])
    };
}

// D1 rows read by this request (free plan: 5M/day per account). Summed from each result's
// `meta.rows_read`; lib.rs resets it per request and, in local dev only, returns it as the
// `x-d1-rows-read` header and logs it. Isolate-wide: exact when requests don't overlap.
thread_local! {
    static ROWS_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub fn rows_read_reset() {
    ROWS_READ.with(|c| c.set(0));
}

pub fn rows_read() -> usize {
    ROWS_READ.with(|c| c.get())
}

fn count(r: &D1Result) {
    if let Ok(Some(n)) = r.meta().map(|m| m.and_then(|m| m.rows_read)) {
        ROWS_READ.with(|c| c.set(c.get() + n));    }
}

pub async fn all<T: for<'a> Deserialize<'a>>(st: Result<D1PreparedStatement>) -> Result<Vec<T>> {
    let r = st?.all().await?;
    count(&r);
    r.results()
}

pub async fn first<T: for<'a> Deserialize<'a>>(st: Result<D1PreparedStatement>) -> Result<Option<T>> {
    Ok(all(st).await?.into_iter().next())
}

pub async fn run(st: Result<D1PreparedStatement>) -> Result<usize> {
    let r = st?.run().await?;
    count(&r);
    Ok(r.meta()?.and_then(|m| m.changes).unwrap_or(0))
}

/// `db.batch` (one atomic round trip) with the rows read counted.
pub async fn batch(db: &D1Database, st: Vec<D1PreparedStatement>) -> Result<Vec<D1Result>> {
    let res = db.batch(st).await?;
    res.iter().for_each(count);
    Ok(res)
}

const DISH_COLS: &str = "id,slug,name,category,description,portion,price_cents,margin_pct,model,size_cm,sold_out,photo";
const REST_COLS: &str = "id,slug,name,tagline,mode_a,mode_b,mode_c,ar_schedule,data_version,logo_svg,hero_photo";

pub async fn menu(db: &D1Database, slug: &str) -> Result<Option<Menu>> {
    let Some(restaurant) = first::<Restaurant>(q!(db, &format!("SELECT {REST_COLS} FROM restaurants WHERE slug=?1"), slug)).await? else {
        return Ok(None);
    };
    let dishes = all::<Dish>(q!(db, &format!("SELECT {DISH_COLS} FROM dishes WHERE restaurant_id=?1 ORDER BY position,id"), restaurant.id)).await?;
    Ok(Some(Menu { restaurant, dishes }))
}

/// Diner menu in another language: overlays `dish_i18n` rows (name, description, portion).
/// Missing rows or fields keep the Portuguese text; categories stay Portuguese (see i18n::category).
pub async fn localize(db: &D1Database, m: &mut Menu, lang: crate::i18n::Lang) {
    if lang == crate::i18n::Lang::Pt {
        return;
    }
    #[derive(Deserialize)]
    struct Row {
        dish_id: i64,
        name: Option<String>,
        description: Option<String>,
        portion: Option<String>,
    }
    let rows = all::<Row>(q!(db, "SELECT i.dish_id,i.name,i.description,i.portion FROM dish_i18n i JOIN dishes d ON d.id=i.dish_id WHERE d.restaurant_id=?1 AND i.lang=?2",
        m.restaurant.id, lang.code())).await;
    // Never take the menu down over translations (e.g. migration not applied yet): stay in Portuguese.
    let rows = match rows {
        Ok(r) => r,
        Err(e) => {
            worker::console_error!("dish_i18n: {e}");
            return;
        }
    };
    let fill = |dst: &mut String, src: Option<String>| {
        if let Some(v) = src.filter(|v| !v.trim().is_empty()) {
            *dst = v;
        }
    };
    for r in rows {
        if let Some(d) = m.dishes.iter_mut().find(|d| d.id == r.dish_id) {
            if r.name.as_deref().is_some_and(|v| !v.trim().is_empty()) {
                d.name_pt = Some(d.name.clone());
            }
            fill(&mut d.name, r.name);
            fill(&mut d.description, r.description);
            fill(&mut d.portion, r.portion);
        }
    }
}

/// Restaurant row only (one row read), for pages and APIs that don't need the dishes.
pub async fn restaurant(db: &D1Database, slug: &str) -> Result<Option<Restaurant>> {
    first::<Restaurant>(q!(db, &format!("SELECT {REST_COLS} FROM restaurants WHERE slug=?1"), slug)).await
}

thread_local! {
    /// slug -> restaurant id for this isolate's lifetime (ids never change; only hits are kept).
    static RIDS: std::cell::RefCell<std::collections::HashMap<String, i64>> = std::cell::RefCell::new(Default::default());
}

/// Restaurant id by slug: one row read the first time in this isolate, then none
/// (the staff tablets ask for it on every poll).
pub async fn restaurant_id(db: &D1Database, slug: &str) -> Result<Option<i64>> {
    if let Some(id) = RIDS.with(|m| m.borrow().get(slug).copied()) {
        return Ok(Some(id));
    }
    #[derive(Deserialize)]
    struct R {
        id: i64,
    }
    let r = first::<R>(q!(db, "SELECT id FROM restaurants WHERE slug=?1", slug)).await?;
    if let Some(r) = &r {
        RIDS.with(|m| m.borrow_mut().insert(slug.to_string(), r.id));
    }
    Ok(r.map(|r| r.id))
}

/// Sold-out dish ids (reads only the sold-out rows: partial index dishes_soldout, migration 0009).
pub fn sold_out_query(db: &D1Database, rid: i64) -> Result<D1PreparedStatement> {
    q!(db, "SELECT id FROM dishes WHERE restaurant_id=?1 AND sold_out=1", rid)
}

pub async fn restaurants(db: &D1Database) -> Result<Vec<Restaurant>> {
    all(q!(db, &format!("SELECT {REST_COLS} FROM restaurants ORDER BY id"))).await
}
