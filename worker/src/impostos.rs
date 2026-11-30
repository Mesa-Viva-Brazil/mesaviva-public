//! Owner's "Impostos e taxas" page (`/admin/<slug>/impostos`, Type D 4.3): a month's Simples
//! Nacional DAS, card/Pix/iFood fees, the service charge kept out of revenue and the estimated net
//! revenue, from the ledger rollups (r_day). ESTIMATES for planning only: every view says
//! "Estimativa. Confirme com seu contador." The maths lives in core/src/tax.rs (native tests);
//! the settings and the versioned Anexo I table in migrations/0012_taxes.sql.
//!
//! Routes (lib.rs):
//!   GET  /admin/<slug>/impostos?mes=YYYY-MM          the page
//!   POST /admin/<slug>/impostos/config               the settings form (redirects back)
//!   GET  /api/admin/<slug>/impostos/estimate.json    the same numbers as JSON (?mes=YYYY-MM)
//!
//! Sources (also in the page footnote):
//!   Anexo I (LC 155/2016):        https://www.planalto.gov.br/ccivil_03/leis/lcp/lcp155.htm
//!   RBT12, formula, new companies: https://www.planalto.gov.br/ccivil_03/leis/lcp/lcp123.htm (art. 18)
//!   Taxa de serviço:              https://www.planalto.gov.br/ccivil_03/_ato2015-2018/2017/lei/l13419.htm

use crate::pages::{back_link, layout_with, leaf, logout_form, settings, urlenc};
use crate::{auth::Role, db, i18n::Lang, ledger, q, App};
use maud::{html, Markup};
use mesaviva_core::tax::{self, Bracket, Channels, FeeBreakdown, Fees, Rbt12Basis};
use mesaviva_core::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use worker::{D1Database, Request, Response, Result};

const MONTHS: [&str; 12] = ["Janeiro", "Fevereiro", "Março", "Abril", "Maio", "Junho", "Julho", "Agosto", "Setembro", "Outubro", "Novembro", "Dezembro"];
const MONTHS_LC: [&str; 12] = ["janeiro", "fevereiro", "março", "abril", "maio", "junho", "julho", "agosto", "setembro", "outubro", "novembro", "dezembro"];
pub const DISCLAIMER: &str = "Estimativa para planejamento. Não é orientação tributária: confirme com seu contador.";
const SRC_ANEXO: &str = "https://www.planalto.gov.br/ccivil_03/leis/lcp/lcp155.htm";
const SRC_LC123: &str = "https://www.planalto.gov.br/ccivil_03/leis/lcp/lcp123.htm";
const SRC_GORJETA: &str = "https://www.planalto.gov.br/ccivil_03/_ato2015-2018/2017/lei/l13419.htm";

// ---------- CMV from 4.2 (recipe costing) ----------

/// The month's CMV in cents, from the fichas técnicas (`custos::cmv_for_month`). None until the
/// costed dishes cover the month's sales; the page then says the gross margin appears later.
async fn cmv_for_month(db: &D1Database, rid: i64, from: i64, to: i64) -> Result<Option<i64>> {
    crate::custos::cmv_for_month(db, rid, from, to).await
}

// ---------- settings ----------

#[derive(Clone, Debug, Serialize)]
pub struct Settings {
    pub regime: String,
    pub manual_rate_bp: Option<i64>,
    pub rbt12_override_cents: Option<i64>,
    #[serde(skip)]
    pub fees: Fees,
    /// Seeded demo values nobody confirmed (or no row yet: the defaults).
    pub demo: bool,
    pub saved: bool,
}

impl Default for Settings {
    /// Same values as the column defaults in migrations/0012_taxes.sql.
    fn default() -> Self {
        Settings {
            regime: "simples_anexo1".into(),
            manual_rate_bp: None,
            rbt12_override_cents: None,
            fees: Fees {
                service_bp: 1000, service_retain_bp: 0,
                credit_bp: 349, debit_bp: 139, pix_bp: 0,
                mix_credit_bp: 4500, mix_debit_bp: 2500, mix_pix_bp: 2000,
                ifood_commission_bp: 1200, ifood_payment_bp: 320, ifood_monthly_cents: 0, other_monthly_cents: 0,
            },
            demo: true,
            saved: false,
        }
    }
}

#[derive(Deserialize)]
struct SettingsRow {
    regime: String,
    manual_rate_bp: Option<i64>,
    rbt12_override_cents: Option<i64>,
    service_bp: i64,
    service_retain_bp: i64,
    credit_bp: i64,
    debit_bp: i64,
    pix_bp: i64,
    mix_credit_bp: i64,
    mix_debit_bp: i64,
    mix_pix_bp: i64,
    ifood_commission_bp: i64,
    ifood_payment_bp: i64,
    ifood_monthly_cents: i64,
    other_monthly_cents: i64,
    demo: i64,
}

impl From<SettingsRow> for Settings {
    fn from(r: SettingsRow) -> Self {
        Settings {
            regime: r.regime,
            manual_rate_bp: r.manual_rate_bp,
            rbt12_override_cents: r.rbt12_override_cents,
            fees: Fees {
                service_bp: r.service_bp, service_retain_bp: r.service_retain_bp,
                credit_bp: r.credit_bp, debit_bp: r.debit_bp, pix_bp: r.pix_bp,
                mix_credit_bp: r.mix_credit_bp, mix_debit_bp: r.mix_debit_bp, mix_pix_bp: r.mix_pix_bp,
                ifood_commission_bp: r.ifood_commission_bp, ifood_payment_bp: r.ifood_payment_bp,
                ifood_monthly_cents: r.ifood_monthly_cents, other_monthly_cents: r.other_monthly_cents,
            },
            demo: r.demo != 0,
            saved: true,
        }
    }
}

// ---------- the estimate ----------

#[derive(Clone, Debug, Serialize, Default)]
pub struct Estimate {
    pub mes: String,
    pub from: String,
    pub to: String,
    /// The month is still running (numbers up to `to`).
    pub partial: bool,
    pub salao_cents: i64,
    pub balcao_cents: i64,
    pub ifood_cents: i64,
    pub gross_cents: i64,
    pub regime: String,
    pub rbt12_cents: i64,
    /// override | full | proportional | first_month | none
    pub rbt12_basis: String,
    pub rbt12_months: usize,
    /// Monthly gross of the months behind the RBT12 (oldest first): "YYYY-MM", cents.
    pub prior_months: Vec<(String, i64)>,
    pub faixa: Option<u8>,
    pub nominal_bp: Option<i64>,
    pub deduction_cents: Option<i64>,
    pub bracket_from_cents: Option<i64>,
    pub bracket_upto_cents: Option<i64>,
    pub effective_rate: Option<f64>,
    pub manual_rate_bp: Option<i64>,
    /// None: cannot estimate (no sales history, above the Simples ceiling, no manual rate).
    pub das_cents: Option<i64>,
    pub over_limit: bool,
    pub over_sublimit: bool,
    /// false: no table is registered for this month, the latest one was used.
    pub rules_current: bool,
    pub service_collected_cents: i64,
    pub service_staff_cents: i64,
    pub service_retained_cents: i64,
    pub till_base_cents: i64,
    pub credit_cents: i64,
    pub debit_cents: i64,
    pub pix_cents: i64,
    pub cards_cents: i64,
    pub ifood_commission_cents: i64,
    pub ifood_payment_cents: i64,
    pub ifood_monthly_cents: i64,
    pub ifood_fees_cents: i64,
    pub other_monthly_cents: i64,
    pub fees_cents: i64,
    pub net_cents: Option<i64>,
    pub cmv_cents: Option<i64>,
    pub margin_cents: Option<i64>,
    pub demo: bool,
    pub disclaimer: &'static str,
    #[serde(skip)]
    pub settings: Option<Settings>,
}

/// "2026-11" -> (first local day, last local day, year, month). Default: this month.
fn month_range(mes: Option<&String>, today: i64) -> (i64, i64, i64, u32) {
    let (ty, tm, _) = civil_from_days(today);
    let (y, m) = mes
        .and_then(|s| s.split_once('-'))
        .and_then(|(y, m)| Some((y.parse::<i64>().ok()?, m.parse::<u32>().ok()?)))
        .filter(|(y, m)| (2018..=2100).contains(y) && (1..=12).contains(m))
        .filter(|(y, m)| days_from_civil(*y, *m, 1) <= today)
        .unwrap_or((ty, tm));
    (days_from_civil(y, m, 1), next_month_first(y, m) - 1, y, m)
}

fn next_month_first(y: i64, m: u32) -> i64 {
    if m == 12 { days_from_civil(y + 1, 1, 1) } else { days_from_civil(y, m + 1, 1) }
}

fn add_months(y: i64, m: u32, k: i64) -> (i64, u32) {
    let t = y * 12 + (m as i64 - 1) + k;
    (t.div_euclid(12), (t.rem_euclid(12) + 1) as u32)
}

fn ym(y: i64, m: u32) -> String {
    format!("{y:04}-{m:02}")
}

pub async fn estimate(db: &D1Database, rid: i64, mes: Option<&String>, today: i64) -> Result<Estimate> {
    let (first, last, y, mo) = month_range(mes, today);
    let to = last.min(today);
    let (wy, wm) = add_months(y, mo, -12);
    let window_from = days_from_civil(wy, wm, 1);
    ledger::refresh(db, rid).await?;
    #[derive(Deserialize)]
    struct R {
        local_day: i64,
        channel: String,
        rev: f64,
    }
    #[derive(Deserialize)]
    struct Rule {
        faixa: i64,
        upto_cents: i64,
        nominal_bp: i64,
        deduction_cents: i64,
        valid_from: i64,
        valid_to: Option<i64>,
    }
    let res = db::batch(db, vec![
        // 12 months before + this month, per day and channel (about 1 500 rows a year: 365 days × 2 meals × 2 channels)
        q!(db, "SELECT local_day, channel, SUM(revenue_cents) AS rev FROM r_day
                WHERE restaurant_id = ?1 AND local_day BETWEEN ?2 AND ?3 GROUP BY local_day, channel", rid, window_from, to)?,
        q!(db, "SELECT faixa, upto_cents, nominal_bp, deduction_cents, valid_from, valid_to FROM tax_rules WHERE regime = 'simples_anexo1'")?,
        q!(db, "SELECT regime, manual_rate_bp, rbt12_override_cents, service_bp, service_retain_bp, credit_bp, debit_bp, pix_bp,
                mix_credit_bp, mix_debit_bp, mix_pix_bp, ifood_commission_bp, ifood_payment_bp, ifood_monthly_cents, other_monthly_cents, demo
                FROM tax_settings WHERE restaurant_id = ?1", rid)?,
    ]).await?;
    let st: Settings = res[2].results::<SettingsRow>()?.into_iter().next().map(Settings::from).unwrap_or_default();
    // monthly gross before this month (index 0 = 12 months ago) and this month by channel
    let mut months = [0i64; 12];
    let mut ch = Channels::default();
    for r in res[0].results::<R>()? {
        let v = r.rev.round() as i64;
        if r.local_day >= first {
            match r.channel.as_str() {
                "ifood" => ch.ifood += v,
                "balcao" => ch.balcao += v,
                _ => ch.salao += v,
            }
        } else {
            let (ry, rm, _) = civil_from_days(r.local_day);
            let k = (ry * 12 + rm as i64) - (wy * 12 + wm as i64);
            if (0..12).contains(&k) {
                months[k as usize] += v;
            }
        }
    }
    // months of activity: from the first month with sales in the window
    let start = months.iter().position(|v| *v > 0).unwrap_or(12);
    let prior = &months[start..];
    let gross = ch.gross();
    let (rbt12, basis) = tax::rbt12(prior, gross, st.rbt12_override_cents);
    // the Anexo I rows valid on the month's first day; none (e.g. 2027, not registered yet): the latest table
    let rules: Vec<Rule> = res[1].results()?;
    let valid: Vec<&Rule> = rules.iter().filter(|r| r.valid_from <= first && r.valid_to.map_or(true, |t| first <= t)).collect();
    let rules_current = !valid.is_empty() || rules.is_empty();
    let chosen: Vec<&Rule> = if !valid.is_empty() {
        valid
    } else {
        let latest = rules.iter().map(|r| r.valid_from).max().unwrap_or(0);
        rules.iter().filter(|r| r.valid_from == latest).collect()
    };
    let mut table: Vec<Bracket> = chosen.iter().map(|r| Bracket { faixa: r.faixa as u8, upto_cents: r.upto_cents, nominal_bp: r.nominal_bp, deduction_cents: r.deduction_cents }).collect();
    table.sort_by_key(|b| b.upto_cents);
    if table.is_empty() {
        table = tax::ANEXO_I_LC155.to_vec();
    }
    let fb: FeeBreakdown = tax::fees(&ch, &st.fees);
    let mut e = Estimate {
        mes: ym(y, mo),
        from: ymd(first),
        to: ymd(to),
        partial: to < last,
        salao_cents: ch.salao,
        balcao_cents: ch.balcao,
        ifood_cents: ch.ifood,
        gross_cents: gross,
        regime: st.regime.clone(),
        rbt12_cents: rbt12,
        rbt12_basis: match basis {
            Rbt12Basis::Override => "override",
            Rbt12Basis::Full => "full",
            Rbt12Basis::Proportional { .. } => "proportional",
            Rbt12Basis::FirstMonth => "first_month",
            Rbt12Basis::None => "none",
        }
        .into(),
        rbt12_months: match basis {
            Rbt12Basis::Full => 12,
            Rbt12Basis::Proportional { months } => months,
            _ => 0,
        },
        prior_months: prior.iter().enumerate().map(|(i, v)| {
            let (py, pm) = add_months(wy, wm, (start + i) as i64);
            (ym(py, pm), *v)
        }).collect(),
        rules_current,
        service_collected_cents: fb.service_collected,
        service_staff_cents: fb.service_staff,
        service_retained_cents: fb.service_retained,
        till_base_cents: fb.till_base,
        credit_cents: fb.credit,
        debit_cents: fb.debit,
        pix_cents: fb.pix,
        cards_cents: fb.cards(),
        ifood_commission_cents: fb.ifood_commission,
        ifood_payment_cents: fb.ifood_payment,
        ifood_monthly_cents: fb.ifood_monthly,
        ifood_fees_cents: fb.ifood(),
        other_monthly_cents: fb.other_monthly,
        fees_cents: fb.total(),
        demo: st.demo,
        disclaimer: DISCLAIMER,
        ..Default::default()
    };
    if st.regime == "manual" {
        e.manual_rate_bp = st.manual_rate_bp;
        if let Some(r) = st.manual_rate_bp {
            e.effective_rate = Some(r as f64 / 10_000.0);
            e.das_cents = Some(tax::pct_of(gross, r));
        }
    } else if rbt12 > tax::SIMPLES_LIMIT_CENTS {
        e.over_limit = true;
    } else if let Some(b) = tax::bracket_for(&table, rbt12.max(1)) {
        let i = table.iter().position(|x| x.faixa == b.faixa).unwrap_or(0);
        e.faixa = Some(b.faixa);
        e.nominal_bp = Some(b.nominal_bp);
        e.deduction_cents = Some(b.deduction_cents);
        e.bracket_from_cents = Some(if i == 0 { 0 } else { table[i - 1].upto_cents + 1 });
        e.bracket_upto_cents = Some(b.upto_cents);
        if rbt12 > 0 {
            e.effective_rate = Some(tax::effective_rate(&b, rbt12));
            e.das_cents = Some(tax::das_cents(&b, rbt12, gross));
        } else if gross == 0 {
            e.das_cents = Some(0);
        }
        e.over_sublimit = rbt12 > tax::ICMS_SUBLIMIT_CENTS;
    }
    e.net_cents = e.das_cents.map(|d| gross - d - e.fees_cents);
    e.cmv_cents = cmv_for_month(db, rid, first, to).await?;
    e.margin_cents = match (e.net_cents, e.cmv_cents) {
        (Some(n), Some(c)) => Some(n - c),
        _ => None,
    };
    e.settings = Some(st);
    Ok(e)
}

// ---------- formatting ----------

/// 1070 bp -> "10,70%"; trailing zeros kept to two decimals.
fn bp_pct(bp: i64) -> String {
    format!("{},{:02}%", bp / 100, (bp % 100).abs())
}

/// Fraction -> "8,83%" (two decimals, for reading; the DAS uses the exact rate).
fn rate_pct(f: f64) -> String {
    format!("{:.2}%", f * 100.0).replace('.', ",")
}

/// bp for a form field: 349 -> "3,49", 1000 -> "10", 50 -> "0,5".
fn bp_input(bp: i64) -> String {
    let s = format!("{},{:02}", bp / 100, bp % 100);
    s.trim_end_matches('0').trim_end_matches(',').to_string()
}

fn money_input(c: i64) -> String {
    brl(c).trim_start_matches("R$ ").to_string()
}

/// "R$ 1,2 mi" / "R$ 180 mil" for bracket limits in a sentence.
fn short_brl(c: i64) -> String {
    let r = c as f64 / 100.0;
    if r >= 1_000_000.0 {
        format!("R$ {} mi", trim_dec(r / 1_000_000.0))
    } else if r >= 1_000.0 {
        format!("R$ {} mil", trim_dec(r / 1_000.0))
    } else {
        brl(c)
    }
}

fn trim_dec(x: f64) -> String {
    let s = format!("{x:.2}");
    s.trim_end_matches('0').trim_end_matches('.').replace('.', ",")
}

fn month_name(mes: &str) -> String {
    match mes.split_once('-').and_then(|(y, m)| Some((y.to_string(), m.parse::<usize>().ok()?))) {
        Some((y, m)) if (1..=12).contains(&m) => format!("{}/{}", &MONTHS_LC[m - 1][..3], y),
        _ => mes.to_string(),
    }
}

// ---------- page ----------

pub async fn page(app: &App, req: &Request, slug: &str, q: &HashMap<String, String>) -> Result<Response> {
    crate::require(app, req.headers(), slug, Role::Owner).await?;
    let Some(r) = db::restaurant(&app.db, slug).await? else { return crate::text(404, "não encontrado") };
    let today = local_day(crate::now_ms());
    let e = estimate(&app.db, r.id, q.get("mes"), today).await?;
    crate::html(render(&r, &e, today, q))
}

/// GET /api/admin/<slug>/impostos/estimate.json?mes=YYYY-MM
pub async fn estimate_api(app: &App, req: &Request, slug: &str, q: &HashMap<String, String>) -> Result<Response> {
    crate::require(app, req.headers(), slug, Role::Owner).await?;
    let rid = db::restaurant_id(&app.db, slug).await?.ok_or_else(|| crate::bad("restaurant"))?;
    let e = estimate(&app.db, rid, q.get("mes"), local_day(crate::now_ms())).await?;
    Response::from_json(&e)
}

/// Money that never breaks between "R$" and the number.
fn nb(s: String) -> Markup {
    html! { span class="nw" { (s) } }
}

fn info_icon() -> Markup {
    html! { svg class="v-ico" viewBox="0 0 24 24" aria-hidden="true" { circle cx="12" cy="12" r="9" fill="none" stroke="currentColor" stroke-width="1.8" {} path d="M12 11v6m0-9.5v.01" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" {} } }
}

fn warn_icon() -> Markup {
    html! { svg class="v-ico" viewBox="0 0 24 24" aria-hidden="true" { path d="M12 4 2.8 20h18.4L12 4Zm0 6v4.5m0 3v.01" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" {} } }
}

fn render(r: &db::Restaurant, e: &Estimate, today: i64, q: &HashMap<String, String>) -> Markup {
    let st = e.settings.clone().unwrap_or_default();
    let f = &st.fees;
    let (y, mo) = e.mes.split_once('-').and_then(|(a, b)| Some((a.parse::<i64>().ok()?, b.parse::<u32>().ok()?))).unwrap_or((2026, 1));
    let (py, pm) = add_months(y, mo, -1);
    let (ny, nm) = add_months(y, mo, 1);
    let next_ok = days_from_civil(ny, nm, 1) <= today;
    let base = format!("/admin/{}/impostos", r.slug);
    let manual = e.regime == "manual";
    let cash_bp = (10_000 - f.mix_credit_bp - f.mix_debit_bp - f.mix_pix_bp).max(0);
    let to_day = parse_local_datetime(&format!("{} 12:00", e.to)).map(local_day).unwrap_or(today);
    let das_label = if manual { "Imposto estimado" } else { "DAS estimado" };
    let faixa_txt = |n: u8| format!("{n}ª faixa");
    layout_with(
        &format!("Impostos e taxas · {}", r.name),
        "page-admin page-impostos",
        html! {
            header class="top" {
                div class="top-l" { (back_link(&format!("/admin/{}", r.slug), "Painel")) div class="brand" { (leaf()) span { (r.name) " · Impostos" } } }
                nav class="range" aria-label="Mês" {
                    a class="chip" href={(base) "?mes=" (ym(py, pm))} { "‹ " (MONTHS[pm as usize - 1]) }
                    @if next_ok { a class="chip" href={(base) "?mes=" (ym(ny, nm))} { (MONTHS[nm as usize - 1]) " ›" } }
                    a class="chip" href={"/admin/" (r.slug) "/vendas?mes=" (e.mes)} { "Vendas" }
                    (settings(Lang::Pt, None))
                    (logout_form())
                }
            }
            main class="wrap admin vendas impostos" {
                h1 class="v-title" { "Impostos e taxas · " (MONTHS[mo as usize - 1]) " de " (y) }
                p class="tx-note" role="note" id="aviso" { (info_icon()) span { strong { "Estimativa. Confirme com seu contador." } " Números para planejamento: não são orientação tributária nem o valor oficial do DAS." } }
                @match q.get("ok").map(|s| s.as_str()) {
                    Some("salvo") => p class="ok" role="status" { "Configurações salvas. Os números abaixo já usam os novos valores." },
                    _ => {}
                }
                @if let Some(err) = q.get("erro") { p class="v-warn" role="alert" { (warn_icon()) (err) } }
                @if e.demo {
                    p class="tx-demo small" { "Valores de demonstração (regime, taxa de serviço, taxas da maquininha e do iFood). Troque pelos do seu contrato em " a href="#config" { "Configurações" } " e confirme o regime com seu contador." }
                }
                @if e.partial { p class="muted small" { "Mês em andamento: números até " (dm(to_day)) "." } }
                section class="kpis tx-kpis" aria-label="Resumo do mês" {
                    div class="kpi" id="k-fat" {
                        span class="k" { "Faturamento" }
                        strong { (nb(brl(e.gross_cents))) }
                        span class="s" { "Salão " (nb(brl0(e.salao_cents))) " · Balcão " (nb(brl0(e.balcao_cents))) " · iFood " (nb(brl0(e.ifood_cents))) }
                    }
                    div class="kpi" id="k-das" {
                        span class="k" { (das_label) }
                        strong { @match e.das_cents { Some(d) => (nb(brl(d))), None => "—" } }
                        span class="s" {
                            @if manual {
                                @match e.manual_rate_bp { Some(b) => { "alíquota informada " (bp_pct(b)) }, None => "informe a alíquota em Configurações" }
                            } @else if e.over_limit {
                                "RBT12 acima de R$ 4,8 mi: fora do Simples, use a alíquota manual"
                            } @else {
                                @match (e.faixa, e.effective_rate) {
                                    (Some(n), Some(rate)) => { "Simples Anexo I, " (faixa_txt(n)) " · alíquota efetiva " (rate_pct(rate)) },
                                    _ => "sem vendas para calcular o RBT12",
                                }
                            }
                        }
                    }
                    div class="kpi" id="k-taxas" {
                        span class="k" { "Taxas de cartão, Pix e iFood" }
                        strong { (nb(brl(e.fees_cents))) }
                        span class="s" { "Maquininha " (nb(brl0(e.cards_cents))) " · iFood " (nb(brl0(e.ifood_fees_cents))) @if e.other_monthly_cents > 0 { " · outras " (nb(brl0(e.other_monthly_cents))) } }
                    }
                    div class="kpi" id="k-servico" {
                        span class="k" { "Taxa de serviço" }
                        strong { (nb(brl(e.service_collected_cents))) }
                        span class="s" { "repasse à equipe " (nb(brl0(e.service_staff_cents))) " · fora do faturamento" }
                    }
                    div class="kpi tx-net" id="k-liq" {
                        span class="k" { "Receita líquida estimada" }
                        strong { @match e.net_cents { Some(n) => (nb(brl(n))), None => "—" } }
                        span class="s" { "faturamento − " (das_label) " − taxas" }
                    }
                    @if let (Some(c), Some(mg)) = (e.cmv_cents, e.margin_cents) {
                        div class="kpi" id="k-margem" {
                            span class="k" { "Margem bruta estimada" }
                            strong { (nb(brl(mg))) }
                            span class="s" { "receita líquida − CMV " (nb(brl0(c))) }
                        }
                    }
                }
                @if e.cmv_cents.is_none() {
                    p class="muted small" { "A margem bruta (receita líquida − custo das mercadorias, o CMV) aparece aqui quando as fichas técnicas dos pratos estiverem cadastradas." }
                }
                @if !e.rules_current {
                    p class="v-warn small" { (warn_icon()) "A tabela do Simples para " (y) " (reforma tributária, LC 214/2025) ainda não está cadastrada: usamos a tabela de 2018 a 2026." }
                }
                @if e.over_sublimit {
                    p class="v-warn small" { (warn_icon()) "RBT12 acima de R$ 3,6 mi: o ICMS passa a ser pago fora do DAS e não entra nesta estimativa." }
                }
                section class="panel tx-how" id="como" {
                    h2 { "Como calculamos" }
                    ol class="tx-steps" {
                        li {
                            strong { "Faturamento do mês: " (nb(brl(e.gross_cents))) "." }
                            " Tudo o que o registro de vendas juntou (caixa, iFood, pedidos do cardápio), sem a taxa de serviço."
                        }
                        @if manual {
                            li {
                                @match e.manual_rate_bp {
                                    Some(b) => { strong { "Alíquota manual: " (bp_pct(b)) "." } " Você informou a alíquota efetiva do seu regime (MEI, Lucro Presumido ou outro). " (das_label) " = " (nb(brl(e.gross_cents))) " × " (bp_pct(b)) " = " (nb(brl(e.das_cents.unwrap_or(0)))) "." },
                                    None => { strong { "Alíquota manual não informada." } " Digite a alíquota efetiva que seu contador usa, em Configurações." },
                                }
                            }
                        } @else {
                            li {
                                strong { "RBT12: " (nb(brl(e.rbt12_cents))) "." }
                                " O Simples usa o faturamento dos 12 meses anteriores ao mês. "
                                @match e.rbt12_basis.as_str() {
                                    "override" => "Você informou esse valor nas configurações.",
                                    "full" => "Somamos os 12 meses anteriores do registro de vendas.",
                                    "proportional" => { "O registro tem só " (e.rbt12_months) @if e.rbt12_months == 1 { " mês" } @else { " meses" } " antes deste (" @for (i, (mm, v)) in e.prior_months.iter().enumerate() { @if i > 0 { ", " } (month_name(mm)) " " (nb(brl0(*v))) } "). Usamos a regra de empresas com menos de 12 meses: a média desses meses × 12. Se a empresa é mais antiga, ou o primeiro mês não está completo, informe o RBT12 real em Configurações." },
                                    "first_month" => "Este é o primeiro mês com vendas registradas: usamos o faturamento do mês × 12 (regra do mês de início de atividade). Se a empresa é mais antiga, informe o RBT12 real em Configurações.",
                                    _ => "Ainda não há vendas registradas.",
                                }
                            }
                            @if let (Some(n), Some(nom), Some(ded), Some(lo), Some(hi)) = (e.faixa, e.nominal_bp, e.deduction_cents, e.bracket_from_cents, e.bracket_upto_cents) {
                                li {
                                    strong { "Faixa: " (faixa_txt(n)) " do Anexo I." }
                                    " RBT12 " @if lo == 0 { "até " (short_brl(hi)) } @else { "de " (short_brl(lo - 1)) " a " (short_brl(hi)) } ": alíquota nominal " (bp_pct(nom)) ", parcela a deduzir " (nb(brl0(ded))) "."
                                }
                                @if let (Some(rate), Some(das)) = (e.effective_rate, e.das_cents) {
                                    li {
                                        strong { "Alíquota efetiva: " (rate_pct(rate)) "." }
                                        " (RBT12 × " (bp_pct(nom)) " − " (nb(brl0(ded))) ") ÷ RBT12 = (" (nb(brl(tax::pct_of(e.rbt12_cents, nom)))) " − " (nb(brl0(ded))) ") ÷ " (nb(brl(e.rbt12_cents))) "."
                                    }
                                    li { strong { "DAS estimado: " (nb(brl(das))) "." } " " (nb(brl(e.gross_cents))) " × " (rate_pct(rate)) " (o cálculo usa a alíquota sem arredondar)." }
                                }
                            }
                            @if e.over_limit { li { strong { "RBT12 acima de R$ 4,8 milhões." } " A empresa sai do Simples Nacional. Escolha “Alíquota manual” em Configurações com a alíquota que seu contador usa." } }
                        }
                        li {
                            strong { "Taxas: " (nb(brl(e.fees_cents))) "." }
                            " Calculadas com as porcentagens das configurações:"
                            div class="scroll" tabindex="0" role="region" aria-label="Taxas do mês (role para o lado para ver todas as colunas)" {
                                table class="dt tx-fees" {
                                    thead { tr { th { "Taxa" } th { "Sobre" } th class="n" { "%" } th class="n" { "Valor" } } }
                                    tbody {
                                        tr { td { "Cartão de crédito" } td { (bp_pct(f.mix_credit_bp)) " de " (nb(brl(e.till_base_cents))) } td class="n" { (bp_pct(f.credit_bp)) } td class="n" { (nb(brl(e.credit_cents))) } }
                                        tr { td { "Cartão de débito" } td { (bp_pct(f.mix_debit_bp)) " de " (nb(brl(e.till_base_cents))) } td class="n" { (bp_pct(f.debit_bp)) } td class="n" { (nb(brl(e.debit_cents))) } }
                                        tr { td { "Pix na maquininha" } td { (bp_pct(f.mix_pix_bp)) " de " (nb(brl(e.till_base_cents))) } td class="n" { (bp_pct(f.pix_bp)) } td class="n" { (nb(brl(e.pix_cents))) } }
                                        tr { td { "Dinheiro" } td { (bp_pct(cash_bp)) " de " (nb(brl(e.till_base_cents))) } td class="n" { "0,00%" } td class="n" { (nb(brl(0))) } }
                                        tr { td { "iFood: comissão" } td { (nb(brl(e.ifood_cents))) } td class="n" { (bp_pct(f.ifood_commission_bp)) } td class="n" { (nb(brl(e.ifood_commission_cents))) } }
                                        tr { td { "iFood: pagamento online" } td { (nb(brl(e.ifood_cents))) } td class="n" { (bp_pct(f.ifood_payment_bp)) } td class="n" { (nb(brl(e.ifood_payment_cents))) } }
                                        tr { td { "iFood: mensalidade" } td { @if e.ifood_cents > 0 { "valor fixo" } @else { "sem vendas no iFood" } } td class="n" { "—" } td class="n" { (nb(brl(e.ifood_monthly_cents))) } }
                                        tr { td { "Outras taxas mensais" } td { "valor fixo" } td class="n" { "—" } td class="n" { (nb(brl(e.other_monthly_cents))) } }
                                    }
                                    tfoot { tr { th scope="row" colspan="3" { "Total" } td class="n" { strong { (nb(brl(e.fees_cents))) } } } }
                                }
                            }
                            p class="muted small" { "A maquininha cobra sobre o valor pago no caixa: salão + balcão + taxa de serviço (" (nb(brl(e.till_base_cents))) ")." }
                        }
                        li {
                            strong { "Taxa de serviço: " (nb(brl(e.service_collected_cents))) "." }
                            " " (bp_pct(f.service_bp)) " sobre o salão (" (nb(brl(e.salao_cents))) "). Pela Lei 13.419/2017 a gorjeta é da equipe e não é receita do restaurante, por isso fica fora do faturamento e do DAS."
                            @if e.service_retained_cents > 0 { " O restaurante retém " (bp_pct(f.service_retain_bp)) " (" (nb(brl(e.service_retained_cents))) ") para os encargos da folha, como a lei permite (até 20% no Simples); a equipe recebe " (nb(brl(e.service_staff_cents))) "." }
                            @else { " Repasse integral à equipe." }
                        }
                        li {
                            strong { "Receita líquida estimada: " @match e.net_cents { Some(n) => (nb(brl(n))), None => "—" } "." }
                            @if let Some(d) = e.das_cents { " " (nb(brl(e.gross_cents))) " − " (nb(brl(d))) " − " (nb(brl(e.fees_cents))) "." }
                        }
                    }
                }
                section class="panel tx-config" id="config" {
                    h2 { "Configurações" }
                    p class="muted small" { "Use as porcentagens do seu contrato com a maquininha e com o iFood, e o regime que seu contador confirmar. Use vírgula para decimais (3,49)." }
                    form method="post" action={(base) "/config"} class="tx-form" {
                        input type="hidden" name="mes" value=(e.mes);
                        fieldset {
                            legend { "Regime" }
                            label class="check" { input type="radio" name="regime" value="simples_anexo1" checked[!manual]; " Simples Nacional, Anexo I (comércio)" }
                            label class="check" { input type="radio" name="regime" value="manual" checked[manual]; " Alíquota manual (MEI, Lucro Presumido, Anexo III/V, outro)" }
                            div class="tx-grid" {
                                label { "Alíquota efetiva manual (%)" input type="text" inputmode="decimal" name="manual_rate" placeholder="ex.: 11,33" value=(st.manual_rate_bp.map(bp_input).unwrap_or_default()); }
                                label { "RBT12 informado pelo contador (R$)" input type="text" inputmode="decimal" name="rbt12" placeholder="deixe vazio para calcular" value=(st.rbt12_override_cents.map(money_input).unwrap_or_default()); }
                            }
                        }
                        fieldset {
                            legend { "Taxa de serviço" }
                            div class="tx-grid" {
                                label { "Taxa de serviço no salão (%)" input type="text" inputmode="decimal" name="service" required value=(bp_input(f.service_bp)); }
                                label { "Parte retida para encargos (% da taxa, 0 a 33)" input type="text" inputmode="decimal" name="service_retain" required value=(bp_input(f.service_retain_bp)); }
                            }
                        }
                        fieldset {
                            legend { "Maquininha e Pix" }
                            div class="tx-grid" {
                                label { "Taxa do crédito (%)" input type="text" inputmode="decimal" name="credit" required value=(bp_input(f.credit_bp)); }
                                label { "Taxa do débito (%)" input type="text" inputmode="decimal" name="debit" required value=(bp_input(f.debit_bp)); }
                                label { "Taxa do Pix (%)" input type="text" inputmode="decimal" name="pix" required value=(bp_input(f.pix_bp)); }
                                label { "Pago no crédito (% do caixa)" input type="text" inputmode="decimal" name="mix_credit" required value=(bp_input(f.mix_credit_bp)); }
                                label { "Pago no débito (% do caixa)" input type="text" inputmode="decimal" name="mix_debit" required value=(bp_input(f.mix_debit_bp)); }
                                label { "Pago no Pix (% do caixa)" input type="text" inputmode="decimal" name="mix_pix" required value=(bp_input(f.mix_pix_bp)); }
                            }
                            p class="muted small" { "O resto (" (bp_pct(cash_bp)) " hoje) é dinheiro, sem taxa." }
                        }
                        fieldset {
                            legend { "iFood e outras" }
                            div class="tx-grid" {
                                label { "Comissão do iFood (%)" input type="text" inputmode="decimal" name="ifood_commission" required value=(bp_input(f.ifood_commission_bp)); }
                                label { "Pagamento online do iFood (%)" input type="text" inputmode="decimal" name="ifood_payment" required value=(bp_input(f.ifood_payment_bp)); }
                                label { "Mensalidade do iFood (R$)" input type="text" inputmode="decimal" name="ifood_monthly" value=(money_input(f.ifood_monthly_cents)); }
                                label { "Outras taxas mensais (R$)" input type="text" inputmode="decimal" name="other_monthly" value=(money_input(f.other_monthly_cents)); }
                            }
                        }
                        button class="btn" type="submit" { "Salvar e recalcular" }
                    }
                }
                footer class="tx-foot small muted" {
                    p { (DISCLAIMER) }
                    p {
                        "Fontes: tabela do Anexo I do Simples Nacional, "
                        a href=(SRC_ANEXO) rel="noopener" { "Lei Complementar 155/2016" }
                        " (vigente de 2018 a 2026); RBT12, fórmula da alíquota efetiva e regra de início de atividade, "
                        a href=(SRC_LC123) rel="noopener" { "Lei Complementar 123/2006, art. 18" }
                        "; taxa de serviço, "
                        a href=(SRC_GORJETA) rel="noopener" { "Lei 13.419/2017" }
                        ". Taxas de cartão e do iFood variam por contrato. Segregação de bebidas monofásicas e ICMS-ST não entram nesta versão."
                    }
                }
            }
        },
        &[],
        &["/static/vendas.css", "/static/impostos.css"],
    )
}

// ---------- settings form ----------

/// "3,49" / "3.49" / "10" / "3,49%" -> basis points.
fn parse_bp(s: &str) -> Option<i64> {
    let t = s.trim().trim_end_matches('%').trim().replace(',', ".");
    if t.is_empty() {
        return None;
    }
    let v: f64 = t.parse().ok().filter(|v: &f64| v.is_finite())?;
    Some((v * 100.0).round() as i64)
}

/// "1.200.000,00" / "1200000" / "R$ 130" / "1.200" (thousands) -> cents.
fn parse_money(s: &str) -> Option<i64> {
    let t: String = s.trim().trim_start_matches("R$").chars().filter(|c| !c.is_whitespace()).collect();
    if t.is_empty() {
        return None;
    }
    let t = if t.contains(',') {
        t.replace('.', "").replace(',', ".")
    } else if t.matches('.').count() > 1 || t.rsplit_once('.').is_some_and(|(_, d)| d.len() == 3) {
        t.replace('.', "")
    } else {
        t
    };
    let v: f64 = t.parse().ok().filter(|v: &f64| v.is_finite())?;
    Some((v * 100.0).round() as i64)
}

/// POST /admin/<slug>/impostos/config (form). Invalid values: back to the page with the reason.
pub async fn save(app: &App, req: &mut Request, slug: &str) -> Result<Response> {
    crate::require(app, req.headers(), slug, Role::Owner).await?;
    let f = crate::form(&req.text().await?);
    let rid = db::restaurant_id(&app.db, slug).await?.ok_or_else(|| crate::bad("restaurant"))?;
    let mes = f.get("mes").cloned().unwrap_or_default();
    let back = |err: &str| crate::redirect(&format!("/admin/{slug}/impostos?mes={}&erro={}#config", urlenc(&mes), urlenc(err)), 303);
    let get = |k: &str| f.get(k).map(|s| s.as_str()).unwrap_or("");
    let regime = if get("regime") == "manual" { "manual" } else { "simples_anexo1" };
    let pct = |k: &str, name: &str, max: i64| -> std::result::Result<i64, String> {
        parse_bp(get(k)).filter(|v| (0..=max).contains(v)).ok_or_else(|| format!("Confira “{name}”: use um número de 0 a {} (ex.: 3,49).", max / 100))
    };
    let money = |k: &str, name: &str| -> std::result::Result<i64, String> {
        if get(k).trim().is_empty() {
            return Ok(0);
        }
        parse_money(get(k)).filter(|v| (0..100_000_000_000).contains(v)).ok_or_else(|| format!("Confira “{name}”: use um valor em reais (ex.: 130,00)."))
    };
    let parsed = (|| -> std::result::Result<_, String> {
        let manual_rate = if get("manual_rate").trim().is_empty() { None } else { Some(pct("manual_rate", "Alíquota efetiva manual", 5000)?) };
        if regime == "manual" && manual_rate.is_none() {
            return Err("Para usar a alíquota manual, digite a alíquota efetiva (ex.: 11,33).".into());
        }
        let rbt12 = if get("rbt12").trim().is_empty() { None } else { Some(money("rbt12", "RBT12 informado pelo contador")?).filter(|v| *v > 0) };
        let fees = Fees {
            service_bp: pct("service", "Taxa de serviço no salão", 3000)?,
            service_retain_bp: pct("service_retain", "Parte retida para encargos", 3300)?,
            credit_bp: pct("credit", "Taxa do crédito", 2000)?,
            debit_bp: pct("debit", "Taxa do débito", 2000)?,
            pix_bp: pct("pix", "Taxa do Pix", 2000)?,
            mix_credit_bp: pct("mix_credit", "Pago no crédito", 10_000)?,
            mix_debit_bp: pct("mix_debit", "Pago no débito", 10_000)?,
            mix_pix_bp: pct("mix_pix", "Pago no Pix", 10_000)?,
            ifood_commission_bp: pct("ifood_commission", "Comissão do iFood", 5000)?,
            ifood_payment_bp: pct("ifood_payment", "Pagamento online do iFood", 2000)?,
            ifood_monthly_cents: money("ifood_monthly", "Mensalidade do iFood")?,
            other_monthly_cents: money("other_monthly", "Outras taxas mensais")?,
        };
        if fees.mix_credit_bp + fees.mix_debit_bp + fees.mix_pix_bp > 10_000 {
            return Err("Crédito + débito + Pix passam de 100% do caixa.".into());
        }
        Ok((manual_rate, rbt12, fees))
    })();
    let (manual_rate, rbt12, x) = match parsed {
        Ok(v) => v,
        Err(e) => return back(&e),
    };
    db::run(q!(&app.db, "INSERT OR REPLACE INTO tax_settings(restaurant_id, regime, manual_rate_bp, rbt12_override_cents, service_bp, service_retain_bp,
        credit_bp, debit_bp, pix_bp, mix_credit_bp, mix_debit_bp, mix_pix_bp, ifood_commission_bp, ifood_payment_bp, ifood_monthly_cents, other_monthly_cents, demo, updated_at)
        VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, 0, ?17)",
        rid, regime, manual_rate, rbt12, x.service_bp, x.service_retain_bp, x.credit_bp, x.debit_bp, x.pix_bp,
        x.mix_credit_bp, x.mix_debit_bp, x.mix_pix_bp, x.ifood_commission_bp, x.ifood_payment_bp, x.ifood_monthly_cents, x.other_monthly_cents, crate::now_ms())).await?;
    crate::redirect(&format!("/admin/{slug}/impostos?mes={}&ok=salvo", urlenc(&mes)), 303)
}
