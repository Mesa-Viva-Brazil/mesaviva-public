//! Owner's "Vendas" page (`/admin/<slug>/vendas`) and its actions: month totals and channel split
//! from the ledger rollups, the queue of till items without a dish ("Associar"), the day list with
//! the till's close (fechamento) and the gap, the import form and the import history.

use crate::ledger::{self, Import};
use crate::pages::{back_link, layout_with, leaf, logout_form, settings, urlenc};
use crate::{auth::Role, db, i18n::Lang, App};
use maud::{html, Markup, PreEscaped};
use mesaviva_core::*;
use std::collections::HashMap;
use worker::{Request, Response, Result};

const MONTHS: [&str; 12] = ["Janeiro", "Fevereiro", "Março", "Abril", "Maio", "Junho", "Julho", "Agosto", "Setembro", "Outubro", "Novembro", "Dezembro"];
const WEEKDAYS: [&str; 7] = ["Dom", "Seg", "Ter", "Qua", "Qui", "Sex", "Sáb"];
/// The day matches the till when the gap is within this share (design: reconcile within 1%).
const MATCH_PCT: f64 = 1.0;

/// "2026-11" -> (first local day, last local day, year, month). Default: this month.
fn month_range(mes: Option<&String>) -> (i64, i64, i64, u32) {
    let today = local_day(crate::now_ms());
    let (ty, tm, _) = civil_from_days(today);
    let (y, m) = mes
        .and_then(|s| s.split_once('-'))
        .and_then(|(y, m)| Some((y.parse::<i64>().ok()?, m.parse::<u32>().ok()?)))
        .filter(|(y, m)| (2020..=2100).contains(y) && (1..=12).contains(m))
        .unwrap_or((ty, tm));
    let first = days_from_civil(y, m, 1);
    let next = if m == 12 { days_from_civil(y + 1, 1, 1) } else { days_from_civil(y, m + 1, 1) };
    (first, next - 1, y, m)
}

fn ym(y: i64, m: u32) -> String {
    format!("{y:04}-{m:02}")
}

fn source_label(s: &str) -> &'static str {
    match s {
        "I" => "iFood (portal)",
        "A" => "Celular",
        "C" => "Garçom",
        _ => "Caixa (PDV)",
    }
}

fn channel_label(c: &str) -> &'static str {
    match c {
        "ifood" => "iFood",
        "balcao" => "Balcão",
        _ => "Salão",
    }
}

fn pct1(x: f64) -> String {
    format!("{:+.1}%", x).replace('.', ",").replace('-', "−")
}

fn signed_brl(c: i64) -> String {
    format!("{}{}", if c < 0 { "−" } else { "+" }, brl(c.abs()))
}

fn qty_text(q: f64) -> String {
    if (q - q.round()).abs() < 1e-9 { format!("{}", q.round() as i64) } else { format!("{q:.2}").replace('.', ",") }
}

pub async fn page(app: &App, req: &Request, slug: &str, q: &HashMap<String, String>) -> Result<Response> {
    crate::require(app, req.headers(), slug, Role::Owner).await?;
    let Some(m) = db::menu(&app.db, slug).await? else { return crate::text(404, "não encontrado") };
    let (from, to, y, mo) = month_range(q.get("mes"));
    let today = local_day(crate::now_ms());
    let s = ledger::sales(&app.db, m.restaurant.id, from, to.min(today.max(from))).await?;
    crate::html(render(&m, &s, y, mo, today, q))
}

fn render(m: &db::Menu, s: &ledger::Sales, y: i64, mo: u32, today: i64, q: &HashMap<String, String>) -> Markup {
    let r = &m.restaurant;
    let mes = ym(y, mo);
    let (py, pm) = if mo == 1 { (y - 1, 12) } else { (y, mo - 1) };
    let (ny, nm) = if mo == 12 { (y + 1, 1) } else { (y, mo + 1) };
    let next_ok = days_from_civil(ny, nm, 1) <= today;
    let revenue: i64 = s.days.iter().map(|d| d.revenue).sum();
    let checks: i64 = s.days.iter().map(|d| d.checks).sum();
    let mut channels: Vec<(String, i64)> = Vec::new();
    for d in &s.days {
        for (c, v) in &d.by_channel {
            match channels.iter_mut().find(|x| &x.0 == c) {
                Some(x) => x.1 += v,
                None => channels.push((c.clone(), *v)),
            }
        }
    }
    channels.sort_by(|a, b| b.1.cmp(&a.1));
    // the till's close vs what the till should have seen (iFood portal orders are paid in the app)
    let gap = |d: &ledger::DayRow| d.till.filter(|t| *t > 0).map(|t| ((d.revenue - d.outside) - t) as f64 * 100.0 / t as f64);
    let closed: Vec<f64> = s.days.iter().filter_map(gap).collect();
    let matched = closed.iter().filter(|g| g.abs() <= MATCH_PCT).count();
    let last = s.to.min(today);
    // days with sales or a typed close, plus today (to type its close): newest first
    let day_list: Vec<i64> = (s.from..=last).rev().filter(|d| *d == today || s.days.iter().any(|x| x.day == *d)).collect();
    let by_day: HashMap<i64, &ledger::DayRow> = s.days.iter().map(|d| (d.day, d)).collect();
    let base = format!("/admin/{}/vendas", r.slug);
    layout_with(
        &format!("Vendas · {}", r.name),
        "page-admin page-vendas",
        html! {
            header class="top" {
                div class="top-l" { (back_link(&format!("/admin/{}", r.slug), "Painel")) div class="brand" { (leaf()) span { (r.name) " · Vendas" } } }
                nav class="range" aria-label="Mês" {
                    a class="chip" href={(base) "?mes=" (ym(py, pm))} { "‹ " (MONTHS[pm as usize - 1]) }
                    @if next_ok { a class="chip" href={(base) "?mes=" (ym(ny, nm))} { (MONTHS[nm as usize - 1]) " ›" } }
                    a class="chip" href={"/admin/" (r.slug) "/impostos?mes=" (mes)} { "Impostos" }
                    a class="chip" href={"/admin/" (r.slug) "/custos"} { "Custos" }
                    (settings(Lang::Pt, None))
                    (logout_form())
                }
            }
            main class="wrap admin vendas" {
                h1 class="v-title" { "Vendas · " (MONTHS[mo as usize - 1]) " de " (y) }
                p class="muted small" { "O Mesa Viva trabalha ao lado do caixa: junta o relatório do caixa, o do iFood e os pedidos do cardápio num registro só, sem contar nada duas vezes." }
                @match q.get("ok").map(|s| s.as_str()) {
                    Some("associado") => p class="ok" role="status" { "Item associado. As vendas antigas dele foram recalculadas." },
                    Some("ignorado") => p class="ok" role="status" { "Item marcado como “não é prato”." },
                    Some("fechamento") => p class="ok" role="status" { "Fechamento do dia salvo." },
                    _ => {}
                }
                @if q.get("erro").map(|s| s.as_str()) == Some("valor") {
                    @let dia = q.get("dia").and_then(|d| parse_local_datetime(&format!("{d} 12:00"))).map(|t| dm(local_day(t)));
                    p class="error" role="alert" {
                        "O fechamento" @if let Some(d) = dia { " de " (d) } " não foi salvo: digite só o valor em reais, por exemplo 1.234,56."
                    }
                }
                section class="kpis" {
                    div class="kpi" { span class="k" { "Faturamento" } strong { (brl0(revenue)) } span class="s" { "todos os canais" } }
                    div class="kpi" { span class="k" { "Contas" } strong { (checks) } span class="s" { "mesas, balcão e iFood" } }
                    div class="kpi" { span class="k" { "Ticket médio" } strong { @if checks > 0 { (brl(revenue / checks)) } @else { "—" } } span class="s" { "por conta" } }
                    div class="kpi" id="bate" {
                        span class="k" { "Bate com o caixa?" }
                        @if closed.is_empty() {
                            strong { "—" } span class="s" { "digite o fechamento do caixa na lista abaixo" }
                        } @else {
                            strong { span class="v-ok" { (ok_icon()) (matched) "/" (closed.len()) " dias" } }
                            span class="s" {
                                @if matched < closed.len() { span class="v-warn" { (warn_icon()) (closed.len() - matched) " dia" @if closed.len() - matched > 1 { "s" } " com diferença acima de 1%" } }
                                @else { "todos dentro de 1%" }
                            }
                        }
                    }
                }
                @if revenue > 0 {
                    section class="panel v-channels" aria-label="Canais" {
                        div class="v-split" role="img" aria-label={ @for (i, (c, v)) in channels.iter().enumerate() { @if i > 0 { ", " } (channel_label(c)) " " (format!("{:.0}%", *v as f64 * 100.0 / revenue as f64)) } } {
                            @for (c, v) in &channels { i class={"ch-" (c)} style=(format!("width:{:.2}%", *v as f64 * 100.0 / revenue as f64)) {} }
                        }
                        p class="v-legend" {
                            @for (i, (c, v)) in channels.iter().enumerate() {
                                @if i > 0 { " · " }
                                span { i class={"sw ch-" (c)} {} b { (channel_label(c)) } " " (format!("{:.0}%", *v as f64 * 100.0 / revenue as f64)) " (" (brl0(*v)) ")" }
                            }
                        }
                    }
                }
                @if !s.queue.is_empty() {
                    section class="panel v-queue" id="fila" {
                        h2 { (warn_icon()) (s.queue.len()) " " @if s.queue.len() == 1 { "item" } @else { "itens" } " sem cadastro" }
                        p class="muted small" { "O caixa vendeu estes itens com nomes que o cardápio não conhece. Diga uma vez qual prato é cada um: as vendas antigas e as próximas importações passam a contar no prato." }
                        ul class="v-items" {
                            @for it in &s.queue {
                                li {
                                    div class="v-item" {
                                        strong { "“" (it.name) "”" }
                                        span class="muted small" { (source_label(&it.source)) @if it.qty > 0.0 { " · " (qty_text(it.qty)) " vendidos no mês · " (brl(it.revenue)) } }
                                    }
                                    form method="post" action={(base) "/associar"} class="v-assoc" {
                                        input type="hidden" name="source" value=(it.source);
                                        input type="hidden" name="key" value=(it.key);
                                        input type="hidden" name="mes" value=(mes);
                                        label class="sr" for={"d-" (urlenc(&it.key))} { "Prato para " (it.name) }
                                        select name="dish" id={"d-" (urlenc(&it.key))} required {
                                            option value="" { "Qual prato é?" }
                                            @for d in &m.dishes { option value=(d.id) { (d.name) } }
                                            option value="ignorar" { "Não é prato (couvert, taxa, embalagem)" }
                                        }
                                        button class="btn" type="submit" { "Associar" }
                                    }
                                }
                            }
                        }
                    }
                }
                section class="panel v-import" id="importar" {
                    h2 { "Importar relatório" }
                    p class="muted small" { "Exporte do caixa o relatório de itens vendidos (CSV, com ; ou ,) e envie aqui. Reenviar o mesmo arquivo não muda nada; um arquivo novo substitui os dias que ele cobre." }
                    div class="v-form" data-slug=(r.slug) {
                        label { "Origem"
                            select id="imp-src" {
                                option value="B" { "Caixa (PDV): itens vendidos" }
                                option value="I" { "iFood: relatório do portal" }
                            }
                        }
                        label { "Arquivo" input type="file" id="imp-file" accept=".csv,.txt,text/csv"; }
                        div class="links" {
                            button class="btn" type="button" id="imp-send" { "Importar" }
                            button class="btn ghost" type="button" id="imp-map" { "Ajustar colunas" }
                        }
                    }
                    div id="imp-cols" class="v-cols" hidden {}
                    p id="imp-out" class="small" role="status" aria-live="polite" {}
                }
                section class="panel v-days" id="dias" {
                    h2 { "Dia a dia" }
                    p class="muted small" { "Digite o total do fechamento de caixa de cada dia. A diferença compara com o que o caixa deveria ter visto (pedidos do portal iFood ficam fora: são pagos no app). Dias sem vendas registradas não aparecem." }
                    div class="scroll" tabindex="0" role="region" aria-label="Vendas dia a dia (role para o lado para ver todas as colunas)" {
                        table class="dt vday" {
                            thead { tr { th { "Dia" } th class="n" { "Contas" } th class="n" { "Mesa Viva" } th { "Fechamento do caixa" } th { "Diferença" } } }
                            tbody {
                                @for day in &day_list {
                                    @let d = by_day.get(day);
                                    @let g = d.and_then(|d| gap(d));
                                    tr id={"d-" (ymd(*day))} class=(match g { Some(g) if g.abs() > MATCH_PCT => "gap", Some(_) => "match", None => "" }) {
                                        td data-l="Dia" { (WEEKDAYS[weekday(*day) as usize]) " " (dm(*day)) }
                                        td class="n" data-l="Contas" { (d.map(|d| d.checks).unwrap_or(0)) }
                                        td class="n" data-l="Mesa Viva" {
                                            (brl(d.map(|d| d.revenue).unwrap_or(0)))
                                            @if let Some(d) = d { @if d.outside > 0 { br; span class="muted small" { "iFood portal " (brl(d.outside)) } } }
                                        }
                                        td data-l="Fechamento" {
                                            form method="post" action={(base) "/fechamento"} class="v-close" {
                                                input type="hidden" name="day" value=(ymd(*day));
                                                input type="hidden" name="mes" value=(mes);
                                                label class="sr" for={"fc-" (ymd(*day))} { "Fechamento do caixa em " (dm(*day)) }
                                                input type="text" inputmode="decimal" name="total" id={"fc-" (ymd(*day))} placeholder="R$ 0,00"
                                                    value=(d.and_then(|d| d.till).map(|t| brl(t).trim_start_matches("R$ ").to_string()).unwrap_or_default());
                                                button class="btn ghost" type="submit" { "Salvar" }
                                            }
                                        }
                                        td data-l="Diferença" class="v-gap" {
                                            @match g {
                                                Some(g) if g.abs() <= MATCH_PCT => span class="v-ok" { (ok_icon()) "Bate (" (pct1(g)) ")" },
                                                Some(g) => span class="v-warn" { (warn_icon()) (pct1(g)) " · " (signed_brl(d.map(|d| d.revenue - d.outside - d.till.unwrap_or(0)).unwrap_or(0))) },
                                                None => span class="muted" { "—" },
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                section class="panel v-history" id="historico" {
                    h2 { "Importações" }
                    @if s.batches.is_empty() {
                        p class="muted" { "Nenhum relatório importado ainda." }
                    } @else {
                        div class="scroll" tabindex="0" role="region" aria-label="Importações (role para o lado para ver todas as colunas)" {
                            table class="dt" {
                                thead { tr { th { "Quando" } th { "Arquivo" } th { "Origem" } th { "Período" } th class="n" { "Itens" } th class="n" { "Sem cadastro" } th class="n" { "Ignoradas" } th class="n" { "Valor" } th { "Situação" } } }
                                tbody {
                                    @for b in &s.batches {
                                        tr {
                                            td { (dm(local_day(b.created_at))) " " (hm(b.created_at)) }
                                            td { (b.file_name) }
                                            td { (source_label(&b.source)) }
                                            td { @if let (Some(f), Some(t)) = (b.period_from, b.period_to) { (dm(f)) " a " (dm(t)) } @else { "—" } }
                                            td class="n" { (b.rows_ok) }
                                            td class="n" { (b.rows_unmapped) }
                                            td class="n" { (b.rows_skipped) }
                                            td class="n" { (brl(b.revenue_cents)) }
                                            td { @match b.status.as_str() { "ok" => span class="v-ok" { "Importado" }, "importando" => span class="v-warn" { "Interrompido" }, s => (s) } }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                script id="cfg" type="application/json" { (PreEscaped(serde_json::json!({ "r": r.slug }).to_string().replace("</", "<\\/"))) }
            }
        },
        &["/static/vendas.js"],
        &["/static/vendas.css"],
    )
}

fn hm(ms: i64) -> String {
    let m = (ms + TZ_OFFSET_MS).rem_euclid(DAY_MS) / 60_000;
    format!("{:02}:{:02}", m / 60, m % 60)
}

/// POST /api/admin/<slug>/pos?src=B|I&name=<file>&map=<json>&preview=1 (body: the file).
pub async fn import_api(app: &App, req: &mut Request, slug: &str, q: &HashMap<String, String>) -> Result<Response> {
    crate::require(app, req.headers(), slug, Role::Owner).await?;
    let m = crate::menu_or_400(app, slug).await?;
    let body = req.bytes().await?;
    if body.len() > ledger::MAX_IMPORT_BYTES {
        return Err(crate::bad("arquivo grande demais (máximo 2 MB): exporte um período menor, por exemplo um mês por arquivo"));
    }
    let source = if q.get("src").map(|s| s.as_str()) == Some("I") { "I" } else { "B" };
    let map: Option<HashMap<String, String>> = match q.get("map") {
        Some(j) => Some(serde_json::from_str(j).map_err(|_| crate::bad("mapeamento de colunas inválido"))?),
        None => None,
    };
    let name = q.get("name").cloned().unwrap_or_default();
    match ledger::import(&app.db, &m, &body, source, &name, map, q.contains_key("preview")).await? {
        Import::Done(r) => Response::from_json(&r),
        Import::NeedMap(v) => Ok(Response::from_json(&v)?.with_status(422)),
    }
}

/// POST /admin/<slug>/vendas/associar (form): source, key, dish (id or "ignorar"), mes.
pub async fn associate(app: &App, req: &mut Request, slug: &str) -> Result<Response> {
    crate::require(app, req.headers(), slug, Role::Owner).await?;
    let f = crate::form(&req.text().await?);
    let (source, key) = (f.get("source").cloned().unwrap_or_default(), f.get("key").cloned().unwrap_or_default());
    if !["B", "I"].contains(&source.as_str()) || key.is_empty() || key.len() > 120 {
        return Err(crate::bad("item"));
    }
    let m = crate::menu_or_400(app, slug).await?;
    let rid = m.restaurant.id;
    let dish = match f.get("dish").map(|s| s.as_str()) {
        Some("ignorar") => None,
        Some(d) => Some(d.parse::<i64>().ok().filter(|d| m.dishes.iter().any(|x| x.id == *d)).ok_or_else(|| crate::bad("prato"))?),
        None => return Err(crate::bad("prato")),
    };
    ledger::map_item(&app.db, rid, &source, &key, dish).await?;
    let mes = f.get("mes").cloned().unwrap_or_default();
    crate::redirect(&format!("/admin/{slug}/vendas?mes={}&ok={}#fila", urlenc(&mes), if dish.is_some() { "associado" } else { "ignorado" }), 303)
}

/// POST /admin/<slug>/vendas/fechamento (form): day (YYYY-MM-DD), total (R$, empty clears), mes.
pub async fn day_close(app: &App, req: &mut Request, slug: &str) -> Result<Response> {
    crate::require(app, req.headers(), slug, Role::Owner).await?;
    let f = crate::form(&req.text().await?);
    let rid = crate::menu_or_400(app, slug).await?.restaurant.id;
    let day = f.get("day").and_then(|d| parse_local_datetime(&format!("{d} 12:00"))).map(local_day).ok_or_else(|| crate::bad("dia"))?;
    let total = f.get("total").map(|t| t.trim()).unwrap_or("");
    let mes = f.get("mes").cloned().unwrap_or_default();
    // typed by a person: "1.500" is fifteen hundred reais; a value that is not a number goes back
    // to the page with a message (not a bare error page), and nothing is saved
    let cents = if total.is_empty() {
        None
    } else {
        match parse_brl_typed(total) {
            Some(c) => Some(c),
            None => return crate::redirect(&format!("/admin/{slug}/vendas?mes={}&erro=valor&dia={}#d-{}", urlenc(&mes), ymd(day), ymd(day)), 303),
        }
    };
    ledger::set_day_close(&app.db, rid, day, cents).await?;
    crate::redirect(&format!("/admin/{slug}/vendas?mes={}&ok=fechamento#d-{}", urlenc(&mes), ymd(day)), 303)
}

/// POST /api/admin/<slug>/ledger/rebuild (MV_DEV only): recompute every rollup of the restaurant.
pub async fn rebuild(app: &App, req: &Request, slug: &str) -> Result<Response> {
    crate::require(app, req.headers(), slug, Role::Owner).await?;
    let rid = crate::menu_or_400(app, slug).await?.restaurant.id;
    let days = ledger::rebuild(&app.db, rid).await?;
    Response::from_json(&serde_json::json!({ "ok": true, "days": days }))
}

/// Inline SVG status icons (no emoji: iOS would render ✔/⚠ as colour emoji).
fn ok_icon() -> maud::Markup {
    maud::html! { svg class="v-ico" viewBox="0 0 24 24" aria-hidden="true" { path d="M5 12.5 10 17 19 7" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" {} } }
}

fn warn_icon() -> maud::Markup {
    maud::html! { svg class="v-ico" viewBox="0 0 24 24" aria-hidden="true" { path d="M12 4 2.8 20h18.4L12 4Zm0 6v4.5m0 3v.01" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" {} } }
}
