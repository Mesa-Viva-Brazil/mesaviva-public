#!/usr/bin/env python3
# Generates migrations/0011_costs.sql (schema + Casa Oliva demo estimates, Type D 4.2):
#   python3 tools/gen-costs-seed.py > migrations/0011_costs.sql
import sys

ING = [
    # name, unit, price R$/unit, yield %, category, 6-month trend (price 150 days ago = price / (1+trend))
    ("Frango inteiro", "kg", 14.90, 100, "food", 0.06),
    ("Filé de peito de frango", "kg", 24.90, 92, "food", 0.04),
    ("Picanha maturada", "kg", 89.90, 85, "food", 0.18),
    ("Polvo", "kg", 119.00, 65, "food", 0.25),
    ("Bacon", "kg", 42.00, 100, "food", 0.05),
    ("Batata", "kg", 6.50, 85, "food", -0.10),
    ("Batata bolinha", "kg", 9.90, 95, "food", 0.02),
    ("Cenoura", "kg", 5.90, 85, "food", 0.08),
    ("Brócolis", "kg", 12.00, 60, "food", 0.12),
    ("Cogumelo paris", "kg", 39.90, 95, "food", 0.0),
    ("Shiitake", "kg", 59.90, 90, "food", 0.03),
    ("Funghi secchi", "kg", 420.00, 100, "food", 0.07),
    ("Ervilha congelada", "kg", 18.00, 100, "food", 0.02),
    ("Cebola", "kg", 5.50, 90, "food", -0.15),
    ("Alho", "kg", 32.00, 80, "food", 0.10),
    ("Tomate", "kg", 8.90, 90, "food", 0.35),
    ("Tomate pelado (lata)", "kg", 16.00, 100, "food", 0.03),
    ("Morango", "kg", 24.00, 90, "food", -0.12),
    ("Limão siciliano", "kg", 16.90, 40, "food", 0.22),
    ("Hortelã (maço)", "un", 3.50, 100, "food", 0.0),
    ("Ervas frescas (maço)", "un", 3.50, 100, "food", 0.0),
    ("Arroz agulhinha", "kg", 6.20, 100, "food", -0.04),
    ("Arroz arbóreo", "kg", 38.00, 100, "food", 0.05),
    ("Farinha de trigo", "kg", 5.50, 100, "food", 0.02),
    ("Farinha de rosca", "kg", 14.00, 100, "food", 0.0),
    ("Farinha de mandioca", "kg", 9.00, 100, "food", 0.03),
    ("Açúcar", "kg", 4.80, 100, "food", -0.05),
    ("Fermento químico", "kg", 40.00, 100, "food", 0.0),
    ("Fermento biológico", "kg", 60.00, 100, "food", 0.0),
    ("Cacau em pó", "kg", 89.00, 100, "food", 0.30),
    ("Chocolate meio amargo", "kg", 79.00, 100, "food", 0.28),
    ("Ovo", "un", 0.75, 100, "food", 0.15),
    ("Leite integral", "l", 5.80, 100, "food", 0.06),
    ("Leite condensado (lata 395 g)", "un", 7.90, 100, "food", 0.04),
    ("Creme de leite", "l", 22.00, 100, "food", 0.05),
    ("Manteiga", "kg", 58.00, 100, "food", 0.12),
    ("Muçarela", "kg", 44.90, 100, "food", 0.08),
    ("Parmesão 12 meses", "kg", 129.00, 100, "food", 0.06),
    ("Azeite extra virgem", "l", 52.00, 100, "food", -0.08),
    ("Óleo de soja", "l", 8.50, 100, "food", 0.03),
    ("Páprica defumada", "kg", 120.00, 100, "food", 0.0),
    ("Caldo de legumes", "l", 6.00, 100, "food", 0.0),
    ("Vinho branco seco (cozinha)", "l", 45.00, 100, "food", 0.0),
    ("Essência de baunilha", "l", 180.00, 100, "food", 0.0),
    ("Geleia de frutas vermelhas", "kg", 45.00, 100, "food", 0.04),
    ("Sorvete de creme", "l", 24.00, 100, "food", 0.03),
    ("Gelo", "kg", 2.50, 100, "food", 0.0),
    ("Vinho tinto Malbec (garrafa 750 ml)", "l", 93.20, 100, "drink", 0.09),
    ("Água com gás", "l", 3.20, 100, "drink", 0.0),
    ("Café em grãos especial", "kg", 120.00, 100, "drink", 0.30),
    ("Sachê de açúcar", "un", 0.08, 100, "packaging", 0.0),
]
IDX = {n: i + 1 for i, (n, *_) in enumerate(ING)}

# dish id -> (portions, prep loss %, [(ingredient, qty in ingredient unit, waste %)])
REC = {
    1: (1, 5, [("Frango inteiro", 1.4, 0), ("Batata", 0.4, 0), ("Cenoura", 0.2, 0), ("Brócolis", 0.25, 0),
               ("Cogumelo paris", 0.15, 0), ("Ervilha congelada", 0.1, 0), ("Azeite extra virgem", 0.04, 0),
               ("Manteiga", 0.03, 0), ("Alho", 0.02, 0), ("Ervas frescas (maço)", 0.3, 0)]),
    2: (1, 0, [("Filé de peito de frango", 0.22, 0), ("Farinha de rosca", 0.04, 0), ("Ovo", 1, 0), ("Farinha de trigo", 0.03, 0),
               ("Tomate pelado (lata)", 0.12, 0), ("Muçarela", 0.08, 0), ("Arroz agulhinha", 0.08, 0), ("Batata", 0.25, 0),
               ("Óleo de soja", 0.08, 0)]),
    3: (1, 0, [("Arroz arbóreo", 0.1, 0), ("Funghi secchi", 0.012, 0), ("Shiitake", 0.08, 0), ("Parmesão 12 meses", 0.03, 0),
               ("Manteiga", 0.025, 0), ("Vinho branco seco (cozinha)", 0.05, 0), ("Cebola", 0.04, 0), ("Caldo de legumes", 0.35, 0)]),
    4: (1, 0, [("Polvo", 0.35, 0), ("Batata bolinha", 0.2, 0), ("Azeite extra virgem", 0.05, 0), ("Alho", 0.015, 0),
               ("Páprica defumada", 0.003, 0)]),
    5: (1, 0, [("Picanha maturada", 0.5, 0), ("Farinha de mandioca", 0.06, 0), ("Manteiga", 0.03, 0), ("Tomate", 0.15, 0),
               ("Cebola", 0.08, 0), ("Arroz agulhinha", 0.15, 0), ("Ovo", 1, 0), ("Bacon", 0.04, 0)]),
    6: (1, 0, [("Cenoura", 0.4, 0), ("Farinha de trigo", 0.35, 0), ("Açúcar", 0.35, 0), ("Ovo", 4, 0), ("Óleo de soja", 0.2, 0),
               ("Fermento químico", 0.015, 0), ("Chocolate meio amargo", 0.2, 0), ("Creme de leite", 0.2, 0)]),
    7: (1, 0, [("Farinha de trigo", 0.3, 0), ("Açúcar", 0.3, 0), ("Ovo", 6, 0), ("Cacau em pó", 0.05, 0), ("Leite integral", 0.5, 0),
               ("Morango", 0.5, 0), ("Creme de leite", 0.4, 0), ("Chocolate meio amargo", 0.15, 0), ("Essência de baunilha", 0.01, 0)]),
    8: (12, 8, [("Farinha de trigo", 1.0, 0), ("Manteiga", 0.55, 0), ("Leite integral", 0.25, 0), ("Açúcar", 0.1, 0),
                ("Fermento biológico", 0.03, 0), ("Ovo", 2, 0), ("Geleia de frutas vermelhas", 0.36, 0)]),
    9: (10, 5, [("Leite condensado (lata 395 g)", 2, 0), ("Leite integral", 0.8, 0), ("Ovo", 6, 0), ("Açúcar", 0.2, 0)]),
    10: (1, 0, [("Chocolate meio amargo", 0.04, 0), ("Manteiga", 0.03, 0), ("Ovo", 1, 0), ("Açúcar", 0.02, 0),
                ("Farinha de trigo", 0.015, 0), ("Sorvete de creme", 0.08, 0)]),
    11: (1, 0, [("Limão siciliano", 0.06, 0), ("Hortelã (maço)", 0.15, 0), ("Água com gás", 0.3, 0), ("Açúcar", 0.03, 0), ("Gelo", 0.15, 0)]),
    12: (1, 0, [("Vinho tinto Malbec (garrafa 750 ml)", 0.15, 3)]),
    13: (1, 0, [("Café em grãos especial", 0.008, 5), ("Sachê de açúcar", 2, 0)]),
}

def sq(s):
    return "'" + s.replace("'", "''") + "'"

TODAY = "((CAST(strftime('%s','now') AS INTEGER) * 1000 - 10800000) / 86400000)"
out = []
w = out.append
w("""-- Type D 4.2: recipe costing (ficha técnica), ingredient prices over time, stock counts and the
-- theoretical vs actual consumption of every ingredient. See
-- docs/superpowers/specs/2026-11-27-type-d-design.md §4.2 and worker/src/custos.rs.
--
-- Cost of one portion (CMV of a dish), all in the ingredient's unit (kg, l or un):
--   line   = qty / (1 - waste_pct/100) × price_cents / (yield_pct/100)
--   recipe = Σ line / (portions × (1 - prep_loss_pct/100))
-- yield_pct (aproveitamento) is the usable share of what is bought (FC = 100 / yield_pct);
-- waste_pct is lost while preparing that line; prep_loss_pct is lost from the whole batch.
-- Stock is counted in purchase units at the end of the day, so the period between two counts
-- is (first count day, second count day]: actual use = opening + purchases - closing.

CREATE TABLE IF NOT EXISTS ingredients(
  id INTEGER PRIMARY KEY, restaurant_id INTEGER NOT NULL REFERENCES restaurants(id),
  name TEXT NOT NULL, unit TEXT NOT NULL CHECK(unit IN ('kg','l','un')),
  price_cents REAL NOT NULL DEFAULT 0,               -- current price per unit (R$ cents per kg, l or un)
  supplier TEXT NOT NULL DEFAULT '',
  yield_pct REAL NOT NULL DEFAULT 100 CHECK(yield_pct > 0 AND yield_pct <= 100),
  category TEXT NOT NULL DEFAULT 'food' CHECK(category IN ('food','drink','packaging')),
  updated_at INTEGER NOT NULL DEFAULT 0);
CREATE INDEX IF NOT EXISTS ingredients_r ON ingredients(restaurant_id, name);

-- Price history. qty > 0: a purchase (it also counts as stock coming in between two counts).
-- source: manual (typed), lista (pasted price list), compra (purchase), demo (demo estimate).
CREATE TABLE IF NOT EXISTS ingredient_prices(
  id INTEGER PRIMARY KEY, restaurant_id INTEGER NOT NULL, ingredient_id INTEGER NOT NULL REFERENCES ingredients(id) ON DELETE CASCADE,
  day INTEGER NOT NULL, price_cents REAL NOT NULL, qty REAL, source TEXT NOT NULL DEFAULT 'manual', created_at INTEGER NOT NULL DEFAULT 0);
CREATE INDEX IF NOT EXISTS ingredient_prices_r ON ingredient_prices(restaurant_id, ingredient_id, day);

-- One recipe per dish (the dish is the recipe's identity). portions: how many portions one batch yields.
CREATE TABLE IF NOT EXISTS recipes(
  dish_id INTEGER PRIMARY KEY REFERENCES dishes(id) ON DELETE CASCADE, restaurant_id INTEGER NOT NULL,
  portions REAL NOT NULL DEFAULT 1 CHECK(portions > 0),
  prep_loss_pct REAL NOT NULL DEFAULT 0 CHECK(prep_loss_pct >= 0 AND prep_loss_pct < 100),
  updated_at INTEGER NOT NULL DEFAULT 0);
CREATE INDEX IF NOT EXISTS recipes_r ON recipes(restaurant_id);
-- Net quantity of an ingredient in one batch, in the ingredient's unit (dish_id = the recipe).
CREATE TABLE IF NOT EXISTS recipe_items(
  dish_id INTEGER NOT NULL REFERENCES recipes(dish_id) ON DELETE CASCADE,
  ingredient_id INTEGER NOT NULL REFERENCES ingredients(id),
  qty REAL NOT NULL CHECK(qty > 0), waste_pct REAL NOT NULL DEFAULT 0 CHECK(waste_pct >= 0 AND waste_pct < 100),
  position INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY(dish_id, ingredient_id)) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS recipe_items_i ON recipe_items(ingredient_id);

-- Stock counts (contagem), in the ingredient's unit, taken at the end of `day`.
CREATE TABLE IF NOT EXISTS stock_counts(
  restaurant_id INTEGER NOT NULL, ingredient_id INTEGER NOT NULL REFERENCES ingredients(id) ON DELETE CASCADE,
  day INTEGER NOT NULL, qty REAL NOT NULL CHECK(qty >= 0), source TEXT NOT NULL DEFAULT 'manual', created_at INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY(restaurant_id, day, ingredient_id)) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS stock_counts_i ON stock_counts(restaurant_id, ingredient_id, day);

-- ---------- Casa Oliva demo (restaurant 1): DEMO ESTIMATES, not supplier prices ----------
-- Retail/wholesale estimates for São Paulo, November 2026, for the 13 dishes of the demo menu
-- (drinks included). The Custos page labels them "estimativas de demonstração" while any
-- price with source 'demo' exists. Replace with real prices (bulk paste) before use.
""")
for n, (name, unit, price, yld, cat, trend) in enumerate(ING, 1):
    w(f"INSERT OR IGNORE INTO ingredients(id,restaurant_id,name,unit,price_cents,supplier,yield_pct,category,updated_at) "
      f"SELECT {n},1,{sq(name)},'{unit}',{round(price*100, 2)},'Estimativa demo',{yld},'{cat}',0 WHERE EXISTS(SELECT 1 FROM restaurants WHERE id=1 AND slug='casa-oliva');")
w("")
w("-- six monthly price points per ingredient (150 days ago .. 10 days ago), the last one = current price")
for n, (name, unit, price, yld, cat, trend) in enumerate(ING, 1):
    base = price / (1 + trend)
    pts = []
    for k in range(6):  # k=0: 150 days ago, k=5: 10 days ago
        f = k / 5
        wob = [0, 0.015, -0.01, 0.02, -0.005, 0][k] if abs(trend) > 0.001 else 0
        v = price if k == 5 else base + (price - base) * f + price * wob
        days_ago = 150 - 30 * k if k < 5 else 10
        pts.append(f"({n},1,{TODAY}-{days_ago},{round(v*100, 2)},NULL,'demo',0)")
    w("INSERT INTO ingredient_prices(ingredient_id,restaurant_id,day,price_cents,qty,source,created_at) SELECT * FROM (VALUES "
      + ",".join(pts) + f") WHERE EXISTS(SELECT 1 FROM ingredients WHERE id={n} AND restaurant_id=1) AND NOT EXISTS(SELECT 1 FROM ingredient_prices WHERE ingredient_id={n});")
w("")
w("-- fichas técnicas of the 13 dishes (dish ids 1-13 are Casa Oliva's menu)")
for d, (portions, loss, items) in REC.items():
    w(f"INSERT OR IGNORE INTO recipes(dish_id,restaurant_id,portions,prep_loss_pct,updated_at) SELECT {d},1,{portions},{loss},0 "
      f"WHERE EXISTS(SELECT 1 FROM dishes WHERE id={d} AND restaurant_id=1) AND EXISTS(SELECT 1 FROM ingredients WHERE restaurant_id=1);")
    for pos, (ing, qty, waste) in enumerate(items):
        w(f"INSERT OR IGNORE INTO recipe_items(dish_id,ingredient_id,qty,waste_pct,position) SELECT {d},{IDX[ing]},{qty},{waste},{pos} "
          f"WHERE EXISTS(SELECT 1 FROM recipes WHERE dish_id={d}) AND EXISTS(SELECT 1 FROM ingredients WHERE id={IDX[ing]} AND restaurant_id=1);")
w("")
THEO = """WITH sl AS (SELECT dish_id, qty, check_key, CASE source WHEN 'A' THEN 1 WHEN 'C' THEN 2 ELSE 3 END AS p
            FROM sale_lines WHERE restaurant_id = 1 AND cancelled = 0 AND dish_id IS NOT NULL
              AND local_day > %(T)s - 8 AND local_day <= %(T)s - 1),
     m AS (SELECT sl.*, MAX(p) OVER (PARTITION BY check_key) AS mp FROM sl),
     sold AS (SELECT dish_id, SUM(qty) AS q FROM m WHERE p = mp GROUP BY dish_id),
     th AS (SELECT ri.ingredient_id AS id, i.name AS name, i.price_cents AS price,
                   SUM(sold.q * ri.qty / (1 - ri.waste_pct / 100.0) / (i.yield_pct / 100.0) / (r.portions * (1 - r.prep_loss_pct / 100.0))) AS t
            FROM recipes r JOIN recipe_items ri ON ri.dish_id = r.dish_id JOIN ingredients i ON i.id = ri.ingredient_id
            JOIN sold ON sold.dish_id = r.dish_id WHERE r.restaurant_id = 1 GROUP BY ri.ingredient_id),
     d AS (SELECT th.*, ROW_NUMBER() OVER (ORDER BY t * price DESC) AS rk FROM th WHERE t > 0)
""" % {"T": TODAY}
w("""-- BEGIN DEMO STOCK (also run by tests/load-fixture.sh after loading demo activity)
-- Two stock counts of the 15 costliest ingredients ("itens A"), 8 days ago and yesterday, and one
-- purchase of each in between, built from what the demo restaurant sold that week so the
-- Estoque tab shows a believable variance: most within 3%, picanha +12%, wine +22%,
-- batata -8%. Demo estimates only (source 'demo').
DELETE FROM stock_counts WHERE restaurant_id = 1 AND source = 'demo';
DELETE FROM ingredient_prices WHERE restaurant_id = 1 AND source = 'demo' AND qty IS NOT NULL;""")
w("INSERT OR REPLACE INTO stock_counts(restaurant_id, ingredient_id, day, qty, source, created_at)\n" + THEO +
  "SELECT 1, id, %s - 8, round(t * 0.6 + 0.5, 3), 'demo', 0 FROM d WHERE rk <= 15;" % TODAY)
w("INSERT INTO ingredient_prices(ingredient_id, restaurant_id, day, price_cents, qty, source, created_at)\n" + THEO +
  "SELECT id, 1, %s - 4, price, round(t * 0.9, 3), 'demo', 0 FROM d WHERE rk <= 15;" % TODAY)
w("INSERT OR REPLACE INTO stock_counts(restaurant_id, ingredient_id, day, qty, source, created_at)\n" + THEO +
  """SELECT 1, id, %s - 1,
       round(max(0, round(t * 0.6 + 0.5, 3) + round(t * 0.9, 3) - t * (1 + CASE name
           WHEN 'Picanha maturada' THEN 0.12 WHEN 'Vinho tinto Malbec (garrafa 750 ml)' THEN 0.22 WHEN 'Batata' THEN -0.08
           ELSE ((id * 37) %% 7 - 3) / 100.0 END)), 3), 'demo', 0
FROM d WHERE rk <= 15;""" % TODAY)
w("-- END DEMO STOCK")
sys.stdout.write("\n".join(out) + "\n")
