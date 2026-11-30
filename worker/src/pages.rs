//! Server-rendered pages (maud escapes everything). Diner page works without JavaScript;
//! JS only adds 3D/AR, the cart and analytics.

use maud::{html, Markup, PreEscaped, DOCTYPE};
use mesaviva_core::*;
use serde::Deserialize;

use crate::auth::Role;
use crate::i18n::{self, Lang};
use crate::{analytics, db::Menu, db::Restaurant, sign};

pub fn urlenc(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn layout(title: &str, body_class: &str, body: Markup, scripts: &[&str]) -> Markup {
    layout_full(Lang::Pt, title, body_class, body, scripts, &[], html! {})
}

/// `layout` plus page-specific stylesheets (e.g. the desktop tilt effect, /static/fx.css).
pub(crate) fn layout_with(title: &str, body_class: &str, body: Markup, scripts: &[&str], styles: &[&str]) -> Markup {
    layout_full(Lang::Pt, title, body_class, body, scripts, styles, html! {})
}

/// `layout` with extra tags in <head> (the staff page adds its web app manifest).
fn layout_head(title: &str, body_class: &str, body: Markup, scripts: &[&str], head_extra: Markup) -> Markup {
    layout_full(Lang::Pt, title, body_class, body, scripts, &[], head_extra)
}

/// `layout` in the visitor's language (diner pages).
fn layout_lang(lang: Lang, title: &str, body_class: &str, body: Markup, scripts: &[&str]) -> Markup {
    layout_full(lang, title, body_class, body, scripts, &[], html! {})
}

fn layout_full(lang: Lang, title: &str, body_class: &str, body: Markup, scripts: &[&str], styles: &[&str], head_extra: Markup) -> Markup {
    html! {
        (DOCTYPE)
        html lang=(lang.tag()) {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover";
                meta name="theme-color" content="#f4efe4";
                title { (title) }
                link rel="stylesheet" href={"/static/app.css?v=" (crate::ASSET_V)};
                @for s in styles { link rel="stylesheet" href={(s) "?v=" (crate::ASSET_V)}; }
                link rel="icon" href="/static/icon.svg" type="image/svg+xml";
                // dark theme: variables in theme.css; theme.js (no defer) picks it before first paint
                link rel="stylesheet" href={"/static/theme.css?v=" (crate::ASSET_V)};
                script src={"/static/theme.js?v=" (crate::ASSET_V)} {}
                // the "Idioma e tema" popover every page header carries (see `settings`)
                script src={"/static/settings.js?v=" (crate::ASSET_V)} defer {}
                (head_extra)
            }
            body class=(body_class) {
                (body)
                @for s in scripts { script src={(s) "?v=" (crate::ASSET_V)} {} }
            }
        }
    }
}

pub(crate) fn leaf() -> Markup {
    html! {
        svg class="leaf" viewBox="0 0 24 24" aria-hidden="true" {
            path d="M5 19c0-8 5-14 14-14 0 9-6 14-14 14Zm0 0 8-8" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" {}
        }
    }
}

fn cube() -> Markup {
    html! {
        svg class="ico" viewBox="0 0 24 24" aria-hidden="true" {
            path d="M12 3 4 7.5v9L12 21l8-4.5v-9L12 3Zm0 0v18M4 7.5l8 4.5 8-4.5" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round" {}
        }
    }
}

/// "Idioma e tema": header button + popover with the language (PT · EN · ES, saved in the
/// `mv_lang` cookie, page reloads) and the appearance (auto / light / dark, applied at once by
/// static/theme.js). Behaviour in static/settings.js; hidden until theme.js has run (needs JS).
/// `ui`: language of the labels. `cur`: the visitor's language when this page knows it (diner
/// pages); otherwise settings.js reads the cookie / browser languages.
pub(crate) fn settings(ui: Lang, cur: Option<Lang>) -> Markup {
    let tr = i18n::t(ui);
    html! {
        div class="set" data-set data-lang=[cur.map(|l| l.code())] {
            // Name = hidden label + the visible code ("Idioma e tema PT"), so voice users can say what they see.
            button class="set-btn" type="button" aria-expanded="false" aria-controls="set-pop" title=(tr.settings) {
                span class="vh" { (tr.settings) " " }
                // globe with a small half-filled circle (the theme)
                svg viewBox="0 0 24 24" aria-hidden="true" {
                    path d="M10.5 2.8a7.7 7.7 0 1 0 0 15.4 7.7 7.7 0 0 0 0-15.4Zm-7.7 7.7h15.4M10.5 2.8c2 2.1 3 4.7 3 7.7s-1 5.6-3 7.7c-2-2.1-3-4.7-3-7.7s1-5.6 3-7.7Z" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round" {}
                    circle class="set-knock" cx="18" cy="18" r="5.4" {}
                    circle cx="18" cy="18" r="3.8" fill="none" stroke="currentColor" stroke-width="1.5" {}
                    path d="M18 14.2a3.8 3.8 0 0 1 0 7.6Z" fill="currentColor" {}
                }
                span class="set-code" { @if let Some(l) = cur { (l.code().to_uppercase()) } }
            }
            div class="set-pop" id="set-pop" role="dialog" aria-label=(tr.settings) hidden {
                p class="set-h" id="set-h-lang" { (tr.language) }
                div class="set-opts" role="radiogroup" aria-labelledby="set-h-lang" {
                    @for l in Lang::ALL {
                        button type="button" role="radio" aria-checked=(if cur == Some(l) { "true" } else { "false" }) data-set-lang=(l.code()) lang=(l.tag()) {
                            b { (l.code().to_uppercase()) } span { (l.endonym()) }
                        }
                    }
                }
                p class="set-h" id="set-h-theme" { (tr.appearance) }
                div class="set-opts" role="radiogroup" aria-labelledby="set-h-theme" {
                    button type="button" role="radio" aria-checked="false" data-set-theme="auto" {
                        svg viewBox="0 0 24 24" aria-hidden="true" {
                            circle cx="12" cy="12" r="8" fill="none" stroke="currentColor" stroke-width="1.7" {}
                            path d="M12 4a8 8 0 0 1 0 16Z" fill="currentColor" {}
                        }
                        span { (tr.theme_auto) }
                    }
                    button type="button" role="radio" aria-checked="false" data-set-theme="light" {
                        svg viewBox="0 0 24 24" aria-hidden="true" {
                            circle cx="12" cy="12" r="4" fill="none" stroke="currentColor" stroke-width="1.7" {}
                            path d="M12 2.5v2.2M12 19.3v2.2M2.5 12h2.2M19.3 12h2.2M5.3 5.3l1.6 1.6M17.1 17.1l1.6 1.6M5.3 18.7l1.6-1.6M17.1 6.9l1.6-1.6" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" {}
                        }
                        span { (tr.theme_light) }
                    }
                    button type="button" role="radio" aria-checked="false" data-set-theme="dark" {
                        svg viewBox="0 0 24 24" aria-hidden="true" {
                            path d="M20 14.5A8 8 0 0 1 9.5 4a8 8 0 1 0 10.5 10.5Z" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round" {}
                        }
                        span { (tr.theme_dark) }
                    }
                }
            }
        }
    }
}

/// Back link for inner page headers (44 px tap target; label hidden on small phones).
pub(crate) fn back_link(href: &str, label: &str) -> Markup {
    html! {
        a class="back" href=(href) data-back aria-label=(label) {
            svg viewBox="0 0 24 24" aria-hidden="true" { path d="M15 5l-7 7 7 7" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" {} }
            span class="lbl" { (label) }
        }
    }
}

/// PT · EN · ES links (same page, `lang` replaced). 44 px tap targets; the current one is marked.
fn lang_switch(lang: Lang, links: &[(Lang, String)]) -> Markup {
    html! {
        nav class="lang" aria-label=(i18n::t(lang).language) {
            @for (l, href) in links {
                @let code = l.code().to_uppercase();
                a href=(href) lang=(l.tag()) hreflang=(l.tag()) aria-label={(code) ", " (l.endonym())} aria-current=[(*l == lang).then_some("true")] {
                    (code)
                }
            }
        }
    }
}

/// The picture shown on a dish card and in its sheet: the restaurant's photo, else the 3D model's poster.
pub fn dish_image(d: &crate::db::Dish) -> Option<String> {
    d.photo.as_ref().map(|p| format!("/static/photos/{p}.webp")).or_else(|| d.model.as_ref().map(|m| format!("/static/posters/{m}.webp")))
}

// ---------- index (landing / sales demo) ----------

/// Slug of the restaurant the landing page demonstrates (hero QR, "Pratos da casa").
pub const DEMO_SLUG: &str = "casa-oliva";
/// Table used by every demo link and the hero QR.
pub const DEMO_TABLE: i64 = 7;

/// Path of the demo menu (3D forced on, so a prospect always sees the dishes in 3D), with the
/// table's signed token so ordering and calling the waiter work in the demo.
pub fn demo_menu_path(slug: &str) -> String {
    format!("/m/{slug}?{}&ver3d=1", sign::table_query(slug, DEMO_TABLE))
}

fn chevron(left: bool) -> Markup {
    html! {
        svg class="ico" viewBox="0 0 24 24" aria-hidden="true" {
            path d=(if left { "M15 5l-7 7 7 7" } else { "M9 5l7 7-7 7" }) fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" {}
        }
    }
}

/// Landing page: motion-to-QR hero, how it works, "Pratos da casa" coverflow, then the demo list.
/// `featured` is the demo restaurant's menu (its 3D dishes fill the coverflow). `list` holds only
/// the restaurants the visitor may open, with their role (empty for diners and the public:
/// then there is no demo list and no staff/owner links at all).
pub fn index(list: &[(Restaurant, Role)], featured: Option<&Menu>, origin: &str, lang: Lang) -> Markup {
    let lt = i18n::landing(lang);
    let demo = featured.map(|m| {
        let path = demo_menu_path(&m.restaurant.slug);
        let url = format!("{origin}{path}");
        (m, path, url)
    });
    layout_full(
        lang,
        lt.title,
        "page-index page-landing",
        html! {
            link rel="stylesheet" href={"/static/landing.css?v=" (crate::ASSET_V)};
            link rel="stylesheet" href={"/static/sketches.css?v=" (crate::ASSET_V)};
            noscript { style { ".mq .mq-qr{opacity:1}.mq .mq-v,.mq .mq-hint{display:none}" } }
            main class="wrap land" {
                header class="head-row" { div class="brand" { (leaf()) span { "Mesa Viva" } } (settings(lang, Some(lang))) }
                // Photo band like the diner menu's hero: dish photo, olive gradient, cream type, a stamp.
                section class="l-hero hero-band" {
                    img class="hero-img" src="/static/photos/hero/landing-800.webp"
                        srcset="/static/photos/hero/landing-800.webp 800w, /static/photos/hero/landing-1600.webp 1600w"
                        sizes="(min-width: 1000px) 960px, 100vw" alt="" width="1600" height="1200" fetchpriority="high" decoding="async";
                    @let stamp = format!("MESA VIVA · {} · ", lt.eyebrow);
                    svg class="hero-stamp" viewBox="0 0 120 120" aria-hidden="true" {
                        defs { path id="land-stamp-ring" d="M60 60m-46 0a46 46 0 1 1 92 0a46 46 0 1 1-92 0" {} }
                        circle cx="60" cy="60" r="57" fill="none" stroke="currentColor" stroke-width="1" opacity=".55" {}
                        g class="hero-stamp-turn" { text { textPath href="#land-stamp-ring" { (stamp.to_uppercase()) } } }
                        g transform="translate(48 48)" { path d="M5 19c0-8 5-14 14-14 0 9-6 14-14 14Zm0 0 8-8" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" {} }
                    }
                    div class="l-copy" {
                        p class="hero-kicker" { (lt.eyebrow) }
                        h1 class="display" { (lt.display) em { (lt.display_em) } }
                        p class="lede" { (lt.lede) }
                        div class="l-cta" {
                            @if let Some((_, path, _)) = &demo {
                                a class="btn" href=(path) { (cube()) (lt.try_table) (DEMO_TABLE) }
                            }
                            @if !list.is_empty() { a class="btn ghost" href="#demos" { (lt.see_demos) } }
                        }
                    }
                    @if let Some((m, _, url)) = &demo {
                        @let (n, bits) = crate::qr::modules(url);
                        figure class="l-media" {
                            div class="mq" id="mq" role="button" tabindex="0" aria-pressed="false"
                                aria-label={(lt.tap_qr) ". " (lt.show_qr) (DEMO_TABLE)} data-label-qr={(lt.point) ". " (lt.qr_label)}
                                data-qr-n=(n) data-qr-bits=(bits) data-url=(url) {
                                video class="mq-v" src="/static/video/hero-mesa.mp4" poster="/static/video/hero-mesa.webp"
                                    muted loop playsinline preload="metadata" aria-hidden="true" {}
                                canvas class="mq-c" hidden {}
                                div class="mq-qr" { (PreEscaped(table_qr_svg_url(&m.restaurant, url))) }
                                span class="mq-hint" aria-hidden="true" {
                                    svg class="ico tap" viewBox="0 0 24 24" {
                                        path d="M9 11V5.5a1.5 1.5 0 0 1 3 0V10m0-.5a1.5 1.5 0 0 1 3 0V11m0-.5a1.5 1.5 0 0 1 3 0V14c0 4-2.5 7-6 7h-1c-2 0-3.5-1-4.5-2.5L4 14.5a1.5 1.5 0 0 1 2.4-1.8L9 15v-4" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" {}
                                    }
                                    svg class="ico scan" viewBox="0 0 24 24" {
                                        path d="M4 8V6a2 2 0 0 1 2-2h2m8 0h2a2 2 0 0 1 2 2v2m0 8v2a2 2 0 0 1-2 2h-2m-8 0H6a2 2 0 0 1-2-2v-2m4-4h8" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" {}
                                    }
                                    b class="t-motion" { (lt.tap_qr) }
                                    b class="t-qr" { (lt.point) }
                                }
                            }
                            figcaption class="muted small" {
                                (i18n::demo_text(lang, &m.restaurant.name)) (lt.caption_table) (DEMO_TABLE) (lt.caption)
                            }
                        }
                    }
                }

                section class="l-how" aria-label=(lt.how) {
                    ol class="l-steps" {
                        @for (i, (h, p)) in lt.steps.iter().enumerate() {
                            li {
                                svg class="l-ico" viewBox="0 0 24 24" aria-hidden="true" {
                                    path d=(match i {
                                        0 => "M4 8V6a2 2 0 0 1 2-2h2m8 0h2a2 2 0 0 1 2 2v2m0 8v2a2 2 0 0 1-2 2h-2m-8 0H6a2 2 0 0 1-2-2v-2M9 9h2v2H9zm4 0h2v2h-2zm-4 4h2v2H9zm4 2h2",
                                        1 => "M12 3 4 7.5v9L12 21l8-4.5v-9L12 3Zm0 0v18M4 7.5l8 4.5 8-4.5",
                                        _ => "M4 20h16M7 16v-5m5 5V7m5 9v-3",
                                    }) {}
                                }
                                h2 { (h) }
                                p { (p) }
                            }
                        }
                    }
                }

                @if let Some((m, path, _)) = &demo {
                    @let dishes: Vec<_> = m.dishes.iter().filter(|d| d.model.is_some()).collect();
                    @if !dishes.is_empty() {
                        section class="l-dishes" aria-labelledby="pratos-h" {
                            h2 id="pratos-h" class="l-h2" { (lt.dishes) }
                            p class="muted l-sub" { (lt.dishes_sub) }
                            div class="cf" id="cf" role="region" aria-roledescription=(lt.carousel) aria-label=(lt.carousel_label) data-of=(lt.of) tabindex="0" {
                                div class="cf-stage" {
                                    @for (i, d) in dishes.iter().enumerate() {
                                        a class="cf-item" href={(path) "#" (urlenc(&d.category))} data-i=(i) draggable="false" {
                                            span class="cf-img" {
                                                img src={"/static/posters/" (d.model.as_deref().unwrap_or("")) ".webp"} alt=(d.name)
                                                    width="474" height="480" loading="lazy" decoding="async" draggable="false";
                                                span class="cf-3d" { (cube()) "3D" }
                                            }
                                            span class="cf-cap" {
                                                b { (d.name) }
                                                span class="price" { (brl(d.price_cents)) }
                                            }
                                        }
                                    }
                                }
                                div class="cf-nav" {
                                    button type="button" class="cf-btn" data-go="-1" aria-label=(lt.prev) { (chevron(true)) }
                                    div class="cf-dots" aria-hidden="true" { @for _ in &dishes { i {} } }
                                    button type="button" class="cf-btn" data-go="1" aria-label=(lt.next) { (chevron(false)) }
                                }
                                p class="cf-live" aria-live="polite" {}
                            }
                        }
                    }
                }

                @if !list.is_empty() {
                    section class="l-demos" id="demos" aria-labelledby="demos-h" {
                        h2 id="demos-h" class="l-h2" { (lt.demos) }
                        p class="muted l-sub" { (lt.demos_sub) }
                        @for (r, role) in list {
                            section class="card-row" {
                                div {
                                    h2 { (i18n::demo_text(lang, &r.name)) }
                                    p class="muted" { (i18n::demo_text(lang, &r.tagline)) }
                                }
                                nav class="links" {
                                    a class="btn" href=(demo_menu_path(&r.slug)) { (lt.btn_menu) (DEMO_TABLE) }
                                    a class="btn ghost" href={"/staff/" (r.slug)} { (lt.btn_staff) }
                                    @if *role == Role::Owner { a class="btn ghost" href={"/admin/" (r.slug)} { (lt.btn_owner) } }
                                }
                            }
                        }
                        // Mode D (Type D): sales, costs and taxes, on the main demo restaurant, for its owner.
                        @if let Some((r, _)) = list.iter().find(|(r, role)| r.slug == "casa-oliva" && *role == Role::Owner) {
                            section class="card-row card-d" {
                                div {
                                    h2 { (lt.demo_d_name) }
                                    p class="muted" { (lt.demo_d_tag) }
                                }
                                nav class="links" {
                                    a class="btn" href={"/admin/" (r.slug) "/vendas"} { (lt.btn_sales) }
                                    a class="btn ghost" href={"/admin/" (r.slug) "/custos"} { (lt.btn_costs) }
                                    a class="btn ghost" href={"/admin/" (r.slug) "/impostos"} { (lt.btn_taxes) }
                                }
                            }
                        }
                    }
                }
                footer class="l-foot muted small" {
                    (leaf()) (lt.foot)
                    a href="/creditos" { (i18n::t(lang).credits) }
                }
            }
        },
        &["/static/landing.js", "/static/sketches.js"],
        &[],
        html! {},
    )
}

/// QR for any URL of this restaurant (the landing page's demo link), same look as the table cards.
pub fn table_qr_svg_url(r: &Restaurant, url: &str) -> String {
    crate::qr::svg(url, r.logo_svg.as_deref().unwrap_or(crate::qr::LEAF_MARK), "#26301b", "#fffdf9", false)
}

// ---------- diner menu ----------

/// Diner menu. `signed_in`: staff/demo users get a back link (diners arrive from the QR code).
/// `m` is already localized (db::localize); `links` are the language switcher targets.
/// `k`: the table's token when the link carried a valid one. Without it the menu is for
/// browsing only (no cart, no waiter call): the order APIs would refuse it anyway.
pub fn menu_page(m: &Menu, table: i64, k: Option<&str>, forced: bool, signed_in: bool, lang: Lang, links: &[(Lang, String)]) -> Markup {
    let tr = i18n::t(lang);
    let table = if (1..=999).contains(&table) { table } else { 0 };
    let r = &m.restaurant;
    let mut cats: Vec<String> = Vec::new();
    for d in &m.dishes {
        if !cats.contains(&d.category) {
            cats.push(d.category.clone());
        }
    }
    // The server opens the session so the AR arm (experiment) is decided in one place; the id
    // is signed for this restaurant and table (/api/events refuses ids it did not issue).
    let sid = sign::new_sid(&r.slug, table);
    let k = k.filter(|_| table > 0);
    // `?ver3d=1` (sales demos) forces 3D on; the session is then recorded as AR-on.
    let arm = forced || arm_on(&r.ar_schedule, local_day(crate::now_ms()), seed_from_id(&sid));
    let cfg = serde_json::json!({
        "r": r.slug, "t": table, "k": k, "modeA": r.mode_a && k.is_some(), "sid": sid, "arm": arm, "force": forced,
        "dishes": m.dishes.iter().map(|d| serde_json::json!({
            "id": d.id, "name": d.name, "pt": d.name_pt, "price": d.price_cents, "model": d.model, "size": d.size_cm, "soldOut": d.sold_out, "img": dish_image(d)
        })).collect::<Vec<_>>(),
        "tx": i18n::js(lang)
    });
    let any_3d = arm && m.dishes.iter().any(|d| d.model.is_some());
    // The first card's photo is the page's largest paint (LCP): load it at once, the rest lazily.
    let first_img = cats.iter().flat_map(|c| m.dishes.iter().filter(move |d| &d.category == c)).find(|d| dish_image(d).is_some()).map(|d| d.id);
    layout_full(
        lang,
        &format!("{} · {}", r.name, tr.menu_title),
        "page-menu",
        html! {
            header class="top" {
                div class="top-l" {
                    @if signed_in { (back_link("/", tr.home)) }
                    div class="brand" { (leaf()) span { (r.name) } }
                }
                div class="top-r" {
                    @if table > 0 { span class="pill" { (tr.table) " " (table) } }
                    (lang_switch(lang, links))
                    (settings(lang, Some(lang)))
                }
            }
            main class="wrap" {
                @if let Some(photo) = &r.hero_photo {
                    // Photo hero (the original prototype): the dish fills the band, a dark olive gradient
                    // keeps every line readable (cream text, AA on the gradient), the round stamp
                    // names the table and sits where no text goes.
                    @let kicker = i18n::demo_text(lang, &r.tagline);
                    @let kicker = kicker.split(" · ").next().unwrap_or("").to_string();
                    @let stamp = if table > 0 { format!("{} {} · {} · ", tr.table, table, r.name) } else { format!("{} · {} · ", r.name, tr.menu_title) };
                    section class="hero hero-photo" {
                        img class="hero-img" src={"/static/photos/" (photo) "-800.webp"}
                            srcset={"/static/photos/" (photo) "-800.webp 800w, /static/photos/" (photo) "-1600.webp 1600w"}
                            sizes="(min-width: 1000px) 960px, 100vw" alt="" width="1600" height="1600" fetchpriority="high" decoding="async";
                        svg class="hero-stamp" viewBox="0 0 120 120" aria-hidden="true" {
                            defs { path id="hero-stamp-ring" d="M60 60m-46 0a46 46 0 1 1 92 0a46 46 0 1 1-92 0" {} }
                            circle cx="60" cy="60" r="57" fill="none" stroke="currentColor" stroke-width="1" opacity=".55" {}
                            g class="hero-stamp-turn" {
                                text { textPath href="#hero-stamp-ring" { (stamp.to_uppercase()) (stamp.to_uppercase()) } }
                            }
                            g transform="translate(48 48)" { path d="M5 19c0-8 5-14 14-14 0 9-6 14-14 14Zm0 0 8-8" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" {} }
                        }
                        div class="hero-copy" {
                            @if !kicker.is_empty() { p class="hero-kicker" { (kicker) } }
                            h1 class="display" { (tr.display) em { (tr.display_em) } }
                            p class="hero-sub" { (tr.hero_sub) }
                            @if any_3d { p class="hero-ar" { (cube()) span { (tr.hint.trim()) } } }
                        }
                    }
                } @else {
                    section class="hero" {
                        p class="eyebrow" { (tr.eyebrow) }
                        h1 class="display" { (tr.display) em { (tr.display_em) } }
                        @if any_3d {
                            p class="hint" { (cube()) (tr.hint) }
                        }
                    }
                }
                // Anchors keep the Portuguese category (stable links); the label is translated.
                nav class="chips" aria-label=(tr.categories) {
                    @for c in &cats { a href={"#" (urlenc(c))} { (i18n::category(lang, c)) } }
                }
                @for c in &cats {
                    section class="cat" id=(urlenc(c)) {
                        h2 { (i18n::category(lang, c)) }
                        ul class="dishes" {
                            @for d in m.dishes.iter().filter(|d| &d.category == c) {
                                @let img = dish_image(d);
                                li class={"dish" @if img.is_some() {" has-photo"} @if d.sold_out {" soldout"}} data-id=(d.id) {
                                    @if let Some(src) = &img {
                                        div class="dish-media" {
                                            button class="photo" type="button" data-open=(d.id) aria-label={(tr.view) " " (d.name)} {
                                                @let eager = first_img == Some(d.id);
                                                img src=(src) alt=(d.name) width="400" height="300" loading=(if eager { "eager" } else { "lazy" }) fetchpriority=[eager.then_some("high")] decoding="async";
                                            }
                                            @if arm && d.model.is_some() {
                                                button class="chip3d" type="button" data-open3d=(d.id) {
                                                    (cube()) (tr.view_3d)
                                                    svg class="ico arrow" viewBox="0 0 24 24" aria-hidden="true" { path d="M7 17 17 7M8 7h9v9" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" {} }
                                                }
                                            }
                                        }
                                    }
                                    div class="dish-body" {
                                        p class="kicker" {
                                            span class="cat-name" { (i18n::category(lang, &d.category)) }
                                            @if !d.portion.is_empty() {
                                                span class="portion" {
                                                    svg class="ico" viewBox="0 0 24 24" aria-hidden="true" { path d="M16 20v-1.5a3.5 3.5 0 0 0-3.5-3.5h-5A3.5 3.5 0 0 0 4 18.5V20M10 11a3.5 3.5 0 1 0 0-7 3.5 3.5 0 0 0 0 7Zm10 9v-1.5a3.5 3.5 0 0 0-2.6-3.4M15.5 4.2a3.5 3.5 0 0 1 0 6.6" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" {} }
                                                    (d.portion)
                                                }
                                            }
                                        }
                                        div class="title-row" {
                                            h3 { button class="linkish" type="button" data-open=(d.id) { (d.name) } }
                                            strong class="price" { (brl(d.price_cents)) }
                                        }
                                        p class="desc" { (d.description) }
                                        @if d.sold_out { p class="soldout-tag" { (tr.sold_out) } }
                                        button class="more" type="button" data-open=(d.id) tabindex="-1" {
                                            (tr.more)
                                            svg class="ico" viewBox="0 0 24 24" aria-hidden="true" { path d="M5 12h14m-6-6 6 6-6 6" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" {} }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                section class="foot" {
                    div class="foot-note" {
                        // crossed utensils (Lucide, ISC licence)
                        svg viewBox="0 0 24 24" aria-hidden="true" {
                            path d="m16 2-2.3 2.3a3 3 0 0 0 0 4.2l1.8 1.8a3 3 0 0 0 4.2 0L22 8" {}
                            path d="M15 15 3.3 3.3a4.2 4.2 0 0 0 0 6l7.3 7.3c.7.7 2 .7 2.8 0L15 15Zm0 0 7 7" {}
                            path d="m2.1 21.8 6.4-6.3" {}
                            path d="m19 5-7 7" {}
                        }
                        div {
                            h2 { (tr.foot_title) }
                            // "order here" only where this page can send an order (a signed table link)
                            p { @if r.mode_a && k.is_some() { (tr.foot_order_here) } @else { (tr.foot_order_waiter) } (tr.foot_allergies) }
                        }
                    }
                    p class="muted small privacy" { (tr.privacy) a href="/creditos" { (tr.credits) } }
                }
            }
            // Dish sheet (filled by JS)
            div id="sheet" class="sheet" hidden role="dialog" aria-modal="true" aria-labelledby="sheet-title" {
                div class="sheet-card" {
                    button class="close" type="button" data-close aria-label=(tr.close) { "×" }
                    div id="viewer" class="viewer" {}
                    div class="sheet-body" {
                        p class="eyebrow" id="sheet-cat" {}
                        h2 id="sheet-title" {}
                        p id="sheet-desc" {}
                        p class="meta" { span id="sheet-portion" {} strong class="price" id="sheet-price" {} }
                        div class="actions" id="sheet-actions" {}
                    }
                }
            }
            div class="bar" id="bar" {
                // live status of this phone's call / order (menu.js), announced politely
                @if k.is_some() { div id="track" class="track" role="status" aria-live="polite" hidden {} }
                @if k.is_some() { button class="btn ghost" type="button" id="call" { (tr.call) } }
                @if r.mode_a && k.is_some() { button class="btn" type="button" id="cart-btn" hidden { (tr.view_order) } }
            }
            div id="cart" class="sheet" hidden role="dialog" aria-modal="true" aria-label=(tr.your_order) {
                div class="sheet-card" {
                    button class="close" type="button" data-close aria-label=(tr.close) { "×" }
                    div class="sheet-body" {
                        h2 { (tr.your_order) }
                        ul id="cart-lines" class="cart-lines" {}
                        p class="meta" { span { (tr.total) } strong id="cart-total" {} }
                        button class="btn wide" type="button" id="send" { (tr.send) }
                        p class="muted small" { (tr.confirm) }
                    }
                }
            }
            div id="toast" class="toast" role="status" aria-live="polite" {}
            script id="cfg" type="application/json" { (PreEscaped(sec::json_for_script(&cfg.to_string()))) }
        },
        &["/static/menu.js", "/static/fx.js", "/static/sketches.js"],
        &["/static/fx.css", "/static/sketches.css"],
        html! {},
    )
}

// ---------- photo credits ----------

pub fn credits_page(lang: Lang) -> Markup {
    let tr = i18n::t(lang);
    #[derive(Deserialize)]
    struct Credit { title: String, page: Option<String>, author: String, license: String }
    let credits: std::collections::BTreeMap<String, Credit> =
        serde_json::from_str(include_str!("../../static/photos/credits.json")).unwrap_or_default();
    layout_lang(
        lang,
        &format!("{} · Mesa Viva", tr.credits),
        "page-credits",
        html! {
            link rel="stylesheet" href={"/static/sketches.css?v=" (crate::ASSET_V)};
            script src={"/static/sketches.js?v=" (crate::ASSET_V)} defer {}
            main class="wrap narrow" {
                header class="head-row" { div class="brand" { (leaf()) span { "Mesa Viva" } } (settings(lang, Some(lang))) }
                h1 { (tr.credits) }
                p class="muted" { (tr.credits_note) }
                ul class="credits" {
                    @for (_, c) in &credits {
                        li {
                            @if let Some(u) = &c.page { a href=(u) rel="noopener" { (c.title.trim_start_matches("File:")) } } @else { (c.title) }
                            br; span class="muted small" { (c.author) " · " (c.license) }
                        }
                    }
                }
            }
        },
        &[],
    )
}

// ---------- table QR codes ----------

/// The table's link, signed (`&k=`) so the diner can order and call the waiter from it.
pub fn table_url(origin: &str, slug: &str, table: i64) -> String {
    format!("{origin}/m/{slug}?{}", sign::table_query(slug, table))
}

/// The table's QR (SVG), with the restaurant's mark in the middle.
pub fn table_qr_svg(r: &Restaurant, origin: &str, table: i64, standalone: bool) -> String {
    crate::qr::svg(&table_url(origin, &r.slug, table), r.logo_svg.as_deref().unwrap_or(crate::qr::LEAF_MARK), "#26301b", "#fffdf9", standalone)
}

/// Table cards per sheet page: each QR code costs CPU to draw the first time (free plan: 10 ms
/// per request), so longer ranges are split into pages.
pub const QR_PAGE: i64 = 20;

/// Printable sheet of table cards (A4, four per page): cut, fold and stand on the table.
/// `range`: the tables asked for; `page`: (this page, page count); `svgs`: this page's codes.
pub fn qr_sheet(r: &Restaurant, origin: &str, range: (i64, i64), page: (i64, i64), svgs: &[(i64, String)]) -> Markup {
    let (from, to) = range;
    let (p, pages) = page;
    let host = origin.split("://").nth(1).unwrap_or(origin);
    let span = |p: i64| {
        let a = from + (p - 1) * QR_PAGE;
        let b = (a + QR_PAGE - 1).min(to);
        if a == b { format!("mesa {a}") } else { format!("mesas {a}–{b}") }
    };
    let link = |p: i64| format!("?de={from}&ate={to}&pag={p}");
    layout(
        &format!("QR das mesas · {}", r.name),
        "page-qr",
        html! {
            header class="top no-print" {
                div class="top-l" { (back_link(&format!("/admin/{}", r.slug), "Painel")) h1 class="brand" { (leaf()) span { (r.name) " · QR das mesas" } } }
                (settings(Lang::Pt, None))
            }
            main class="wrap" {
                section class="qr-tools no-print" {
                    form method="get" class="qr-range" {
                        label { "Da mesa" input type="number" name="de" value=(from) min="1" max="999" inputmode="numeric"; }
                        label { "até a mesa" input type="number" name="ate" value=(to) min="1" max="999" inputmode="numeric"; }
                        button class="btn ghost" type="submit" { "Atualizar" }
                        button class="btn" type="button" data-print { "Imprimir" }
                    }
                    p class="muted small" { "Imprima em papel firme (180 g ou mais), recorte na linha pontilhada e apoie num display de mesa (porta-cartão de acrílico). Quatro mesas por folha A4. Até " (QR_PAGE) " mesas por página: imprima uma página de cada vez." }
                    @if pages > 1 {
                        nav class="qr-pages" aria-label="Páginas de mesas" {
                            @if p > 1 { a class="btn ghost" rel="prev" href=(link(p - 1)) { "‹ Anterior (" (span(p - 1)) ")" } }
                            span class="muted small" aria-current="page" { "Página " (p) " de " (pages) " · " (span(p)) }
                            @if p < pages { a class="btn ghost" rel="next" href=(link(p + 1)) { "Próxima (" (span(p + 1)) ") ›" } }
                        }
                    }
                }
                div class="qr-sheet" {
                    @for (t, svg) in svgs {
                        @let t = *t;
                        article class="qr-card" {
                            p class="qc-name" { (r.name) }
                            p class="qc-table" { "Mesa " b { (t) } }
                            div class="qc-code" { (PreEscaped(svg)) }
                            p class="qc-cta" { "Aponte a câmera do celular" }
                            p class="qc-sub" { "Veja os pratos em 3D, no tamanho real, aqui na sua mesa." }
                            // the typed-in fallback must work like the code: signed link, without the scheme
                            p class="qc-url" { (host) "/m/" (r.slug) "?" (crate::sign::table_query(&r.slug, t)) }
                            a class="qc-dl no-print" href={"/admin/" (r.slug) "/qr/mesa-" (t) ".svg"} download aria-label={"Baixar SVG da mesa " (t)} { "Baixar SVG" }
                        }
                    }
                }
            }
        },
        &["/static/admin.js"],
    )
}

// ---------- login ----------

pub struct LoginQ {
    pub next: Option<String>,
    pub erro: Option<String>,
}

pub fn login_page(q: LoginQ) -> Markup {
    layout(
        "Entrar · Mesa Viva",
        "page-login",
        html! {
            link rel="stylesheet" href={"/static/sketches.css?v=" (crate::ASSET_V)};
            script src={"/static/sketches.js?v=" (crate::ASSET_V)} defer {}
            main class="wrap login-wrap" {
                header class="head-row" { div class="brand" { (leaf()) span { "Mesa Viva" } } (settings(Lang::Pt, None)) }
                // Same photo band as the menu and landing heroes; the form sits on a cream card on top.
                section class="login-band" {
                    img class="hero-img" src="/static/photos/hero/login-800.webp"
                        srcset="/static/photos/hero/login-800.webp 800w, /static/photos/hero/login-1600.webp 1600w"
                        sizes="(min-width: 1000px) 960px, 100vw" alt="" width="1600" height="1067" fetchpriority="high" decoding="async";
                    svg class="hero-stamp" viewBox="0 0 120 120" aria-hidden="true" {
                        defs { path id="login-stamp-ring" d="M60 60m-46 0a46 46 0 1 1 92 0a46 46 0 1 1-92 0" {} }
                        circle cx="60" cy="60" r="57" fill="none" stroke="currentColor" stroke-width="1" opacity=".55" {}
                        g class="hero-stamp-turn" { text { textPath href="#login-stamp-ring" { "MESA VIVA · ÁREA DA EQUIPE · " } } }
                        g transform="translate(48 48)" { path d="M5 19c0-8 5-14 14-14 0 9-6 14-14 14Zm0 0 8-8" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" {} }
                    }
                    div class="login-copy" {
                        p class="hero-kicker" { "Área da equipe" }
                        h1 class="display" { "Bem-vindo de volta. " em { "A casa está pronta." } }
                        p class="hero-sub" { "Entre para ver as mesas, a cozinha e o painel do restaurante." }
                    }
                    div class="login-card" {
                        h2 { "Entrar" }
                        @match q.erro.as_deref() {
                            Some("2") => p class="error" role="alert" { "Muitas tentativas. Espere 15 minutos e tente de novo." },
                            Some("3") => p class="error" role="alert" { "Muitas tentativas em pouco tempo. Aguarde um minuto e tente de novo." },
                            Some(_) => p class="error" role="alert" { "Usuário ou senha incorretos." },
                            None => {},
                        }
                        form method="post" action="/login" {
                            label { "Usuário" input type="text" name="username" id="username" autocomplete="username" autocapitalize="none" spellcheck="false" required autofocus; }
                            label { "Senha" input type="password" name="password" id="password" autocomplete="current-password" required; }
                            input type="hidden" name="next" value=(q.next.unwrap_or_else(|| "/".into()));
                            button class="btn wide" type="submit" { "Entrar" }
                        }
                    }
                }
            }
        },
        &[],
    )
}

pub(crate) fn logout_form() -> Markup {
    html! { form method="post" action="/logout" class="logout" { button class="chip" type="submit" { "Sair" } } }
}


// ---------- staff ----------

pub fn staff_page(m: &Menu) -> Markup {
    let cfg = serde_json::json!({ "r": m.restaurant.slug, "modeC": m.restaurant.mode_c,
        "dishes": m.dishes.iter().map(|d| serde_json::json!({"id": d.id, "name": d.name, "cat": d.category, "price": d.price_cents, "soldOut": d.sold_out})).collect::<Vec<_>>() });
    // Installable as an app on the waiter/kitchen tablet (manifest + /sw.js via static/pwa.js).
    let head = html! {
        link rel="manifest" href={"/staff/" (m.restaurant.slug) "/manifest.webmanifest"};
        link rel="apple-touch-icon" href="/static/apple-touch-icon.png";
        meta name="mobile-web-app-capable" content="yes";
        meta name="apple-mobile-web-app-capable" content="yes";
        meta name="apple-mobile-web-app-title" content="Equipe";
    };
    layout_head(
        &format!("Equipe · {}", m.restaurant.name),
        "page-staff",
        html! {
            header class="top" {
                div class="top-l" { (back_link("/", "Início")) h1 class="brand" { (leaf()) span { (m.restaurant.name) " · Equipe" } } }
                div class="links" {
                    span class="pill" id="clock" { (hm(crate::now_ms())) }
                    button class="chip install" id="install" type="button" hidden {
                        svg viewBox="0 0 24 24" aria-hidden="true" { path d="M12 4v11m-4.5-4.5L12 15l4.5-4.5M5 19.5h14" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" {} }
                        "Instalar no tablet"
                    }
                    (settings(Lang::Pt, None))
                    (logout_form())
                }
            }
            main class="wrap staff" {
                div class="hint install-tip" id="ios-tip" hidden {
                    p {
                        "Use como app no iPad: toque em Compartilhar "
                        svg viewBox="0 0 24 24" role="img" aria-label="(ícone de compartilhar)" { path d="M12 3v12M8 7l4-4 4 4M6 11H5v10h14V11h-1" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" {} }
                        " e depois em " strong { "Adicionar à Tela de Início" } "."
                    }
                    button class="chip" type="button" data-dismiss { "Entendi" }
                }
                nav class="ops-links" aria-label="Telas da equipe" {
                    a class="btn" href={"/staff/" (m.restaurant.slug) "/garcom"} { (tray()) "Garçom" }
                    a class="btn" href={"/staff/" (m.restaurant.slug) "/cozinha"} { (pot()) "Cozinha" }
                }
                section class="panel" {
                    h2 { "Chamados e pedidos do celular" }
                    ul id="feed" class="feed" { li class="muted" { "Carregando…" } }
                }
                @if m.restaurant.mode_c {
                    section class="panel" {
                        h2 { "Lançar pedido da mesa" }
                        p class="muted small" { "Toque na mesa, depois nos pratos pedidos. Cada toque soma 1." }
                        div class="tables" id="tables" {}
                        div class="tapgrid" id="tapgrid" {}
                        div class="tapbar" { span id="tapsum" class="muted" { "Nenhum item" } button class="btn" id="tapsend" type="button" disabled { "Lançar" } }
                    }
                }
                section class="panel" {
                    h2 { "Esgotados de hoje" }
                    p class="muted small" { "Toque no prato para marcar como esgotado; ele some do pedido pelo celular na hora. Toque de novo quando voltar." }
                    // Rendered here (not by staff.js) so the page does not jump when the first poll lands.
                    div id="soldout" class="toggles" {
                        @for d in &m.dishes {
                            label class={"check so" @if d.sold_out {" on"}} for={"so-" (d.id)} {
                                input type="checkbox" id={"so-" (d.id)} data-d=(d.id) checked[d.sold_out];
                                span class="so-name" { (d.name) }
                                span class="so-state" aria-hidden="true" { @if d.sold_out { "Esgotado" } @else { "Disponível" } }
                            }
                        }
                    }
                }
            }
            div id="toast" class="toast" role="status" aria-live="polite" {}
            script id="cfg" type="application/json" { (PreEscaped(sec::json_for_script(&cfg.to_string()))) }
        },
        &["/static/staff.js", "/static/pwa.js"],
        head,
    )
}

// ---------- owner dashboard ----------

/// "14:05" in Brazil time.
fn hm(ms: i64) -> String {
    let m = (ms + TZ_OFFSET_MS).rem_euclid(DAY_MS) / 60_000;
    format!("{:02}:{:02}", m / 60, m % 60)
}

/// Signed in, but this account has no access to that restaurant (or that part of it).
pub fn forbidden_page() -> Markup {
    layout(
        "Mesa Viva · Sem acesso",
        "page-error",
        html! {
            main class="wrap narrow" {
                header class="brand" { (leaf()) span { "Mesa Viva" } }
                h1 { "Sem acesso" }
                p { "Esta conta não tem permissão para esta página. Peça ao dono do restaurante (ou à equipe Mesa Viva) para liberar o acesso." }
                p { a class="btn" href="/" { "Início" } " " a class="btn ghost" href="/login" { "Entrar com outra conta" } }
            }
        },
        &[],
    )
}

/// "2026-11-27" -> "27/11/2026" (dates on Brazilian screens read day first).
fn br_date(iso: &str) -> String {
    let p: Vec<&str> = iso.split('-').collect();
    if p.len() == 3 { format!("{}/{}/{}", p[2], p[1], p[0]) } else { iso.to_string() }
}

/// 404 for a page (a mistyped link, an old or wrong QR code), instead of a bare text line.
/// `diner` (/m/...): says it in English too, like the diner error page.
pub fn not_found_page(diner: bool) -> Markup {
    layout(
        if diner { "Cardápio não encontrado" } else { "Mesa Viva · Página não encontrada" },
        "page-error",
        html! {
            main class="wrap narrow" {
                header class="brand" { (leaf()) span { "Mesa Viva" } }
                @if diner {
                    h1 { "Cardápio não encontrado" }
                    p { "Este link não leva a um cardápio. Confira o QR code da mesa ou peça ajuda ao garçom." }
                    p class="muted" lang="en" { "This link does not lead to a menu. Check the table's QR code or ask your server." }
                } @else {
                    h1 { "Página não encontrada" }
                    p { "Este endereço não existe ou mudou. Confira o link ou volte ao início." }
                    p { a class="btn" href="/" { "Início" } }
                }
            }
        },
        &[],
    )
}

/// Shown instead of a bare "internal error": what happened and what to do.
/// `diner` (the /m/ menu): a neutral note only; the quota and plan explanation is for the owner
/// and staff pages.
pub fn error_page(quota: bool, diner: bool) -> Markup {
    if diner {
        return layout(
            "Cardápio indisponível",
            "page-error",
            html! {
                main class="wrap narrow" {
                    header class="brand" { (leaf()) span { "Mesa Viva" } }
                    h1 { "Cardápio indisponível no momento" }
                    p { "Tente de novo em alguns segundos ou peça o cardápio ao garçom." }
                    p class="muted" lang="en" { "The menu is unavailable right now. Please try again in a few seconds or ask your server." }
                    p { a class="btn" href="" { "Tentar de novo" } }
                }
            },
            &[],
        );
    }
    layout(
        "Mesa Viva · Instabilidade",
        "page-error",
        html! {
            main class="wrap narrow" {
                header class="brand" { (leaf()) span { "Mesa Viva" } }
                h1 { @if quota { "Sistema em pausa por hoje" } @else { "Algo deu errado" } }
                @if quota {
                    p { "O banco de dados gratuito atingiu o limite diário de leituras. Tudo volta automaticamente à meia-noite UTC (21h em Brasília)." }
                    p class="muted" { "Nenhum dado foi perdido. Para não depender desse limite, o plano pago da Cloudflare custa US$ 5 por mês." }
                } @else {
                    p { "Não conseguimos carregar esta página agora. Tente de novo em alguns segundos." }
                }
                p { a class="btn" href="" { "Tentar de novo" } }
            }
        },
        &[],
    )
}

fn pct(x: f64) -> String {
    format!("{:.0}%", x * 100.0)
}

fn weekly_chart(r: &analytics::Report) -> Markup {
    let weeks = &r.weeks;
    if weeks.len() < 2 {
        return html! { p class="muted" { "O gráfico semanal aparece depois de duas semanas de dados." } };
    }
    let (w, h, pl, pr, pt, pb) = (640.0, 220.0, 40.0, 70.0, 12.0, 34.0);
    let maxv = weeks.iter().map(|x| x.attach_on.max(x.attach_off)).fold(0.1f64, f64::max);
    let maxv = ((maxv * 10.0).ceil() / 10.0).min(1.0);
    let steps = (maxv * 10.0).round() as i64;
    let x = |i: usize| pl + (w - pl - pr) * i as f64 / (weeks.len() - 1) as f64;
    let y = |v: f64| pt + (h - pt - pb) * (1.0 - v / maxv);
    let path = |f: &dyn Fn(&analytics::Week) -> f64| {
        weeks.iter().enumerate().map(|(i, wk)| format!("{}{:.1},{:.1}", if i == 0 { "M" } else { "L" }, x(i), y(f(wk)))).collect::<String>()
    };
    let last = weeks.len() - 1;
    let stride = if steps > 6 { 2 } else { 1 };
    let ticks: Vec<f64> = (0..=steps).step_by(stride).map(|i| i as f64 / 10.0).collect();
    html! {
        figure class="chart" {
            figcaption { "Sobremesa por mesa, semana a semana" }
            div class="legend" {
                span { i class="sw on" {} "Dias com 3D" }
                span { i class="sw off" {} "Dias sem 3D" }
            }
            div class="chart-box" {
                svg viewBox={"0 0 " (w) " " (h)} role="img" aria-label="Taxa de sobremesa por semana, dias com e sem 3D" {
                    @for t in &ticks {
                        line class="grid" x1=(pl) x2=(w - pr) y1=(y(*t)) y2=(y(*t)) {}
                        text class="axis" x=(pl - 6.0) y=(y(*t) + 4.0) text-anchor="end" { (pct(*t)) }
                    }
                    @for i in 0..weeks.len() {
                        @if i % ((weeks.len() + 5) / 6).max(1) == 0 || i == last {
                            text class="axis" x=(x(i)) y=(h - 10.0) text-anchor="middle" { (format!("S{}", i + 1)) }
                        }
                    }
                    path class="ln off" d=(path(&|wk| wk.attach_off)) {}
                    path class="ln on" d=(path(&|wk| wk.attach_on)) {}
                    @for (i, wk) in weeks.iter().enumerate() {
                        circle class="pt off" cx=(x(i)) cy=(y(wk.attach_off)) r="4" {}
                        circle class="pt on" cx=(x(i)) cy=(y(wk.attach_on)) r="4" {}
                        rect class="hit" x=(x(i) - 14.0) y=(pt) width="28" height=(h - pt - pb)
                            data-tip=(format!("{} · com 3D {} ({} mesas) · sem 3D {} ({} mesas)", wk.label, pct(wk.attach_on), wk.checks_on, pct(wk.attach_off), wk.checks_off)) {}
                    }
                    text class="dl" x=(x(last) + 8.0) y=(y(weeks[last].attach_on) + 4.0) { "com 3D" }
                    text class="dl" x=(x(last) + 8.0) y=(y(weeks[last].attach_off) + 4.0) { "sem 3D" }
                }
                div class="tip" hidden {}
            }
            details class="table-view" {
                summary { "Ver como tabela" }
                table {
                    thead { tr { th { "Semana" } th { "Com 3D" } th { "Mesas" } th { "Sem 3D" } th { "Mesas" } } }
                    tbody {
                        @for wk in weeks {
                            tr { td { (wk.label) } td { (pct(wk.attach_on)) } td { (wk.checks_on) } td { (pct(wk.attach_off)) } td { (wk.checks_off) } }
                        }
                    }
                }
            }
        }
    }
}

#[derive(Deserialize, Default)]
pub struct AdminQ {
    pub days: Option<i64>,
    pub to: Option<String>,
    pub salvo: Option<String>,
}

pub fn admin_page(m: &Menu, r: &analytics::Report, q: &AdminQ, origin: &str) -> Markup {
    let rest = &m.restaurant;
    let days = q.days.unwrap_or(28);
    let to_param = q.to.clone().map(|t| format!("&to={t}")).unwrap_or_default();
    let ci_ok = r.uplift_ci95.0.is_finite();
    let mut dishes = r.dishes.clone();
    dishes.sort_by(|a, b| b.views.cmp(&a.views));
    let total_tier: i64 = r.tiers.iter().map(|t| t.1).sum();
    layout_with(
        &format!("Painel · {}", rest.name),
        "page-admin",
        html! {
            header class="top" {
                div class="top-l" { (back_link("/", "Início")) h1 class="brand" { (leaf()) span { (rest.name) " · Painel" } } }
                nav class="range" {
                    @for d in [7, 28, 56] {
                        a class={"chip" @if d == days {" on"}} href={"?days=" (d) (to_param)} { (d) " dias" }
                    }
                    a class="chip live-link" href={"/admin/" (rest.slug) "/ao-vivo"} { i class="dot" {} "Ao vivo" }
                    a class="chip" href={"/admin/" (rest.slug) "/vendas"} { "Vendas" }
                    a class="chip" href={"/admin/" (rest.slug) "/impostos"} { "Impostos" }
                    a class="chip" href={"/admin/" (rest.slug) "/custos"} { "Custos" }
                    (settings(Lang::Pt, None))
                    (logout_form())
                }
            }
            main class="wrap admin" {
                @if q.salvo.is_some() { p class="ok" { "Configurações salvas." } }
                p class="muted" { (br_date(&r.from_day)) " a " (br_date(&r.to_day)) " · " (r.checks) " mesas · " (r.sessions) " acessos ao cardápio" }
                p class="muted small" { "Números calculados às " (hm(r.generated_ms)) " (horário de Brasília); atualizam a cada " (analytics::CACHE_MIN) " minutos." }
                section class="kpis" {
                    div class="kpi" {
                        span class="k" { "Receita extra com 3D" }
                        strong { @if ci_ok { (brl0(r.incremental_revenue_cents as i64)) } @else { "—" } }
                        span class="s" { @if ci_ok { "faixa provável " (brl0(r.incremental_ci95.0 as i64)) " a " (brl0(r.incremental_ci95.1 as i64)) } @else { "precisa de dias com e sem 3D" } }
                    }
                    div class="kpi" {
                        span class="k" { "Sobremesa por mesa" }
                        strong { (pct(r.ar_on.dessert_attach)) " vs " (pct(r.ar_off.dessert_attach)) }
                        span class="s" { "com 3D vs sem 3D (" (format!("{:+.1}", r.uplift_dessert_pp)) " p.p.)" }
                    }
                    div class="kpi" {
                        span class="k" { "Ticket médio" }
                        strong { (brl(r.ar_on.avg_ticket_cents as i64)) }
                        span class="s" { "com 3D · sem 3D " (brl(r.ar_off.avg_ticket_cents as i64)) }
                    }
                    div class="kpi" {
                        span class="k" { "Mesas que abriram o cardápio" }
                        strong { (pct(r.checks_with_scan)) }
                        span class="s" { "das " (r.checks) " mesas com venda registrada" }
                    }
                }
                section class="panel" { (weekly_chart(&r)) }
                section class="panel" {
                    h2 { "Olharam muito, pediram pouco" }
                    @if r.leaks.is_empty() {
                        p class="muted" { "Nenhum prato fora da curva neste período." }
                    } @else {
                        ul class="leaks" {
                            @for l in &r.leaks {
                                li {
                                    strong { (l.name) }
                                    span { (l.views) " viram · " (pct(l.conversion)) " pediram · " (format!("{:.0}", l.avg_dwell_s)) " s de leitura" }
                                    em { (l.leak_hint.clone().unwrap_or_default()) }
                                }
                            }
                        }
                    }
                }
                section class="panel" {
                    h2 { "Pratos" }
                    div class="scroll" tabindex="0" role="region" aria-label="Tabela de pratos (role para o lado para ver todas as colunas)" {
                        table class="dt" {
                            thead { tr {
                                th { "Prato" } th class="n" { "Viram" } th class="n" { "Em 3D" } th class="n" { "Na mesa (AR)" }
                                th class="n" { "Leitura" } th class="n" { "Pediram" } th class="n" { "Vendidos" } th { "Matriz" }
                            } }
                            tbody {
                                @for d in &dishes {
                                    tr {
                                        td { (d.name) @if d.has_3d { " " span class="tag" { "3D" } } }
                                        td class="n" { (d.views) }
                                        td class="n" { @if d.has_3d { (d.views_3d) } @else { "—" } }
                                        td class="n" { @if d.has_3d { (d.ar_opens) } @else { "—" } }
                                        td class="n" { (format!("{:.0} s", d.avg_dwell_s)) }
                                        td class="n" { (pct(d.conversion)) }
                                        td class="n" { (d.qty_sold) }
                                        td { (d.quadrant) }
                                    }
                                }
                            }
                        }
                    }
                    p class="muted small" { "Matriz: Estrela = vende bem e dá margem. Quebra-cabeça = dá margem mas vende pouco (candidato a 3D ou destaque). Burro de carga = vende mas margem baixa. Cão = rever." }
                }
                div class="two" {
                    section class="panel" {
                        h2 { "Celulares dos clientes" }
                        ul class="tiers" {
                            @for (t, n, ms) in &r.tiers {
                                li {
                                    span { (tier_label(t)) }
                                    span class="bar-h" { i style=(format!("width:{:.0}%", if total_tier > 0 { *n as f64 * 100.0 / total_tier as f64 } else { 0.0 })) {} }
                                    span class="n" { (pct(if total_tier > 0 { *n as f64 / total_tier as f64 } else { 0.0 })) @if *ms > 0.0 { " · " (format!("{:.1}", ms / 1000.0)) " s" } }
                                }
                            }
                        }
                    }
                    section class="panel" {
                        h2 { "Origem das vendas" }
                        ul class="tiers" {
                            @for (s, n) in &r.sources {
                                li { span { (match s.as_str() { "A" => "A · Celular", "B" => "B · Caixa (POS)", "I" => "iFood (portal)", _ => "C · Garçom" }) } span class="n" { (n) " itens" } }
                            }
                            @if r.unmatched_lines > 0 { li { span { "Itens do caixa sem prato no cardápio" } span class="n" { (r.unmatched_lines) } } }
                        }
                        a class="btn ghost" href={"/admin/" (rest.slug) "/whatsapp?days=" (days) (to_param)} { "Resumo para WhatsApp" }
                    }
                }
                section class="panel qr-panel" {
                    div class="qr-preview" { (PreEscaped(table_qr_svg(rest, origin, 1, false))) }
                    div {
                        h2 { "QR das mesas" }
                        p class="muted" { "Cada mesa tem o próprio QR, com a marca do restaurante no centro. O cliente aponta a câmera e o cardápio abre já com o número da mesa, para chamar o garçom e pedir." }
                        form method="get" action={"/admin/" (rest.slug) "/qr"} class="qr-range" {
                            label { "Da mesa" input type="number" name="de" value="1" min="1" max="999" inputmode="numeric"; }
                            label { "até a mesa" input type="number" name="ate" value="20" min="1" max="999" inputmode="numeric"; }
                            button class="btn" type="submit" { "Ver cartões para imprimir" }
                        }
                    }
                }
                div class="two" {
                    section class="panel" {
                        h2 { "Vendas do caixa (B)" }
                        p class="muted small" { "Importe o relatório do caixa e do iFood, associe itens sem cadastro e confira o fechamento de cada dia." }
                        a class="btn" href={"/admin/" (rest.slug) "/vendas"} { "Abrir Vendas" }
                    }
                    section class="panel" {
                        h2 { "Configurações" }
                        form method="post" action={"/admin/" (rest.slug) "/settings"} class="settings" {
                            label class="check" { input type="checkbox" name="mode_a" checked[rest.mode_a]; " A · Cliente pede pelo celular" }
                            label class="check" { input type="checkbox" name="mode_b" checked[rest.mode_b]; " B · Importar vendas do caixa" }
                            label class="check" { input type="checkbox" name="mode_c" checked[rest.mode_c]; " C · Garçom lança no tablet" }
                            label { "Experimento 3D"
                                select name="ar_schedule" {
                                    option value="switchback" selected[rest.ar_schedule == "switchback"] { "Alternar por dia (medir o ganho)" }
                                    option value="on" selected[rest.ar_schedule == "on"] { "Sempre ligado (10% de controle)" }
                                    option value="off" selected[rest.ar_schedule == "off"] { "Desligado" }
                                }
                            }
                            button class="btn" type="submit" { "Salvar" }
                        }
                    }
                }
            }
        },
        &["/static/admin.js", "/static/fx.js"],
        &["/static/fx.css"],
    )
}

fn tier_label(t: &str) -> &str {
    match t {
        "quick-look" => "iPhone · AR (Quick Look)",
        "scene-viewer" => "Android · AR (Scene Viewer)",
        "webxr" => "AR no navegador (WebXR)",
        "3d" => "Só 3D (sem AR)",
        "photo" => "Só foto (aparelho antigo)",
        _ => "Não abriu 3D",
    }
}

pub fn whatsapp_page(slug: &str, r: &analytics::Report) -> Markup {
    let text = analytics::whatsapp_text(r);
    layout(
        "Resumo para WhatsApp",
        "page-admin",
        html! {
            main class="wrap narrow" {
                header class="head-row" { div class="top-l" { (back_link(&format!("/admin/{slug}"), "Painel")) h1 class="brand" { (leaf()) span { "Resumo da semana" } } } (settings(Lang::Pt, None)) }
                pre class="wa" id="wa" { (text) }
                div class="links" {
                    a class="btn" href={"https://wa.me/?text=" (urlenc(&text))} target="_blank" rel="noopener" { "Abrir no WhatsApp" }
                    a class="btn ghost" href={"/admin/" (slug)} data-back { "Voltar ao painel" }
                }
            }
        },
        &[],
    )
}

// ---------- live operations: waiter, kitchen, owner board ----------

/// Serving tray with a cloche (waiter).
fn tray() -> Markup {
    html! {
        svg class="ico" viewBox="0 0 24 24" aria-hidden="true" {
            path d="M3 18h18M5 18a7 7 0 0 1 14 0M12 8V6m-2 0h4" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" {}
        }
    }
}

/// Cooking pot (kitchen).
fn pot() -> Markup {
    html! {
        svg class="ico" viewBox="0 0 24 24" aria-hidden="true" {
            path d="M4 10h16v6a4 4 0 0 1-4 4H8a4 4 0 0 1-4-4v-6Zm-2 0h2m16 0h2M9 6c0-1 1-1 1-2m4 2c0-1 1-1 1-2" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" {}
        }
    }
}

/// `/staff/<slug>/garcom` (calls + orders ready to take to the tables, grouped by table) and
/// `/staff/<slug>/cozinha` (kitchen tickets: table + items only). Filled by static/ops.js.
pub fn ops_page(r: &Restaurant, view: &str) -> Markup {
    let kitchen = view == "cozinha";
    let label = if kitchen { "Cozinha" } else { "Garçom" };
    let cfg = serde_json::json!({ "r": r.slug, "view": view });
    layout(
        &format!("{label} · {}", r.name),
        &format!("page-staff page-ops ops-{view}"),
        html! {
            header class="top" {
                div class="top-l" { (back_link(&format!("/staff/{}", r.slug), "Equipe")) h1 class="brand" { (leaf()) span { (r.name) " · " (label) } } }
                div class="links" {
                    span class="pill" id="count" { "…" }
                    span class="pill" id="clock" { (hm(crate::now_ms())) }
                    (settings(Lang::Pt, None))
                }
            }
            main class="wrap ops" {
                p class="muted small ops-note" {
                    @if kitchen { "Pedidos novos e em preparo. Toque em Começar ao preparar e em Pronto quando sair da cozinha: o garçom vê na hora." }
                    @else { "Chamados das mesas e pedidos prontos para levar. Atenção: esperando há mais de 5 min. Atrasado: mais de 10 min." }
                }
                div id="board" class={"ops-board" @if kitchen {" tickets"} @else {" tables-board"}} { p class="muted" { "Carregando…" } }
            }
            div id="toast" class="toast" role="status" aria-live="polite" {}
            script id="cfg" type="application/json" { (PreEscaped(cfg.to_string().replace("</", "<\\/"))) }
        },
        &["/static/ops.js"],
    )
}

/// `/admin/<slug>/ao-vivo`: owner's read-only live board.
pub fn live_page(r: &Restaurant) -> Markup {
    let cfg = serde_json::json!({ "r": r.slug, "view": "live" });
    layout(
        &format!("Ao vivo · {}", r.name),
        "page-admin page-ops ops-live",
        html! {
            header class="top" {
                div class="top-l" { (back_link(&format!("/admin/{}", r.slug), "Painel")) h1 class="brand" { (leaf()) span { (r.name) " · Ao vivo" } } }
                div class="links" { span class="pill" id="clock" { (hm(crate::now_ms())) } (settings(Lang::Pt, None)) (logout_form()) }
            }
            main class="wrap ops" {
                p class="muted small ops-note" { "Atualiza sozinho a cada 10 segundos. Só leitura: garçom e cozinha mudam o status nas telas deles." }
                section class="kpis" id="counts" {}
                section class="panel" {
                    h2 { "Tempos médios de hoje" }
                    div class="kpis" id="avgs" { p class="muted" { "Calculando…" } }
                }
                section class="panel" {
                    h2 { "Mesas agora" }
                    div id="tables-live" class="live-tables" { p class="muted" { "Carregando…" } }
                }
                section class="panel" {
                    h2 { "Últimas 20 mudanças" }
                    ol id="events" class="events" {}
                }
            }
            script id="cfg" type="application/json" { (PreEscaped(cfg.to_string().replace("</", "<\\/"))) }
        },
        &["/static/ops.js"],
    )
}
