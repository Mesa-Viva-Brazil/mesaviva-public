//! Diner-facing languages: Portuguese (default), English and Spanish.
//! The landing page (`/`), the diner menu (`/m/<slug>`) and `/creditos` are translated; staff,
//! owner and login stay Portuguese but still offer the choice (the "Idioma e tema" popover, which
//! writes the same `mv_lang` cookie from static/settings.js).
//! Choice order: `?lang=` > `mv_lang` cookie > `Accept-Language` > Portuguese.
//! Dish content comes from the `dish_i18n` table (see migrations/0004_i18n.sql); everything
//! else is in this file. The menu's JS strings travel in the page's `cfg` JSON (`cfg.tx`).

use worker::{Headers, Url};

pub const COOKIE: &str = "mv_lang";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Pt,
    En,
    Es,
}

impl Lang {
    pub const ALL: [Lang; 3] = [Lang::Pt, Lang::En, Lang::Es];

    pub fn code(self) -> &'static str {
        match self {
            Lang::Pt => "pt",
            Lang::En => "en",
            Lang::Es => "es",
        }
    }

    /// Value for `<html lang>` and `Content-Language`.
    pub fn tag(self) -> &'static str {
        match self {
            Lang::Pt => "pt-BR",
            Lang::En => "en",
            Lang::Es => "es",
        }
    }

    /// Name of the language in itself (switcher label for screen readers).
    pub fn endonym(self) -> &'static str {
        match self {
            Lang::Pt => "Português",
            Lang::En => "English",
            Lang::Es => "Español",
        }
    }

    /// "pt", "pt-BR", "EN-us", "es_AR" ... -> language; anything else -> None.
    pub fn parse(s: &str) -> Option<Lang> {
        let primary = s.trim().split(['-', '_']).next().unwrap_or("").to_ascii_lowercase();
        match primary.as_str() {
            "pt" => Some(Lang::Pt),
            "en" => Some(Lang::En),
            "es" => Some(Lang::Es),
            _ => None,
        }
    }
}

/// Best supported language in an `Accept-Language` header (highest q wins, ties keep order).
pub fn from_accept_language(h: &str) -> Option<Lang> {
    let mut best: Option<(f32, Lang)> = None;
    for part in h.split(',').take(20) {
        let mut it = part.split(';');
        let Some(lang) = Lang::parse(it.next().unwrap_or("")) else { continue };
        let q = it
            .find_map(|p| p.trim().strip_prefix("q=").and_then(|v| v.trim().parse::<f32>().ok()))
            .unwrap_or(1.0);
        if q > 0.0 && best.map(|(bq, _)| q > bq).unwrap_or(true) {
            best = Some((q, lang));
        }
    }
    best.map(|(_, l)| l)
}

fn cookie_lang(h: &Headers) -> Option<Lang> {
    let c = h.get("cookie").ok()??;
    c.split(';').find_map(|kv| {
        let (k, v) = kv.trim().split_once('=')?;
        if k == COOKIE { Lang::parse(v) } else { None }
    })
}

/// The visitor's language and whether it was picked just now (`?lang=`), so the cookie is set.
pub fn pick(h: &Headers, url: &Url) -> (Lang, bool) {
    if let Some(l) = url.query_pairs().find(|(k, _)| k == "lang").and_then(|(_, v)| Lang::parse(&v)) {
        return (l, true);
    }
    let l = cookie_lang(h)
        .or_else(|| h.get("accept-language").ok().flatten().and_then(|a| from_accept_language(&a)))
        .unwrap_or(Lang::Pt);
    (l, false)
}

/// Remembers the choice for a year. Not HttpOnly: it holds nothing secret.
pub fn set_cookie(l: Lang, secure: bool) -> String {
    format!("{COOKIE}={}; Path=/; Max-Age=31536000; SameSite=Lax{}", l.code(), if secure { "; Secure" } else { "" })
}

/// Switcher targets: the same page and query (table, demo flags) with `lang` replaced.
pub fn switch_links(url: &Url) -> Vec<(Lang, String)> {
    Lang::ALL
        .iter()
        .map(|&l| {
            let mut s = url::form_urlencoded::Serializer::new(String::new());
            for (k, v) in url.query_pairs().filter(|(k, _)| k != "lang") {
                s.append_pair(&k, &v);
            }
            s.append_pair("lang", l.code());
            (l, format!("{}?{}", url.path(), s.finish()))
        })
        .collect()
}

/// Menu categories are stored in Portuguese (analytics relies on it); translate for display only.
pub fn category(l: Lang, pt: &str) -> &str {
    match (l, pt) {
        (Lang::En, "Principais") => "Mains",
        (Lang::En, "Sobremesas") => "Desserts",
        (Lang::En, "Bebidas") => "Drinks",
        (Lang::Es, "Principais") => "Principales",
        (Lang::Es, "Sobremesas") => "Postres",
        (Lang::Es, "Bebidas") => "Bebidas",
        _ => pt,
    }
}

/// Server-rendered text of the diner menu and the photo credits page.
pub struct T {
    pub menu_title: &'static str,
    pub home: &'static str,
    pub table: &'static str,
    pub language: &'static str,
    pub eyebrow: &'static str,
    pub display: &'static str,
    pub display_em: &'static str,
    pub hint: &'static str,
    /// One line under the hero headline (photo hero).
    pub hero_sub: &'static str,
    pub categories: &'static str,
    pub view: &'static str,
    pub view_3d: &'static str,
    pub sold_out: &'static str,
    pub more: &'static str,
    pub foot_title: &'static str,
    pub foot_order_here: &'static str,
    pub foot_order_waiter: &'static str,
    pub foot_allergies: &'static str,
    pub privacy: &'static str,
    pub credits: &'static str,
    pub close: &'static str,
    pub call: &'static str,
    pub view_order: &'static str,
    pub your_order: &'static str,
    pub total: &'static str,
    pub send: &'static str,
    pub confirm: &'static str,
    pub credits_note: &'static str,
    /// Header control that opens the language and theme popover (also its dialog label).
    pub settings: &'static str,
    pub appearance: &'static str,
    pub theme_auto: &'static str,
    pub theme_light: &'static str,
    pub theme_dark: &'static str,
}

/// Strings menu.js shows (sheet, 3D/AR, cart, toasts). Sent as `cfg.tx` (`cfg.t` is the table number).
pub struct Js {
    pub size: &'static str,
    pub view_3d: &'static str,
    pub sold_out: &'static str,
    pub add: &'static str,
    pub spinning: &'static str,
    pub loading: &'static str,
    pub in_3d: &'static str,
    pub ar: &'static str,
    pub rotate: &'static str,
    pub added: &'static str,
    pub less: &'static str,
    pub more: &'static str,
    pub view_order: &'static str,
    pub sent: &'static str,
    pub sold_out_now: &'static str,
    pub offline: &'static str,
    pub called: &'static str,
    // live status tracker after calling the waiter / ordering from the phone
    pub call_sent: &'static str,
    pub your_call: &'static str,
    pub your_order: &'static str,
    pub close: &'static str,
    /// dots: Recebido · Visto · A caminho · Atendido
    pub call_steps: [&'static str; 4],
    /// dots: Recebido · Confirmado · Preparando · Pronto · Entregue ("a caminho" sits on Pronto)
    pub order_steps: [&'static str; 5],
    /// live text per call status: novo, visto, a_caminho, feito ({n} = table)
    pub call_msg: [&'static str; 4],
    /// live text per order status: novo, confirmado, preparando, pronto, a_caminho, entregue
    pub order_msg: [&'static str; 6],
    /// tracker stopped checking (30 min without finishing)
    pub stale: &'static str,
}

const PT: T = T {
    menu_title: "Cardápio",
    home: "Início",
    table: "Mesa",
    language: "Idioma",
    eyebrow: "Feito para você descobrir",
    display: "O prazer de escolher. ",
    display_em: "A alegria de experimentar.",
    hint: " Pratos com este símbolo aparecem em 3D, no tamanho real, em cima da sua mesa.",
    hero_sub: "Ingredientes de verdade. Encontros à mesa.",
    categories: "Categorias",
    view: "Ver",
    view_3d: "Ver em 3D e na mesa",
    sold_out: "Esgotado hoje",
    more: "Conhecer o prato",
    foot_title: "Escolheu? A gente cuida do resto.",
    foot_order_here: "Peça por aqui ou com o garçom. ",
    foot_order_waiter: "Faça seu pedido com o garçom. ",
    foot_allergies: "Informe alergias ou restrições antes de pedir.",
    privacy: "Este cardápio registra de forma anônima quais pratos são abertos, para o restaurante melhorar o menu. Nenhum dado pessoal é coletado. ",
    credits: "Créditos das fotos",
    close: "Fechar",
    call: "Chamar garçom",
    view_order: "Ver pedido",
    your_order: "Seu pedido",
    total: "Total",
    send: "Enviar para a cozinha",
    confirm: "O garçom confirma o pedido na mesa.",
    credits_note: "Fotos de demonstração do Wikimedia Commons. Cada restaurante usa as próprias fotos.",
    settings: "Idioma e tema",
    appearance: "Aparência",
    theme_auto: "Automático",
    theme_light: "Claro",
    theme_dark: "Escuro",
};

const EN: T = T {
    menu_title: "Menu",
    home: "Home",
    table: "Table",
    language: "Language",
    eyebrow: "Made for you to discover",
    display: "The pleasure of choosing. ",
    display_em: "The joy of tasting.",
    hint: " Dishes with this symbol appear in 3D, at real size, right on your table.",
    hero_sub: "Real ingredients. Good company at the table.",
    categories: "Categories",
    view: "View",
    view_3d: "See in 3D on your table",
    sold_out: "Sold out today",
    more: "About this dish",
    foot_title: "Made your choice? We'll take care of the rest.",
    foot_order_here: "Order here or with your server. ",
    foot_order_waiter: "Please order with your server. ",
    foot_allergies: "Tell us about any allergies or dietary needs before you order.",
    privacy: "This menu anonymously records which dishes are opened, so the restaurant can improve its menu. No personal data is collected. ",
    credits: "Photo credits",
    close: "Close",
    call: "Call server",
    view_order: "View order",
    your_order: "Your order",
    total: "Total",
    send: "Send to the kitchen",
    confirm: "Your server will confirm the order at the table.",
    credits_note: "Demo photos from Wikimedia Commons. Each restaurant uses its own photos.",
    settings: "Language & theme",
    appearance: "Appearance",
    theme_auto: "Automatic",
    theme_light: "Light",
    theme_dark: "Dark",
};

const ES: T = T {
    menu_title: "Menú",
    home: "Inicio",
    table: "Mesa",
    language: "Idioma",
    eyebrow: "Hecho para que lo descubras",
    display: "El placer de elegir. ",
    display_em: "La alegría de probar.",
    hint: " Los platos con este símbolo aparecen en 3D, en tamaño real, sobre tu mesa.",
    hero_sub: "Ingredientes de verdad. Encuentros alrededor de la mesa.",
    categories: "Categorías",
    view: "Ver",
    view_3d: "Ver en 3D y en la mesa",
    sold_out: "Agotado hoy",
    more: "Conocer el plato",
    foot_title: "¿Ya elegiste? Nosotros nos encargamos del resto.",
    foot_order_here: "Pide por aquí o con el camarero. ",
    foot_order_waiter: "Haz tu pedido con el camarero. ",
    foot_allergies: "Avísanos de alergias o restricciones antes de pedir.",
    privacy: "Este menú registra de forma anónima qué platos se abren, para que el restaurante mejore su carta. No se recopilan datos personales. ",
    credits: "Créditos de las fotos",
    close: "Cerrar",
    call: "Llamar al camarero",
    view_order: "Ver pedido",
    your_order: "Tu pedido",
    total: "Total",
    send: "Enviar a la cocina",
    confirm: "El camarero confirma el pedido en la mesa.",
    credits_note: "Fotos de demostración de Wikimedia Commons. Cada restaurante usa sus propias fotos.",
    settings: "Idioma y tema",
    appearance: "Apariencia",
    theme_auto: "Automático",
    theme_light: "Claro",
    theme_dark: "Oscuro",
};

const JS_PT: Js = Js {
    size: "Tamanho real: {n} cm",
    view_3d: PT.view_3d,
    sold_out: PT.sold_out,
    add: "Adicionar ao pedido",
    spinning: "{name} girando",
    loading: "Carregando o prato em 3D…",
    in_3d: "{name} em 3D",
    ar: "Ver na minha mesa",
    rotate: "Gire o prato com o dedo",
    added: "{name} no pedido",
    less: "Menos",
    more: "Mais",
    view_order: "Ver pedido ({n})",
    sent: "Pedido enviado. O garçom já vem confirmar.",
    sold_out_now: "Um item acabou de esgotar: {name}",
    offline: "Sem conexão. Tente de novo.",
    called: "Garçom chamado para a mesa {n}.",
    call_sent: "Chamado enviado",
    your_call: "Seu chamado",
    your_order: "Seu pedido",
    close: PT.close,
    call_steps: ["Recebido", "Visto", "A caminho", "Atendido"],
    order_steps: ["Recebido", "Confirmado", "Preparando", "Pronto", "Entregue"],
    call_msg: ["Chamado recebido. Já avisamos a equipe.", "O garçom viu seu chamado.", "Está a caminho da mesa {n}.", "Chamado atendido. Obrigado!"],
    order_msg: ["Pedido recebido. Aguardando a equipe.", "Pedido confirmado pela equipe.", "A cozinha está preparando seu pedido.", "Pronto, já vai sair.", "Está a caminho da mesa {n}.", "Pedido entregue. Bom apetite!"],
    stale: "Sem novidades por aqui. Se precisar, fale com o garçom.",
};

const JS_EN: Js = Js {
    size: "Real size: {n} cm",
    view_3d: EN.view_3d,
    sold_out: EN.sold_out,
    add: "Add to order",
    spinning: "{name}, turning",
    loading: "Loading the dish in 3D…",
    in_3d: "{name} in 3D",
    ar: "See it on my table",
    rotate: "Drag to turn the dish",
    added: "{name} added to your order",
    less: "One less",
    more: "One more",
    view_order: "View order ({n})",
    sent: "Order sent. Your server will be right over to confirm.",
    sold_out_now: "An item just sold out: {name}",
    offline: "No connection. Please try again.",
    called: "Your server has been called to table {n}.",
    call_sent: "Call sent",
    your_call: "Your call",
    your_order: "Your order",
    close: EN.close,
    call_steps: ["Received", "Seen", "On the way", "Done"],
    order_steps: ["Received", "Confirmed", "Preparing", "Ready", "Delivered"],
    call_msg: ["Call received. The team has been notified.", "Your server has seen your call.", "On the way to table {n}.", "Call answered. Thank you!"],
    order_msg: ["Order received. Waiting for the team.", "Order confirmed by the team.", "The kitchen is preparing your order.", "Ready, coming out now.", "On the way to table {n}.", "Order delivered. Enjoy your meal!"],
    stale: "No news for a while. If you need anything, ask your server.",
};

const JS_ES: Js = Js {
    size: "Tamaño real: {n} cm",
    view_3d: ES.view_3d,
    sold_out: ES.sold_out,
    add: "Agregar al pedido",
    spinning: "{name} girando",
    loading: "Cargando el plato en 3D…",
    in_3d: "{name} en 3D",
    ar: "Ver en mi mesa",
    rotate: "Gira el plato con el dedo",
    added: "{name} agregado al pedido",
    less: "Uno menos",
    more: "Uno más",
    view_order: "Ver pedido ({n})",
    sent: "Pedido enviado. El camarero ya viene a confirmarlo.",
    sold_out_now: "Un plato se acaba de agotar: {name}",
    offline: "Sin conexión. Inténtalo de nuevo.",
    called: "Avisamos al camarero de la mesa {n}.",
    call_sent: "Llamada enviada",
    your_call: "Tu llamada",
    your_order: "Tu pedido",
    close: ES.close,
    call_steps: ["Recibido", "Visto", "En camino", "Atendido"],
    order_steps: ["Recibido", "Confirmado", "Preparando", "Listo", "Entregado"],
    call_msg: ["Llamada recibida. Ya avisamos al equipo.", "El camarero vio tu llamada.", "Va en camino a la mesa {n}.", "Llamada atendida. ¡Gracias!"],
    order_msg: ["Pedido recibido. Esperando al equipo.", "Pedido confirmado por el equipo.", "La cocina está preparando tu pedido.", "Listo, ya sale.", "Va en camino a la mesa {n}.", "Pedido entregado. ¡Buen provecho!"],
    stale: "Sin novedades por un rato. Si necesitas algo, habla con el camarero.",
};

/// Text of the landing page (`/`). Sentences around a number or name are split so maud can put
/// the value (or markup) in between.
pub struct Landing {
    pub title: &'static str,
    pub eyebrow: &'static str,
    pub display: &'static str,
    pub display_em: &'static str,
    pub lede: &'static str,
    pub try_table: &'static str,
    pub see_demos: &'static str,
    pub show_qr: &'static str,
    pub qr_label: &'static str,
    pub tap_qr: &'static str,
    pub point: &'static str,
    pub caption_table: &'static str,
    pub caption: &'static str,
    pub how: &'static str,
    pub steps: [(&'static str, &'static str); 3],
    pub dishes: &'static str,
    pub dishes_sub: &'static str,
    pub carousel: &'static str,
    pub carousel_label: &'static str,
    pub prev: &'static str,
    pub next: &'static str,
    pub of: &'static str,
    pub demos: &'static str,
    pub demos_sub: &'static str,
    pub btn_menu: &'static str,
    pub btn_staff: &'static str,
    pub btn_owner: &'static str,
    pub demo_d_name: &'static str,
    pub demo_d_tag: &'static str,
    pub btn_sales: &'static str,
    pub btn_costs: &'static str,
    pub btn_taxes: &'static str,
    pub foot: &'static str,
}

const LAND_PT: Landing = Landing {
    title: "Mesa Viva · Cardápio em 3D na mesa",
    eyebrow: "Cardápio em realidade aumentada",
    display: "O prato chega à mesa ",
    display_em: "antes do pedido.",
    lede: "O cliente aponta a câmera para o QR da mesa e vê cada prato em 3D, no tamanho real, em cima da toalha. E o restaurante descobre o que foi olhado e o que foi pedido.",
    try_table: "Experimentar a mesa ",
    see_demos: "Ver as demonstrações",
    show_qr: "Mostrar o QR code do cardápio da mesa ",
    qr_label: "QR code do cardápio. Aponte a câmera do celular. Ative para voltar ao vídeo",
    tap_qr: "Toque para ver o QR",
    point: "Aponte a câmera · toque para voltar",
    caption_table: ", mesa ",
    caption: ": o mesmo QR que vai impresso na mesa, com a marca da casa no centro.",
    how: "Como funciona",
    steps: [
        ("Aponte a câmera", "Um QR em cada mesa, com a marca da casa no centro. Sem baixar aplicativo."),
        ("Veja o prato na mesa", "Gire, aproxime e coloque o prato em tamanho real na sua frente, antes de escolher."),
        ("Saiba o que encanta", "O painel do dono mostra quais pratos foram olhados e quais foram pedidos, para ajustar o cardápio com calma."),
    ],
    dishes: "Pratos da casa",
    dishes_sub: "Arraste para o lado ou use as setas. Toque no prato da frente para abrir o cardápio em 3D.",
    carousel: "carrossel",
    carousel_label: "Pratos em 3D",
    prev: "Prato anterior",
    next: "Próximo prato",
    of: " de ",
    demos: "Demonstrações",
    demos_sub: "Os três jeitos de saber o que foi pedido: pelo celular (A), pelo caixa (B) e pelo garçom no tablet (C). E a gestão completa ao lado do caixa (D).",
    btn_menu: "Cardápio · mesa ",
    btn_staff: "Garçom / cozinha",
    btn_owner: "Painel do dono",
    demo_d_name: "Casa Oliva · Modo D",
    demo_d_tag: "Gestão completa ao lado do caixa: vendas, custos e impostos",
    btn_sales: "Vendas",
    btn_costs: "Custos",
    btn_taxes: "Impostos",
    foot: " Mesa Viva · cardápio vivo, em 3D, na mesa. ",
};

const LAND_EN: Landing = Landing {
    title: "Mesa Viva · 3D menu at the table",
    eyebrow: "Augmented reality menu",
    display: "The dish reaches the table ",
    display_em: "before the order.",
    lede: "Guests point their camera at the table's QR code and see every dish in 3D, at real size, right on the tablecloth. And the restaurant learns what was looked at and what was ordered.",
    try_table: "Try table ",
    see_demos: "See the demos",
    show_qr: "Show the menu QR code for table ",
    qr_label: "Menu QR code. Point your phone camera at it. Activate to go back to the video",
    tap_qr: "Tap to see the QR",
    point: "Point your camera · tap to go back",
    caption_table: ", table ",
    caption: ": the same QR that is printed on the table, with the restaurant's mark in the middle.",
    how: "How it works",
    steps: [
        ("Point your camera", "A QR code on every table, with the restaurant's mark in the middle. No app to download."),
        ("See the dish on the table", "Turn it, zoom in and place the dish at real size in front of you, before you choose."),
        ("Learn what delights", "The owner's dashboard shows which dishes were looked at and which were ordered, so the menu can be fine-tuned calmly."),
    ],
    dishes: "House dishes",
    dishes_sub: "Swipe sideways or use the arrows. Tap the front dish to open the menu in 3D.",
    carousel: "carousel",
    carousel_label: "Dishes in 3D",
    prev: "Previous dish",
    next: "Next dish",
    of: " of ",
    demos: "Demos",
    demos_sub: "Three ways to know what was ordered: from the guest's phone (A), from the till (B) and from the server's tablet (C). And full management beside the till (D).",
    btn_menu: "Menu · table ",
    btn_staff: "Server / kitchen",
    btn_owner: "Owner dashboard",
    demo_d_name: "Casa Oliva · Mode D",
    demo_d_tag: "Full management beside the till: sales, costs and taxes",
    btn_sales: "Sales",
    btn_costs: "Costs",
    btn_taxes: "Taxes",
    foot: " Mesa Viva · a living menu, in 3D, at the table. ",
};

const LAND_ES: Landing = Landing {
    title: "Mesa Viva · Menú en 3D en la mesa",
    eyebrow: "Menú en realidad aumentada",
    display: "El plato llega a la mesa ",
    display_em: "antes del pedido.",
    lede: "El cliente apunta la cámara al QR de la mesa y ve cada plato en 3D, en tamaño real, sobre el mantel. Y el restaurante descubre qué se miró y qué se pidió.",
    try_table: "Probar la mesa ",
    see_demos: "Ver las demostraciones",
    show_qr: "Mostrar el código QR del menú de la mesa ",
    qr_label: "Código QR del menú. Apunta la cámara del celular. Actívalo para volver al video",
    tap_qr: "Toca para ver el QR",
    point: "Apunta la cámara · toca para volver",
    caption_table: ", mesa ",
    caption: ": el mismo QR que va impreso en la mesa, con la marca de la casa en el centro.",
    how: "Cómo funciona",
    steps: [
        ("Apunta la cámara", "Un QR en cada mesa, con la marca de la casa en el centro. Sin descargar ninguna aplicación."),
        ("Mira el plato en la mesa", "Gíralo, acércalo y colócalo en tamaño real frente a ti, antes de elegir."),
        ("Descubre lo que encanta", "El panel del dueño muestra qué platos se miraron y cuáles se pidieron, para ajustar el menú con calma."),
    ],
    dishes: "Platos de la casa",
    dishes_sub: "Desliza hacia el lado o usa las flechas. Toca el plato del frente para abrir el menú en 3D.",
    carousel: "carrusel",
    carousel_label: "Platos en 3D",
    prev: "Plato anterior",
    next: "Plato siguiente",
    of: " de ",
    demos: "Demostraciones",
    demos_sub: "Las tres formas de saber qué se pidió: por el celular (A), por la caja (B) y por el camarero en la tablet (C). Y la gestión completa junto a la caja (D).",
    btn_menu: "Menú · mesa ",
    btn_staff: "Camarero / cocina",
    btn_owner: "Panel del dueño",
    demo_d_name: "Casa Oliva · Modo D",
    demo_d_tag: "Gestión completa junto a la caja: ventas, costos e impuestos",
    btn_sales: "Ventas",
    btn_costs: "Costos",
    btn_taxes: "Impuestos",
    foot: " Mesa Viva · menú vivo, en 3D, en la mesa. ",
};

pub fn landing(l: Lang) -> &'static Landing {
    match l {
        Lang::Pt => &LAND_PT,
        Lang::En => &LAND_EN,
        Lang::Es => &LAND_ES,
    }
}

/// The seeded demo restaurants' names and taglines are stored in Portuguese; translate the known
/// ones for the landing page (an owner's own text is shown as written).
pub fn demo_text(l: Lang, pt: &str) -> String {
    let known = match (l, pt) {
        (Lang::En, "Cozinha mediterrânea · Demonstração") => Some("Mediterranean cooking · Demo"),
        (Lang::En, "Pedido pelo celular") => Some("Orders from the guest's phone"),
        (Lang::En, "Vendas do caixa (POS)") => Some("Sales from the till (POS)"),
        (Lang::En, "Garçom no tablet") => Some("Server on the tablet"),
        (Lang::Es, "Cozinha mediterrânea · Demonstração") => Some("Cocina mediterránea · Demostración"),
        (Lang::Es, "Pedido pelo celular") => Some("Pedido por el celular"),
        (Lang::Es, "Vendas do caixa (POS)") => Some("Ventas de la caja (POS)"),
        (Lang::Es, "Garçom no tablet") => Some("Camarero en la tablet"),
        _ => None,
    };
    match known {
        Some(t) => t.to_string(),
        None if l == Lang::En => pt.replace(" · Modo ", " · Mode "),
        None => pt.to_string(),
    }
}

pub fn t(l: Lang) -> &'static T {
    match l {
        Lang::Pt => &PT,
        Lang::En => &EN,
        Lang::Es => &ES,
    }
}

/// `cfg.tx` for menu.js (`{name}` and `{n}` are filled in by the script).
pub fn js(l: Lang) -> serde_json::Value {
    let j = match l {
        Lang::Pt => &JS_PT,
        Lang::En => &JS_EN,
        Lang::Es => &JS_ES,
    };
    serde_json::json!({
        "size": j.size, "view3d": j.view_3d, "soldOut": j.sold_out, "add": j.add, "spinning": j.spinning,
        "loading": j.loading, "in3d": j.in_3d, "ar": j.ar, "rotate": j.rotate, "added": j.added,
        "less": j.less, "more": j.more, "viewOrder": j.view_order, "sent": j.sent,
        "soldOutNow": j.sold_out_now, "offline": j.offline, "called": j.called,
        "callSent": j.call_sent, "yourCall": j.your_call, "yourOrder": j.your_order, "close": j.close,
        "callSteps": j.call_steps, "orderSteps": j.order_steps, "callMsg": j.call_msg, "orderMsg": j.order_msg, "stale": j.stale,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accept_language() {
        assert_eq!(from_accept_language("es-AR,es;q=0.9,en;q=0.8"), Some(Lang::Es));
        assert_eq!(from_accept_language("fr-FR,fr;q=0.9,en-US;q=0.8,pt;q=0.7"), Some(Lang::En));
        assert_eq!(from_accept_language("de, en;q=0.2, es;q=0.5"), Some(Lang::Es));
        assert_eq!(from_accept_language("en;q=0, pt-BR"), Some(Lang::Pt));
        assert_eq!(from_accept_language("fr, de"), None);
        assert_eq!(from_accept_language(""), None);
    }

    #[test]
    fn parse() {
        assert_eq!(Lang::parse("EN-us"), Some(Lang::En));
        assert_eq!(Lang::parse("pt_BR"), Some(Lang::Pt));
        assert_eq!(Lang::parse("english"), None);
        assert_eq!(category(Lang::En, "Sobremesas"), "Desserts");
        assert_eq!(category(Lang::Es, "Outra"), "Outra");
        assert_eq!(demo_text(Lang::En, "Casa Oliva · Modo A"), "Casa Oliva · Mode A");
        assert_eq!(demo_text(Lang::Es, "Garçom no tablet"), "Camarero en la tablet");
        assert_eq!(demo_text(Lang::Pt, "Garçom no tablet"), "Garçom no tablet");
    }
}
