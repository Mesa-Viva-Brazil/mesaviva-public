-- Type D 4.3: taxes and fees ESTIMATES (planning only, not tax advice). See
-- docs/superpowers/specs/2026-11-27-type-d-design.md §4.3, worker/src/impostos.rs and the formula
-- in core/src/tax.rs. Mesa Viva works beside the till: no fiscal receipts, no payments.
-- Rates are basis points (1 bp = 0,01%: 1070 = 10,70%); money is cents.

-- One row per restaurant. Missing row: impostos.rs uses the same defaults as the column defaults
-- below and says they are not confirmed.
CREATE TABLE IF NOT EXISTS tax_settings(
  restaurant_id INTEGER PRIMARY KEY REFERENCES restaurants(id) ON DELETE CASCADE,
  -- simples_anexo1: Simples Nacional Anexo I (comércio), the usual case for restaurants.
  -- manual: an effective rate typed by the owner (MEI, Lucro Presumido, Anexo III/V, other).
  regime TEXT NOT NULL DEFAULT 'simples_anexo1' CHECK(regime IN ('simples_anexo1','manual')),
  manual_rate_bp INTEGER,
  -- RBT12 (gross revenue of the 12 months before the month) as the accountant/PGDAS-D gives it.
  -- NULL: computed from the ledger (r_day), with the start-of-activity rule under 12 months.
  rbt12_override_cents INTEGER,
  -- Taxa de serviço on salão bills (Lei 13.419/2017: it belongs to the staff, it is not revenue).
  -- service_retain_bp: share kept by the house to cover payroll charges (up to 20% in the Simples,
  -- 33% otherwise). 0 = passed fully to the staff.
  service_bp INTEGER NOT NULL DEFAULT 1000,
  service_retain_bp INTEGER NOT NULL DEFAULT 0,
  -- Card machine (maquininha) and Pix fees, and the payment mix of what goes through the till
  -- (salão + balcão + service charge; cash is the rest).
  credit_bp INTEGER NOT NULL DEFAULT 349,
  debit_bp INTEGER NOT NULL DEFAULT 139,
  pix_bp INTEGER NOT NULL DEFAULT 0,
  mix_credit_bp INTEGER NOT NULL DEFAULT 4500,
  mix_debit_bp INTEGER NOT NULL DEFAULT 2500,
  mix_pix_bp INTEGER NOT NULL DEFAULT 2000,
  -- iFood: commission (Básico ~12%, Entrega ~23%) + online payment fee + monthly plan fee.
  ifood_commission_bp INTEGER NOT NULL DEFAULT 1200,
  ifood_payment_bp INTEGER NOT NULL DEFAULT 320,
  ifood_monthly_cents INTEGER NOT NULL DEFAULT 0,
  -- Any other fixed monthly channel cost (machine rent, another marketplace's plan).
  other_monthly_cents INTEGER NOT NULL DEFAULT 0,
  -- 1: seeded demo values nobody has confirmed yet (the page says so until the owner saves).
  demo INTEGER NOT NULL DEFAULT 0,
  updated_at INTEGER NOT NULL DEFAULT 0);

-- Versioned tax tables, so a rule change (the 2027 reform, LC 214/2025) is a data change.
-- valid_from / valid_to are local days (days since 1970-01-01, Brasília). The worker picks the
-- rows valid on the first day of the month; with none it uses the latest table and says so.
CREATE TABLE IF NOT EXISTS tax_rules(
  regime TEXT NOT NULL, faixa INTEGER NOT NULL,
  upto_cents INTEGER NOT NULL, nominal_bp INTEGER NOT NULL, deduction_cents INTEGER NOT NULL,
  valid_from INTEGER NOT NULL, valid_to INTEGER,
  source TEXT NOT NULL,
  PRIMARY KEY(regime, valid_from, faixa)) WITHOUT ROWID;

-- Simples Nacional Anexo I (Comércio), LC 123/2006 as amended by LC 155/2016, in force
-- 2018-01-01 (day 17532) and unchanged through 2026-12-31 (day 20818).
-- https://www.planalto.gov.br/ccivil_03/leis/lcp/lcp155.htm (Anexo I)
INSERT OR REPLACE INTO tax_rules(regime, faixa, upto_cents, nominal_bp, deduction_cents, valid_from, valid_to, source) VALUES
  ('simples_anexo1', 1,  18000000,  400,        0, 17532, 20818, 'LC 155/2016, Anexo I'),
  ('simples_anexo1', 2,  36000000,  730,   594000, 17532, 20818, 'LC 155/2016, Anexo I'),
  ('simples_anexo1', 3,  72000000,  950,  1386000, 17532, 20818, 'LC 155/2016, Anexo I'),
  ('simples_anexo1', 4, 180000000, 1070,  2250000, 17532, 20818, 'LC 155/2016, Anexo I'),
  ('simples_anexo1', 5, 360000000, 1430,  8730000, 17532, 20818, 'LC 155/2016, Anexo I'),
  ('simples_anexo1', 6, 480000000, 1900, 37800000, 17532, 20818, 'LC 155/2016, Anexo I');

-- Demo values for Casa Oliva (labelled on the page as demo values to confirm): Simples Anexo I,
-- 10% service charge passed fully to the staff, typical maquininha rates (credit 3,49%, debit
-- 1,39%, Pix 0,49%), iFood Básico 12% + 3,2% online payment + R$ 130/month, and an RBT12 of
-- R$ 3,4 mi as an accountant would give it (the demo ledger holds only the last 28 days, about
-- R$ 350 mil a month).
INSERT OR IGNORE INTO tax_settings(restaurant_id, regime, rbt12_override_cents, service_bp, service_retain_bp, credit_bp, debit_bp, pix_bp,
  mix_credit_bp, mix_debit_bp, mix_pix_bp, ifood_commission_bp, ifood_payment_bp, ifood_monthly_cents, other_monthly_cents, demo, updated_at)
SELECT id, 'simples_anexo1', 340000000, 1000, 0, 349, 139, 49, 4500, 2500, 2000, 1200, 320, 13000, 0, 1, 0
FROM restaurants WHERE slug = 'casa-oliva';
