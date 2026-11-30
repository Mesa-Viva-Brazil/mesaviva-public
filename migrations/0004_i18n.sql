-- Diner menu in English and Spanish (Portuguese stays in `dishes`; missing rows fall back to it).
-- Categories are translated in code (worker/src/i18n.rs); analytics keep using the Portuguese values.
CREATE TABLE IF NOT EXISTS dish_i18n(
  dish_id INTEGER, lang TEXT, name TEXT, description TEXT, portion TEXT,
  PRIMARY KEY(dish_id, lang));
-- Seed: the 13 demo dishes shared by the four Casa Oliva restaurants. Matched by slug AND the
-- seeded Portuguese name, so a dish the owner renamed keeps showing its own (Portuguese) text.
WITH t(slug, pt, lang, name, description, portion) AS (VALUES
  ('frango-assado','Frango assado com legumes','en','Roast chicken with vegetables','Whole roast chicken with potatoes, carrots, broccoli, mushrooms and peas.','Serves 2 · 28 cm'),
  ('frango-assado','Frango assado com legumes','es','Pollo asado con verduras','Pollo entero asado con papas, zanahoria, brócoli, champiñones y arvejas.','Para 2 · 28 cm'),
  ('file-parmegiana','Filé de frango à parmegiana','en','Chicken parmigiana','Breaded chicken breast, house tomato sauce and melted mozzarella. Served with rice and fries.','Serves 1'),
  ('file-parmegiana','Filé de frango à parmegiana','es','Pollo a la parmesana','Filete de pollo empanizado, salsa de tomate de la casa y mozzarella gratinada. Con arroz y papas fritas.','Para 1'),
  ('risoto-funghi','Risoto de funghi','en','Wild mushroom risotto','Arborio rice, dried porcini and shiitake, finished with 12-month aged parmesan.','Serves 1'),
  ('risoto-funghi','Risoto de funghi','es','Risotto de hongos','Arroz arborio, hongos porcini secos y shiitake, terminado con parmesano curado 12 meses.','Para 1'),
  ('polvo-grelhado','Polvo grelhado','en','Grilled octopus','Charcoal-grilled tentacles, smashed roast potatoes, garlic olive oil and paprika.','Serves 1'),
  ('polvo-grelhado','Polvo grelhado','es','Pulpo a la parrilla','Tentáculos a las brasas, papas aplastadas al horno, aceite de oliva al ajo y pimentón.','Para 1'),
  ('picanha','Picanha na chapa','en','Griddled picanha','Aged picanha (top sirloin cap), butter-toasted farofa, tomato and onion vinaigrette, and biro-biro rice.','Serves 2'),
  ('picanha','Picanha na chapa','es','Picanha a la plancha','Picanha (tapa de cuadril) madurada, farofa a la mantequilla, salsa criolla y arroz biro-biro.','Para 2'),
  ('bolo-cenoura','Bolo de cenoura inteiro','en','Whole carrot cake','Fluffy Brazilian carrot cake topped with dark chocolate. Perfect for a celebration at the table.','8 slices · 22 cm'),
  ('bolo-cenoura','Bolo de cenoura inteiro','es','Torta de zanahoria entera','Esponjosa torta de zanahoria con cobertura de chocolate semiamargo. Ideal para celebrar en la mesa.','8 porciones · 22 cm'),
  ('bolo-morango','Bolo de morango com chocolate','en','Strawberry chocolate cake','Chocolate sponge, vanilla cream and fresh strawberries. Made for sharing with the whole table.','10 slices · 24 cm'),
  ('bolo-morango','Bolo de morango com chocolate','es','Torta de fresas y chocolate','Bizcocho de chocolate, crema de vainilla y fresas frescas. Para toda la mesa.','10 porciones · 24 cm'),
  ('croissant','Croissant de manteiga','en','Butter croissant','Flaky pastry made with French butter, baked to order. Served with house-made jam.','1 piece · 20 cm'),
  ('croissant','Croissant de manteiga','es','Croissant de mantequilla','Masa hojaldrada con mantequilla francesa, horneada al momento. Con mermelada de la casa.','1 unidad · 20 cm'),
  ('pudim','Pudim de leite','en','Brazilian milk flan','Condensed milk flan with caramel sauce.','1 slice'),
  ('pudim','Pudim de leite','es','Flan de leche','Flan de leche condensada con salsa de caramelo.','1 porción'),
  ('petit-gateau','Petit gâteau','en','Chocolate lava cake','Warm chocolate cake with a molten center and vanilla ice cream.','Serves 1'),
  ('petit-gateau','Petit gâteau','es','Volcán de chocolate','Bizcocho tibio de chocolate con centro cremoso y helado de crema.','Para 1'),
  ('limonada','Limonada siciliana','en','Sicilian lemonade','Sicilian lemon, fresh mint and sparkling water.','400 ml'),
  ('limonada','Limonada siciliana','es','Limonada siciliana','Limón siciliano, menta fresca y agua con gas.','400 ml'),
  ('vinho-tinto','Taça de vinho tinto','en','Glass of red wine','House selection, Malbec.','150 ml'),
  ('vinho-tinto','Taça de vinho tinto','es','Copa de vino tinto','Selección de la casa, uva Malbec.','150 ml'),
  ('espresso','Café espresso','en','Espresso','Specialty beans from southern Minas Gerais.','50 ml'),
  ('espresso','Café espresso','es','Café espresso','Granos de especialidad del sur de Minas Gerais.','50 ml'))
INSERT OR REPLACE INTO dish_i18n(dish_id, lang, name, description, portion)
SELECT d.id, t.lang, t.name, t.description, t.portion
FROM t JOIN dishes d ON d.slug = t.slug AND d.name = t.pt
JOIN restaurants r ON r.id = d.restaurant_id AND r.slug LIKE 'casa-oliva%';
