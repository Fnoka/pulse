//! Intégration Shopify (API Admin GraphQL officielle + ShopifyQL).
//!
//! Deux modes d'authentification :
//! - `client_credentials` : app créée dans le Dev Dashboard Shopify (obligatoire depuis le
//!   1er janvier 2026). Client ID + secret → jeton valable 24 h, renouvelé automatiquement.
//! - `access_token` : jeton Admin API `shpat_…` d'une ancienne « app personnalisée ».
//!
//! Le secret et les jetons sont stockés dans le Gestionnaire d'identification Windows.
use crate::{
    db::Db,
    error::{AppError, AppResult},
    secrets, settings,
};
use chrono::{Datelike, Duration, Local, NaiveDate};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::State;

pub const API_VERSION: &str = "2026-10";
const SECRET_CLIENT: &str = "shopify.client_secret";
const SECRET_TOKEN: &str = "shopify.access_token";

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct ShopifyConfig {
    pub shop_domain: String,
    pub auth_mode: String,
    pub client_id: Option<String>,
    pub shop_name: Option<String>,
    pub currency: Option<String>,
    pub scopes: Vec<String>,
    pub connected_at: Option<String>,
}

#[derive(Default)]
pub struct ShopifyState {
    /// (jeton, expiration epoch secondes) pour le mode client_credentials
    token: Mutex<Option<(String, i64)>>,
    http: reqwest::Client,
}

impl ShopifyState {
    pub fn new() -> Self {
        ShopifyState {
            token: Mutex::new(None),
            http: reqwest::Client::builder()
                .user_agent("Pulse-Dashboard/0.1")
                .timeout(std::time::Duration::from_secs(30))
                .build()
                .unwrap_or_default(),
        }
    }
}

fn config(db: &Db) -> Option<ShopifyConfig> {
    settings::get_raw(db, "shopify.config")
        .ok()
        .flatten()
        .and_then(|v| serde_json::from_value(v).ok())
        .filter(|c: &ShopifyConfig| !c.shop_domain.is_empty())
}

pub fn normalize_domain(input: &str) -> AppResult<String> {
    let mut s = input.trim().to_lowercase();
    for p in ["https://", "http://"] {
        if let Some(r) = s.strip_prefix(p) {
            s = r.to_string();
        }
    }
    let s = s.split('/').next().unwrap_or("").to_string();
    let s = if s.ends_with(".myshopify.com") { s } else { format!("{s}.myshopify.com") };
    let sub = s.trim_end_matches(".myshopify.com");
    if sub.is_empty() || !sub.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(AppError::msg("Domaine invalide : utilisez l'adresse en .myshopify.com de votre boutique"));
    }
    Ok(s)
}

async fn fetch_cc_token(http: &reqwest::Client, shop: &str, client_id: &str, secret: &str) -> AppResult<(String, i64, Vec<String>)> {
    let res = http
        .post(format!("https://{shop}/admin/oauth/access_token"))
        .form(&[("grant_type", "client_credentials"), ("client_id", client_id), ("client_secret", secret)])
        .send()
        .await?;
    let status = res.status();
    let body: Value = res.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        let detail = body
            .get("error_description")
            .or_else(|| body.get("error"))
            .or_else(|| body.get("errors"))
            .map(|v| v.to_string())
            .unwrap_or_else(|| status.to_string());
        return Err(AppError::msg(format!("Shopify a refusé l'authentification : {detail}")));
    }
    let token = body["access_token"].as_str().ok_or_else(|| AppError::msg("Réponse Shopify sans jeton"))?.to_string();
    let expires_in = body["expires_in"].as_i64().unwrap_or(86_399);
    let scopes = body["scope"].as_str().unwrap_or("").split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    Ok((token, chrono::Utc::now().timestamp() + expires_in, scopes))
}

async fn access_token(state: &ShopifyState, cfg: &ShopifyConfig) -> AppResult<String> {
    if cfg.auth_mode == "access_token" {
        return secrets::get(SECRET_TOKEN)?.ok_or_else(|| AppError::msg("Jeton Shopify introuvable : reconnectez la boutique"));
    }
    let now = chrono::Utc::now().timestamp();
    if let Some((t, exp)) = state.token.lock().clone() {
        if exp - now > 300 {
            return Ok(t);
        }
    }
    let secret = secrets::get(SECRET_CLIENT)?.ok_or_else(|| AppError::msg("Secret client introuvable : reconnectez la boutique"))?;
    let client_id = cfg.client_id.clone().unwrap_or_default();
    let (t, exp, _) = fetch_cc_token(&state.http, &cfg.shop_domain, &client_id, &secret).await?;
    *state.token.lock() = Some((t.clone(), exp));
    Ok(t)
}

async fn graphql(state: &ShopifyState, shop: &str, token: &str, query: &str, variables: Value) -> AppResult<Value> {
    let res = state
        .http
        .post(format!("https://{shop}/admin/api/{API_VERSION}/graphql.json"))
        .header("X-Shopify-Access-Token", token)
        .json(&json!({ "query": query, "variables": variables }))
        .send()
        .await?;
    let status = res.status();
    if status.as_u16() == 401 || status.as_u16() == 403 {
        return Err(AppError::msg("Accès refusé par Shopify (jeton invalide ou scopes insuffisants)"));
    }
    if status.as_u16() == 429 {
        return Err(AppError::msg("Limite de requêtes Shopify atteinte, nouvel essai au prochain rafraîchissement"));
    }
    let body: Value = res.json().await?;
    if let Some(errs) = body.get("errors") {
        let msg = errs
            .as_array()
            .and_then(|a| a.first())
            .and_then(|e| e.get("message"))
            .and_then(|m| m.as_str())
            .map(String::from)
            .unwrap_or_else(|| errs.to_string());
        return Err(AppError::msg(msg));
    }
    Ok(body["data"].clone())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectInput {
    pub shop_domain: String,
    pub auth_mode: String,
    pub client_id: Option<String>,
    pub client_secret: Option<String>,
    pub access_token: Option<String>,
}

#[tauri::command]
pub fn shopify_status(db: State<'_, Db>) -> Value {
    match config(&db) {
        Some(c) => json!({ "connected": true, "config": c }),
        None => json!({ "connected": false }),
    }
}

#[tauri::command]
pub async fn shopify_connect(db: State<'_, Db>, state: State<'_, ShopifyState>, input: ConnectInput) -> AppResult<ShopifyConfig> {
    let shop = normalize_domain(&input.shop_domain)?;
    let (token, mut scopes) = match input.auth_mode.as_str() {
        "client_credentials" => {
            let id = input.client_id.clone().filter(|s| !s.trim().is_empty()).ok_or_else(|| AppError::msg("Client ID requis"))?;
            let secret = input.client_secret.clone().filter(|s| !s.trim().is_empty()).ok_or_else(|| AppError::msg("Secret client requis"))?;
            let (t, exp, scopes) = fetch_cc_token(&state.http, &shop, id.trim(), secret.trim()).await?;
            *state.token.lock() = Some((t.clone(), exp));
            (t, scopes)
        }
        "access_token" => {
            let t = input.access_token.clone().filter(|s| !s.trim().is_empty()).ok_or_else(|| AppError::msg("Jeton d'accès requis"))?;
            (t.trim().to_string(), vec![])
        }
        _ => return Err(AppError::msg("Mode d'authentification inconnu")),
    };
    let data = graphql(
        &state,
        &shop,
        &token,
        "query { shop { name currencyCode } currentAppInstallation { accessScopes { handle } } }",
        json!({}),
    )
    .await?;
    if scopes.is_empty() {
        scopes = data["currentAppInstallation"]["accessScopes"]
            .as_array()
            .map(|a| a.iter().filter_map(|s| s["handle"].as_str().map(String::from)).collect())
            .unwrap_or_default();
    }
    // Validation réussie : on enregistre.
    match input.auth_mode.as_str() {
        "client_credentials" => {
            secrets::set(SECRET_CLIENT, input.client_secret.as_deref().unwrap_or("").trim())?;
            secrets::delete(SECRET_TOKEN)?;
        }
        _ => {
            secrets::set(SECRET_TOKEN, &token)?;
            secrets::delete(SECRET_CLIENT)?;
        }
    }
    let cfg = ShopifyConfig {
        shop_domain: shop,
        auth_mode: input.auth_mode,
        client_id: input.client_id.map(|s| s.trim().to_string()),
        shop_name: data["shop"]["name"].as_str().map(String::from),
        currency: data["shop"]["currencyCode"].as_str().map(String::from),
        scopes,
        connected_at: Some(Local::now().to_rfc3339()),
    };
    settings::set_raw(&db, "shopify.config", &serde_json::to_value(&cfg)?)?;
    Ok(cfg)
}

#[tauri::command]
pub fn shopify_disconnect(db: State<'_, Db>, state: State<'_, ShopifyState>) -> AppResult<()> {
    secrets::delete(SECRET_CLIENT)?;
    secrets::delete(SECRET_TOKEN)?;
    *state.token.lock() = None;
    db.0.lock().execute("DELETE FROM settings WHERE key = 'shopify.config'", [])?;
    Ok(())
}

// ---------- Rapports ----------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportInput {
    pub period: String,
    pub from: Option<String>,
    pub to: Option<String>,
}

struct Range {
    from: NaiveDate,
    to: NaiveDate,
    prev_from: NaiveDate,
    prev_to: NaiveDate,
    grain: &'static str,
}

fn compute_range(input: &ReportInput) -> AppResult<Range> {
    let today = Local::now().date_naive();
    let shift_year = |d: NaiveDate| d.with_year(d.year() - 1).unwrap_or(d - Duration::days(365));
    let r = match input.period.as_str() {
        "today" => Range { from: today, to: today, prev_from: today - Duration::days(1), prev_to: today - Duration::days(1), grain: "hour" },
        "7d" => Range { from: today - Duration::days(6), to: today, prev_from: today - Duration::days(13), prev_to: today - Duration::days(7), grain: "day" },
        "30d" => Range { from: today - Duration::days(29), to: today, prev_from: today - Duration::days(59), prev_to: today - Duration::days(30), grain: "day" },
        "month" => {
            let from = today.with_day(1).unwrap();
            let prev_from = (from - Duration::days(1)).with_day(1).unwrap();
            let prev_last = from - Duration::days(1);
            let prev_to = prev_from.with_day(today.day()).unwrap_or(prev_last).min(prev_last);
            Range { from, to: today, prev_from, prev_to, grain: "day" }
        }
        "year" => {
            let from = NaiveDate::from_ymd_opt(today.year(), 1, 1).unwrap();
            Range { from, to: today, prev_from: shift_year(from), prev_to: shift_year(today), grain: "month" }
        }
        "custom" => {
            let p = |s: &Option<String>| -> AppResult<NaiveDate> {
                NaiveDate::parse_from_str(s.as_deref().unwrap_or(""), "%Y-%m-%d").map_err(|_| AppError::msg("Dates personnalisées invalides"))
            };
            let (from, to) = (p(&input.from)?, p(&input.to)?);
            if to < from {
                return Err(AppError::msg("La date de fin précède la date de début"));
            }
            let len = (to - from).num_days() + 1;
            let grain = if len <= 2 { "hour" } else if len <= 120 { "day" } else if len <= 400 { "week" } else { "month" };
            Range { from, to, prev_from: from - Duration::days(len), prev_to: from - Duration::days(1), grain }
        }
        _ => return Err(AppError::msg("Période inconnue")),
    };
    Ok(r)
}

fn num(v: &Value) -> f64 {
    match v {
        Value::Number(n) => n.as_f64().unwrap_or(0.0),
        Value::String(s) => s.parse().unwrap_or(0.0),
        _ => 0.0,
    }
}

async fn shopifyql(state: &ShopifyState, shop: &str, token: &str, q: &str) -> AppResult<Vec<Value>> {
    let data = graphql(
        state,
        shop,
        token,
        "query($q: String!) { shopifyqlQuery(query: $q) { tableData { columns { name dataType } rows } parseErrors } }",
        json!({ "q": q }),
    )
    .await?;
    let r = &data["shopifyqlQuery"];
    if let Some(errs) = r["parseErrors"].as_array().filter(|a| !a.is_empty()) {
        return Err(AppError::msg(format!("ShopifyQL : {}", errs.iter().map(|e| e.as_str().map(String::from).unwrap_or_else(|| e.to_string())).collect::<Vec<_>>().join(" ; "))));
    }
    let rows = &r["tableData"]["rows"];
    // `rows` est un tableau JSON d'objets (parfois renvoyé sérialisé en chaîne).
    let rows: Value = match rows {
        Value::String(s) => serde_json::from_str(s).unwrap_or(Value::Array(vec![])),
        other => other.clone(),
    };
    Ok(rows.as_array().cloned().unwrap_or_default())
}

fn d(x: NaiveDate) -> String {
    x.format("%Y-%m-%d").to_string()
}

fn friendly(e: AppError) -> String {
    let s = e.to_string();
    if s.contains("read_reports") || s.contains("Access denied for shopifyqlQuery") {
        "Analytique indisponible : l'app Shopify doit avoir le scope read_reports et l'accès de niveau 2 aux données clients protégées (à demander dans le Dev Dashboard).".into()
    } else {
        s
    }
}

#[tauri::command]
pub async fn shopify_report(db: State<'_, Db>, state: State<'_, ShopifyState>, input: ReportInput) -> AppResult<Value> {
    let cfg = config(&db).ok_or_else(|| AppError::Unavailable("Shopify n'est pas connecté".into()))?;
    let range = compute_range(&input)?;
    let token = access_token(&state, &cfg).await?;
    let shop = cfg.shop_domain.clone();
    let st: &ShopifyState = &state;

    let win = |a: NaiveDate, b: NaiveDate| format!("SINCE {} UNTIL {}", d(a), d(b));
    let cur = win(range.from, range.to);
    let prev = win(range.prev_from, range.prev_to);
    let sales_metrics = "total_sales, orders, average_order_value, net_items_sold, sales_reversals";
    let sess_metrics = "sessions, online_store_visitors, sessions_with_cart_additions, sessions_that_reached_checkout, sessions_that_completed_checkout, conversion_rate";

    let q_sales = format!("FROM sales SHOW {sales_metrics} {cur}");
    let q_sales_prev = format!("FROM sales SHOW {sales_metrics} {prev}");
    let q_sales_ts = format!("FROM sales SHOW total_sales, orders TIMESERIES {} {cur}", range.grain);
    let q_sales_ts_prev = format!("FROM sales SHOW total_sales, orders TIMESERIES {} {prev}", range.grain);
    let q_sess = format!("FROM sessions SHOW {sess_metrics} {cur}");
    let q_sess_prev = format!("FROM sessions SHOW {sess_metrics} {prev}");
    let q_sess_ts = format!("FROM sessions SHOW sessions, online_store_visitors TIMESERIES {} {cur}", range.grain);
    let q_top = format!("FROM sales SHOW total_sales, net_items_sold GROUP BY product_title {cur} ORDER BY total_sales DESC LIMIT 8");

    let (sales, sales_prev, sales_ts, sales_ts_prev, sess, sess_prev, sess_ts, top) = tokio::join!(
        shopifyql(st, &shop, &token, &q_sales),
        shopifyql(st, &shop, &token, &q_sales_prev),
        shopifyql(st, &shop, &token, &q_sales_ts),
        shopifyql(st, &shop, &token, &q_sales_ts_prev),
        shopifyql(st, &shop, &token, &q_sess),
        shopifyql(st, &shop, &token, &q_sess_prev),
        shopifyql(st, &shop, &token, &q_sess_ts),
        shopifyql(st, &shop, &token, &q_top),
    );

    let first = |r: &AppResult<Vec<Value>>| -> Option<Value> { r.as_ref().ok().and_then(|v| v.first().cloned()) };
    let kpi = |cur: &Option<Value>, prev: &Option<Value>, key: &str| -> Value {
        json!({
            "value": cur.as_ref().map(|r| num(&r[key])),
            "prev": prev.as_ref().map(|r| num(&r[key])),
        })
    };

    let mut errors = serde_json::Map::new();
    let mut source = "shopifyql";
    let (s_cur, s_prev) = (first(&sales), first(&sales_prev));
    let (v_cur, v_prev) = (first(&sess), first(&sess_prev));

    let mut kpis = json!({
        "revenue": kpi(&s_cur, &s_prev, "total_sales"),
        "orders": kpi(&s_cur, &s_prev, "orders"),
        "aov": kpi(&s_cur, &s_prev, "average_order_value"),
        "itemsSold": kpi(&s_cur, &s_prev, "net_items_sold"),
        "refunds": kpi(&s_cur, &s_prev, "sales_reversals"),
        "sessions": kpi(&v_cur, &v_prev, "sessions"),
        "visitors": kpi(&v_cur, &v_prev, "online_store_visitors"),
        "addToCart": kpi(&v_cur, &v_prev, "sessions_with_cart_additions"),
        "reachedCheckout": kpi(&v_cur, &v_prev, "sessions_that_reached_checkout"),
        "completedCheckout": kpi(&v_cur, &v_prev, "sessions_that_completed_checkout"),
        "conversionRate": kpi(&v_cur, &v_prev, "conversion_rate"),
    });
    // Paniers abandonnés (calcul) = sessions avec ajout au panier − sessions avec achat.
    let abandoned = |r: &Option<Value>| r.as_ref().map(|r| (num(&r["sessions_with_cart_additions"]) - num(&r["sessions_that_completed_checkout"])).max(0.0));
    kpis["abandoned"] = json!({ "value": abandoned(&v_cur), "prev": abandoned(&v_prev), "derived": true });

    let mut revenue_series = vec![];
    let mut top_products = vec![];

    if let Err(e) = &sales {
        // Repli : agrégation directe des commandes (scope read_orders).
        let msg = friendly(AppError::msg(e.to_string()));
        match orders_fallback(st, &shop, &token, &range).await {
            Ok(fb) => {
                source = "orders";
                kpis["revenue"] = fb["revenue"].clone();
                kpis["orders"] = fb["orders"].clone();
                kpis["aov"] = fb["aov"].clone();
                kpis["itemsSold"] = fb["itemsSold"].clone();
                kpis["refunds"] = fb["refunds"].clone();
                revenue_series = fb["series"].as_array().cloned().unwrap_or_default();
                top_products = fb["topProducts"].as_array().cloned().unwrap_or_default();
                errors.insert("analytics".into(), json!(msg));
            }
            Err(e2) => {
                errors.insert("sales".into(), json!(format!("{msg} — Repli commandes : {e2}")));
            }
        }
    } else {
        let cur_rows = sales_ts.as_ref().cloned().unwrap_or_default();
        let prev_rows = sales_ts_prev.as_ref().cloned().unwrap_or_default();
        for (i, row) in cur_rows.iter().enumerate() {
            let t = row.get(range.grain).cloned().unwrap_or(Value::Null);
            let p = prev_rows.get(i);
            revenue_series.push(json!({
                "t": t,
                "revenue": num(&row["total_sales"]),
                "orders": num(&row["orders"]),
                "prevRevenue": p.map(|p| num(&p["total_sales"])),
                "prevOrders": p.map(|p| num(&p["orders"])),
            }));
        }
        if let Ok(rows) = &top {
            top_products = rows
                .iter()
                .map(|r| json!({ "title": r["product_title"], "revenue": num(&r["total_sales"]), "quantity": num(&r["net_items_sold"]) }))
                .collect();
        }
    }

    if let Err(e) = &sess {
        errors.insert("sessions".into(), json!(friendly(AppError::msg(e.to_string()))));
    }
    let visitor_series: Vec<Value> = sess_ts
        .as_ref()
        .map(|rows| {
            rows.iter()
                .map(|r| json!({ "t": r.get(range.grain).cloned().unwrap_or(Value::Null), "sessions": num(&r["sessions"]), "visitors": num(&r["online_store_visitors"]) }))
                .collect()
        })
        .unwrap_or_default();

    Ok(json!({
        "range": { "from": d(range.from), "to": d(range.to), "prevFrom": d(range.prev_from), "prevTo": d(range.prev_to), "granularity": range.grain },
        "currency": cfg.currency,
        "shopName": cfg.shop_name,
        "source": source,
        "kpis": kpis,
        "revenueSeries": revenue_series,
        "visitorSeries": visitor_series,
        "topProducts": top_products,
        "errors": errors,
        "fetchedAt": Local::now().to_rfc3339(),
    }))
}

/// Agrégation via l'objet `orders` quand ShopifyQL n'est pas autorisé.
/// Limité à 2 500 commandes par période ; au-delà de 60 jours il faut le scope read_all_orders.
async fn orders_fallback(st: &ShopifyState, shop: &str, token: &str, range: &Range) -> AppResult<Value> {
    async fn fetch(st: &ShopifyState, shop: &str, token: &str, from: NaiveDate, to: NaiveDate) -> AppResult<Vec<Value>> {
        let q = r#"query($q: String!, $after: String) {
          orders(first: 250, after: $after, query: $q, sortKey: CREATED_AT) {
            pageInfo { hasNextPage endCursor }
            nodes {
              createdAt
              cancelledAt
              currentTotalPriceSet { shopMoney { amount } }
              totalRefundedSet { shopMoney { amount } }
              currentSubtotalLineItemsQuantity
              lineItems(first: 20) { nodes { title quantity originalTotalSet { shopMoney { amount } } } }
            }
          }
        }"#;
        let search = format!("created_at:>={} created_at:<={}", d(from), d(to + Duration::days(1)));
        let mut after: Option<String> = None;
        let mut out = vec![];
        for _ in 0..10 {
            let data = graphql(st, shop, token, q, json!({ "q": search, "after": after })).await?;
            let o = &data["orders"];
            out.extend(o["nodes"].as_array().cloned().unwrap_or_default());
            if o["pageInfo"]["hasNextPage"].as_bool() != Some(true) {
                break;
            }
            after = o["pageInfo"]["endCursor"].as_str().map(String::from);
        }
        Ok(out
            .into_iter()
            .filter(|n| n["cancelledAt"].is_null())
            .filter(|n| {
                n["createdAt"].as_str().and_then(|s| s.get(0..10)).map(|s| s >= d(from).as_str() && s <= d(to).as_str()).unwrap_or(false)
            })
            .collect())
    }
    let (cur, prev) = tokio::join!(fetch(st, shop, token, range.from, range.to), fetch(st, shop, token, range.prev_from, range.prev_to));
    let cur = cur?;
    let prev = prev.unwrap_or_default();
    let agg = |list: &Vec<Value>| {
        let rev: f64 = list.iter().map(|n| num(&n["currentTotalPriceSet"]["shopMoney"]["amount"])).sum();
        let refunds: f64 = list.iter().map(|n| num(&n["totalRefundedSet"]["shopMoney"]["amount"])).sum();
        let items: f64 = list.iter().map(|n| num(&n["currentSubtotalLineItemsQuantity"])).sum();
        let count = list.len() as f64;
        (rev, count, if count > 0.0 { rev / count } else { 0.0 }, items, refunds)
    };
    let (r, c, a, i, f) = agg(&cur);
    let (pr, pc, pa, pi, pf) = agg(&prev);

    // Série par jour (ou mois pour l'année).
    let key_len = if range.grain == "month" { 7 } else { 10 };
    let mut buckets: std::collections::BTreeMap<String, (f64, f64)> = std::collections::BTreeMap::new();
    let mut day = range.from;
    while day <= range.to {
        buckets.entry(d(day)[..key_len].to_string()).or_default();
        day += Duration::days(1);
    }
    let mut products: std::collections::HashMap<String, (f64, f64)> = std::collections::HashMap::new();
    for n in &cur {
        if let Some(k) = n["createdAt"].as_str().and_then(|s| s.get(0..key_len)) {
            let e = buckets.entry(k.to_string()).or_default();
            e.0 += num(&n["currentTotalPriceSet"]["shopMoney"]["amount"]);
            e.1 += 1.0;
        }
        for li in n["lineItems"]["nodes"].as_array().cloned().unwrap_or_default() {
            let e = products.entry(li["title"].as_str().unwrap_or("?").to_string()).or_default();
            e.0 += num(&li["originalTotalSet"]["shopMoney"]["amount"]);
            e.1 += num(&li["quantity"]);
        }
    }
    let series: Vec<Value> = buckets.into_iter().map(|(t, (rev, ord))| json!({ "t": t, "revenue": rev, "orders": ord, "prevRevenue": null })).collect();
    let mut top: Vec<(String, (f64, f64))> = products.into_iter().collect();
    top.sort_by(|a, b| b.1 .0.partial_cmp(&a.1 .0).unwrap_or(std::cmp::Ordering::Equal));
    let top: Vec<Value> = top.into_iter().take(8).map(|(t, (rev, q))| json!({ "title": t, "revenue": rev, "quantity": q })).collect();

    Ok(json!({
        "revenue": { "value": r, "prev": pr },
        "orders": { "value": c, "prev": pc },
        "aov": { "value": a, "prev": pa },
        "itemsSold": { "value": i, "prev": pi },
        "refunds": { "value": f, "prev": pf },
        "series": series,
        "topProducts": top,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn domains() {
        assert_eq!(normalize_domain("https://Ma-Boutique.myshopify.com/admin").unwrap(), "ma-boutique.myshopify.com");
        assert_eq!(normalize_domain("ma-boutique").unwrap(), "ma-boutique.myshopify.com");
        assert!(normalize_domain("ma boutique").is_err());
    }
}
