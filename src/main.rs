mod auth;
mod db;
mod invoice;
mod models;
mod rates;
mod verify;

use axum::{
    extract::{Form, Path, Query, State},
    response::{Html, IntoResponse, Redirect, Response},
    routing::{get, post},
    Router,
};
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use serde::Deserialize;
use sqlx::Row;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;

#[derive(Clone)]
struct AppState {
    pool: sqlx::SqlitePool,
    secret: Arc<String>,
    client: reqwest::Client,
}

#[derive(Deserialize)]
struct LoginForm {
    username: String,
    password: String,
}

#[derive(Deserialize)]
struct ChangePasswordForm {
    current: String,
    new_password: String,
}

#[derive(Deserialize)]
struct NewPartyForm {
    full_name: String,
    national_id: String,
    address_line: String,
    city: String,
    phone: String,
}

#[derive(Deserialize)]
struct NewInvoiceForm {
    sender_id: i64,
    receiver_id: i64,
    source_currency: String,
    target_currency: String,
    amount_source: f64,
    rate: f64,
    fee: f64,
}

#[derive(Deserialize, Default)]
struct VerifyQuery {
    invoice: Option<String>,
    fp: Option<String>,
}

const CSS: &str = r#"
* { box-sizing: border-box; }
body { font-family: system-ui, -apple-system, 'Segoe UI', Tahoma, sans-serif; margin: 0; background: #fafafa; color: #1a1a1a; line-height: 1.7; }
header { background: #fff; border-bottom: 1px solid #ddd; padding: 12px 20px; }
header nav a { margin-left: 14px; text-decoration: none; color: #0b5; font-weight: 600; }
main { max-width: 860px; margin: 24px auto; padding: 0 16px; }
.card { background: #fff; border: 1px solid #ddd; border-radius: 8px; padding: 20px; margin-bottom: 16px; }
h1 { font-size: 1.4rem; }
h2 { font-size: 1.15rem; }
table { width: 100%; border-collapse: collapse; }
th, td { border-bottom: 1px solid #ddd; padding: 8px; text-align: right; }
th { background: #f2f2f2; }
label { display: block; margin-top: 12px; font-weight: 600; }
input, select { width: 100%; padding: 9px; margin-top: 4px; border: 1px solid #ddd; border-radius: 6px; font-size: 1rem; }
button { margin-top: 16px; padding: 11px 22px; background: #0b5; color: #fff; border: 0; border-radius: 6px; font-size: 1rem; cursor: pointer; }
a.btn { display:inline-block; margin-top:12px; margin-left:8px; padding:9px 16px; background:#0b5; color:#fff; text-decoration:none; border-radius:6px; }
.valid { color: #0b5; font-weight: 700; }
.invalid { color: #c00; font-weight: 700; }
.mono { font-family: monospace; direction: ltr; text-align: left; }
.qr { max-width: 160px; }
.meta { color: #666; font-size: .85rem; }
.narrow { max-width: 400px; margin: 40px auto; }
@media print {
  header, .no-print { display: none !important; }
  body { background: #fff; }
  .card { border: none; box-shadow: none; }
}
"#;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn csv_escape(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn json_response(status: u16, value: serde_json::Value) -> Response {
    let body = serde_json::to_string(&value).unwrap_or_else(|_| "{}".to_string());
    let mut resp = Response::new(axum::body::Body::from(body));
    resp.headers_mut().insert(
        axum::http::header::CONTENT_TYPE,
        axum::http::header::HeaderValue::from_static("application/json; charset=utf-8"),
    );
    if let Ok(code) = axum::http::StatusCode::from_u16(status) {
        *resp.status_mut() = code;
    }
    resp
}

fn page(title: &str, body: &str) -> Html<String> {
    Html(format!(
        "<!DOCTYPE html><html lang=\"ar\" dir=\"rtl\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>{}</title><style>{}</style></head><body><header><strong>سجل الصرف وفاتورة التحويلات</strong><nav><a href=\"/new\">إصدار فاتورة</a><a href=\"/invoices\">الفواتير</a><a href=\"/verify\">تحقق</a><a href=\"/parties\">الأطراف</a><a href=\"/rates\">الأسعار</a><a href=\"/reports\">التقارير</a><a href=\"/backup\">النسخ</a><a href=\"/register\">المركزي</a><a href=\"/account\">الحساب</a><a href=\"/logout\">خروج</a></nav></header><main>{}</main></body></html>",
        title, CSS, body
    ))
}

fn base_url() -> String {
    std::env::var("BASE_URL").unwrap_or_else(|_| "http://127.0.0.1:8080".to_string())
}

/// الرقم المرجعي المركزي (سجل الصرف). غيّر الصيغة هنا فقط عند تأكيد صيغة مصرف سورية المركزي.
fn central_ref(seq: i64, date: &str) -> String {
    let year = date.get(0..4).unwrap_or("2026");
    format!("CB-SYR-{}-{:06}", year, seq)
}

fn qr_svg(data: &str) -> String {
    use qrcode::QrCode;
    use qrcode::render::svg;
    match QrCode::new(data.as_bytes()) {
        Ok(code) => code.render::<svg::Color>().build(),
        Err(_) => String::new(),
    }
}

fn fmt_amount(v: f64) -> String {
    format!("{:.2}", v)
}

async fn fetch_parties(pool: &sqlx::SqlitePool) -> Vec<models::Party> {
    let rows = sqlx::query(
        "SELECT id, full_name, national_id, address_line, city, phone FROM parties ORDER BY id DESC",
    )
    .fetch_all(pool)
    .await
    .unwrap_or_default();

    rows.iter()
        .map(|r| models::Party {
            id: r.get("id"),
            full_name: r.get("full_name"),
            national_id: r.try_get("national_id").unwrap_or_default(),
            address_line: r.try_get("address_line").unwrap_or_default(),
            city: r.try_get("city").unwrap_or_default(),
            phone: r.try_get("phone").unwrap_or_default(),
        })
        .collect()
}

async fn fetch_party(pool: &sqlx::SqlitePool, id: i64) -> models::Party {
    let row = sqlx::query(
        "SELECT id, full_name, national_id, address_line, city, phone FROM parties WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await
    .unwrap_or_default();

    match row {
        Some(r) => models::Party {
            id: r.get("id"),
            full_name: r.get("full_name"),
            national_id: r.try_get("national_id").unwrap_or_default(),
            address_line: r.try_get("address_line").unwrap_or_default(),
            city: r.try_get("city").unwrap_or_default(),
            phone: r.try_get("phone").unwrap_or_default(),
        },
        None => models::Party {
            full_name: "غير معروف".to_string(),
            ..Default::default()
        },
    }
}

/// خريطة أحدث سعر لكل عملة (مقابل الليرة): تُفضّل «الليرة اليوم» (شراء)، ثم المصرف المركزي.
async fn latest_rates_map(pool: &sqlx::SqlitePool) -> HashMap<String, f64> {
    let rows = sqlx::query("SELECT currency, buy, sell, source FROM rates")
        .fetch_all(pool)
        .await
        .unwrap_or_default();

    let mut official: HashMap<String, f64> = HashMap::new();
    let mut market: HashMap<String, f64> = HashMap::new();
    for r in &rows {
        let cur: String = r.get("currency");
        let buy: f64 = r.get("buy");
        let sell: f64 = r.get("sell");
        let src: String = r.get("source");
        if src == "الليرة اليوم" {
            market.insert(cur, buy);
        } else {
            official.insert(cur, sell);
        }
    }
    for (k, v) in market {
        official.insert(k, v);
    }
    official
}

/// يعيد (id, username) للمستخدم المُسجَّل دخوله، أو None.
async fn current_user(jar: &CookieJar, pool: &sqlx::SqlitePool) -> Option<(i64, String)> {
    let token = jar.get("session")?.value().to_string();
    auth::session_user(pool, &token).await
}

// ===== المصادقة =====

fn login_page(error: Option<&str>) -> Html<String> {
    let msg = error
        .map(|e| format!("<p class=\"invalid\">{}</p>", esc(e)))
        .unwrap_or_default();
    let body = format!(
        r#"<div class="card narrow"><h1>تسجيل الدخول</h1>{msg}
<form method="post" action="/login">
<label>اسم المستخدم</label><input name="username" required autofocus>
<label>كلمة المرور</label><input name="password" type="password" required>
<button type="submit">دخول</button>
</form></div>"#
    );
    page("تسجيل الدخول", &body)
}

async fn login_form() -> Response {
    login_page(None).into_response()
}

async fn login(
    State(state): State<AppState>,
    jar: CookieJar,
    Form(form): Form<LoginForm>,
) -> Response {
    let Some((id, hash)) = auth::find_user(&state.pool, form.username.trim()).await else {
        return login_page(Some("بيانات الدخول غير صحيحة")).into_response();
    };
    if !auth::verify_password(&form.password, &hash) {
        return login_page(Some("بيانات الدخول غير صحيحة")).into_response();
    }

    let token = auth::create_session(&state.pool, id).await;
    let cookie = Cookie::build(("session", token))
        .http_only(true)
        .same_site(SameSite::Lax)
        .path("/")
        .build();
    (jar.add(cookie), Redirect::to("/invoices")).into_response()
}

async fn logout(State(state): State<AppState>, jar: CookieJar) -> Response {
    if let Some(c) = jar.get("session") {
        auth::delete_session(&state.pool, c.value()).await;
    }
    let empty = Cookie::build(("session", "")).path("/").build();
    (jar.add(empty), Redirect::to("/login")).into_response()
}

async fn account(State(state): State<AppState>, jar: CookieJar) -> Response {
    let Some((_id, username)) = current_user(&jar, &state.pool).await else {
        return Redirect::to("/login").into_response();
    };
    let body = format!(
        r#"<div class="card narrow"><h1>الحساب</h1>
<p>مستخدم: <strong>{username}</strong></p>
<form method="post" action="/account">
<label>كلمة المرور الحالية</label><input name="current" type="password" required>
<label>كلمة المرور الجديدة (8 أحرف على الأقل)</label><input name="new_password" type="password" required>
<button type="submit">تغيير كلمة المرور</button>
</form></div>"#,
        username = esc(&username)
    );
    page("الحساب", &body).into_response()
}

async fn change_password(
    State(state): State<AppState>,
    jar: CookieJar,
    Form(form): Form<ChangePasswordForm>,
) -> Response {
    let Some((id, username)) = current_user(&jar, &state.pool).await else {
        return Redirect::to("/login").into_response();
    };
    let Some((_uid, hash)) = auth::find_user(&state.pool, &username).await else {
        return Redirect::to("/login").into_response();
    };
    if !auth::verify_password(&form.current, &hash) {
        return page("الحساب", "<div class=\"card\"><h1>كلمة المرور الحالية غير صحيحة</h1></div>").into_response();
    }
    if form.new_password.chars().count() < 8 {
        return page("الحساب", "<div class=\"card\"><h1>كلمة المرور الجديدة قصيرة (8 أحرف على الأقل)</h1></div>").into_response();
    }
    let new_hash = auth::hash_password(&form.new_password);
    auth::update_password(&state.pool, id, &new_hash).await;
    page("الحساب", "<div class=\"card\"><h1>تم تغيير كلمة المرور ✅</h1></div>").into_response()
}

// ===== الصفحات الرئيسية =====

async fn home() -> Redirect {
    Redirect::to("/invoices")
}

async fn new_invoice_form(State(state): State<AppState>, jar: CookieJar) -> Response {
    if current_user(&jar, &state.pool).await.is_none() {
        return Redirect::to("/login").into_response();
    }
    let parties = fetch_parties(&state.pool).await;
    let mut options = String::new();
    for p in &parties {
        options.push_str(&format!(
            "<option value=\"{}\">{} ({} — {})</option>",
            p.id,
            esc(&p.full_name),
            esc(&p.city),
            esc(&p.phone)
        ));
    }
    let empty = if parties.is_empty() {
        "<p class=\"meta\">لا توجد أطراف بعد — أضف الأطراف أولاً من صفحة «الأطراف».</p>"
    } else {
        ""
    };

    // الأسعار المحدّثة للتعبئة التلقائية.
    let rate_map = latest_rates_map(&state.pool).await;
    let rates_json = serde_json::to_string(&rate_map).unwrap_or_else(|_| "{}".to_string());
    let mut curs: Vec<String> = rate_map.keys().cloned().collect();
    curs.sort();
    let mut datalist = String::from("<option value=\"SYP\"></option>");
    for c in &curs {
        datalist.push_str(&format!("<option value=\"{}\"></option>", esc(c)));
    }

    let body = format!(
        r#"<div class="card"><h1>إصدار فاتورة</h1>{empty}
<form method="post" action="/new">
<label>المرسل</label><select name="sender_id" required>{options}</select>
<label>المستلم</label><select name="receiver_id" required>{options}</select>
<label>العملة المصدر</label><input name="source_currency" list="curlist" value="USD" required>
<label>العملة الهدف</label><input name="target_currency" list="curlist" value="SYP" required>
<datalist id="curlist">{datalist}</datalist>
<label>المبلغ (بالعملة المصدر)</label><input name="amount_source" type="number" step="0.01" min="0" required>
<label>سعر الصرف (تعبئة تلقائية — يمكن تعديله)</label><input name="rate" type="number" step="0.0001" min="0" required>
<label>الرسم</label><input name="fee" type="number" step="0.01" min="0" value="0">
<button type="submit">إصدار الفاتورة</button>
</form>
<script>
var RATES = {rates_json};
function calcRate() {{
  var src = document.querySelector('[name=source_currency]').value.toUpperCase().trim();
  var dst = document.querySelector('[name=target_currency]').value.toUpperCase().trim();
  var rs = RATES[src] || 0;
  var rd = RATES[dst] || 0;
  var rate = 0;
  if (dst === 'SYP') {{ rate = rs; }}
  else if (src === 'SYP') {{ rate = rd ? 1/rd : 0; }}
  else if (rs && rd) {{ rate = rs / rd; }}
  if (rate > 0) {{ document.querySelector('[name=rate]').value = rate.toFixed(4); }}
}}
document.querySelector('[name=source_currency]').addEventListener('input', calcRate);
document.querySelector('[name=target_currency]').addEventListener('input', calcRate);
calcRate();
</script></div>"#
    );
    page("إصدار فاتورة", &body).into_response()
}

async fn create_invoice(
    State(state): State<AppState>,
    jar: CookieJar,
    Form(form): Form<NewInvoiceForm>,
) -> Response {
    if current_user(&jar, &state.pool).await.is_none() {
        return Redirect::to("/login").into_response();
    }
    let sender = fetch_party(&state.pool, form.sender_id).await;
    let receiver = fetch_party(&state.pool, form.receiver_id).await;
    let amount_target = form.amount_source * form.rate;

    let date: String = sqlx::query_scalar("SELECT date('now')")
        .fetch_one(&state.pool)
        .await
        .unwrap_or_default();

    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM invoices")
        .fetch_one(&state.pool)
        .await
        .unwrap_or(0);

    let invoice_number = format!("INV-2026-{:06}", count + 1);
    let central = central_ref(count + 1, &date);

    let tx_result = match sqlx::query(
        "INSERT INTO transactions (ref_number, date, source_currency, target_currency, amount_source, amount_target, rate, sender_id, receiver_id, fee) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&central)
    .bind(&date)
    .bind(&form.source_currency)
    .bind(&form.target_currency)
    .bind(form.amount_source)
    .bind(amount_target)
    .bind(form.rate)
    .bind(form.sender_id)
    .bind(form.receiver_id)
    .bind(form.fee)
    .execute(&state.pool)
    .await
    {
        Ok(r) => r,
        Err(e) => {
            return page("خطأ", &format!("<div class=\"card\"><h1>تعذّر الإصدار</h1><p>{}</p></div>", esc(&e.to_string()))).into_response();
        }
    };

    let tx_id = tx_result.last_insert_rowid();

    let fp = invoice::invoice_fingerprint(
        &invoice_number,
        &central,
        &sender.full_name,
        &receiver.full_name,
        form.amount_source,
        amount_target,
        &date,
        &state.secret,
    );

    if let Err(e) = sqlx::query(
        "INSERT INTO invoices (invoice_number, transaction_id, central_ref, fingerprint) VALUES (?, ?, ?, ?)",
    )
    .bind(&invoice_number)
    .bind(tx_id)
    .bind(&central)
    .bind(&fp)
    .execute(&state.pool)
    .await
    {
        return page("خطأ", &format!("<div class=\"card\"><h1>تعذّر حفظ الفاتورة</h1><p>{}</p></div>", esc(&e.to_string()))).into_response();
    }

    let rec = models::InvoiceRecord {
        invoice_number: invoice_number.clone(),
        central_ref: central.clone(),
        fingerprint: fp.clone(),
        date: date.clone(),
        sender: sender.full_name.clone(),
        receiver: receiver.full_name.clone(),
        source_currency: form.source_currency.clone(),
        target_currency: form.target_currency.clone(),
        amount_source: form.amount_source,
        amount_target,
        rate: form.rate,
        fee: form.fee,
    };

    page("الفاتورة", &render_invoice(&rec)).into_response()
}

fn render_invoice(rec: &models::InvoiceRecord) -> String {
    let verify_url = format!(
        "{}/verify/{}?fp={}",
        base_url(),
        rec.invoice_number,
        rec.fingerprint
    );
    let qr = qr_svg(&verify_url);
    format!(
        r#"<div class="card">
<h1>فاتورة تحويل عملات</h1>
<p class="meta">رقم الفاتورة: <span class="mono">{inv}</span> &nbsp;|&nbsp; المرجع المركزي (سجل الصرف): <span class="mono">{ref_}</span></p>
<table>
<tr><th>المرسل</th><td>{sender}</td></tr>
<tr><th>المستلم</th><td>{receiver}</td></tr>
<tr><th>العملة المصدر</th><td>{src}</td></tr>
<tr><th>العملة الهدف</th><td>{dst}</td></tr>
<tr><th>المبلغ (مصدر)</th><td>{amount_src}</td></tr>
<tr><th>المبلغ (هدف)</th><td>{amount_dst}</td></tr>
<tr><th>سعر الصرف</th><td>{rate}</td></tr>
<tr><th>الرسم</th><td>{fee}</td></tr>
<tr><th>التاريخ</th><td>{date}</td></tr>
<tr><th>البصمة</th><td class="mono" style="font-size:.8rem">{fp}</td></tr>
</table>
<div style="margin-top:14px"><div class="qr">{qr}</div><p class="meta">امسح للتحقق من الفاتورة</p></div>
<div class="no-print" style="margin-top:14px"><button type="button" onclick="window.print()">طباعة / حفظ PDF</button></div>
</div>"#,
        inv = esc(&rec.invoice_number),
        ref_ = esc(&rec.central_ref),
        sender = esc(&rec.sender),
        receiver = esc(&rec.receiver),
        src = esc(&rec.source_currency),
        dst = esc(&rec.target_currency),
        amount_src = fmt_amount(rec.amount_source),
        amount_dst = fmt_amount(rec.amount_target),
        rate = fmt_amount(rec.rate),
        fee = fmt_amount(rec.fee),
        date = esc(&rec.date),
        fp = esc(&rec.fingerprint),
        qr = qr,
    )
}

async fn list_invoices(State(state): State<AppState>, jar: CookieJar) -> Response {
    if current_user(&jar, &state.pool).await.is_none() {
        return Redirect::to("/login").into_response();
    }
    let rows = sqlx::query(
        "SELECT i.invoice_number, i.central_ref, i.fingerprint, t.date, t.source_currency, t.target_currency, t.amount_source, t.amount_target, s.full_name AS sender, r.full_name AS receiver
         FROM invoices i
         JOIN transactions t ON t.id = i.transaction_id
         JOIN parties s ON s.id = t.sender_id
         JOIN parties r ON r.id = t.receiver_id
         ORDER BY i.id DESC",
    )
    .fetch_all(&state.pool)
    .await
    .unwrap_or_default();

    let mut body = String::from(r#"<div class="card"><h1>الفواتير</h1><table><tr><th>الرقم</th><th>التاريخ</th><th>المرسل</th><th>المستلم</th><th>المبلغ</th><th></th></tr>"#);

    for r in &rows {
        let inv: String = r.get("invoice_number");
        let date: String = r.get("date");
        let sender: String = r.get("sender");
        let receiver: String = r.get("receiver");
        let amount: f64 = r.get("amount_source");
        let src: String = r.get("source_currency");
        body.push_str(&format!(
            "<tr><td class=\"mono\">{}</td><td>{}</td><td>{}</td><td>{}</td><td>{} {}</td><td><a href=\"/invoice/{}\">عرض/طباعة</a> · <a href=\"/verify/{}\">تحقق</a></td></tr>",
            esc(&inv),
            esc(&date),
            esc(&sender),
            esc(&receiver),
            fmt_amount(amount),
            esc(&src),
            esc(&inv),
            esc(&inv)
        ));
    }

    if rows.is_empty() {
        body.push_str("<tr><td colspan=\"6\">لا توجد فواتير بعد.</td></tr>");
    }

    body.push_str("</table></div>");
    page("الفواتير", &body).into_response()
}

/// عرض فاتورة محددة (محمي) مع زر الطباعة/PDF.
async fn view_invoice(
    State(state): State<AppState>,
    jar: CookieJar,
    Path(inv): Path<String>,
) -> Response {
    if current_user(&jar, &state.pool).await.is_none() {
        return Redirect::to("/login").into_response();
    }
    let row = sqlx::query(
        "SELECT i.invoice_number, i.central_ref, i.fingerprint, t.date, t.source_currency, t.target_currency, t.amount_source, t.amount_target, t.rate, t.fee, s.full_name AS sender, r.full_name AS receiver
         FROM invoices i
         JOIN transactions t ON t.id = i.transaction_id
         JOIN parties s ON s.id = t.sender_id
         JOIN parties r ON r.id = t.receiver_id
         WHERE i.invoice_number = ?",
    )
    .bind(&inv)
    .fetch_optional(&state.pool)
    .await
    .unwrap_or_default();

    let Some(r) = row else {
        return page("غير موجودة", &format!("<div class=\"card\"><h1>لا توجد فاتورة {}</h1></div>", esc(&inv))).into_response();
    };

    let rec = models::InvoiceRecord {
        invoice_number: r.get("invoice_number"),
        central_ref: r.get("central_ref"),
        fingerprint: r.get("fingerprint"),
        date: r.get("date"),
        sender: r.get("sender"),
        receiver: r.get("receiver"),
        source_currency: r.get("source_currency"),
        target_currency: r.get("target_currency"),
        amount_source: r.get("amount_source"),
        amount_target: r.get("amount_target"),
        rate: r.get("rate"),
        fee: r.get("fee"),
    };
    page("الفاتورة", &render_invoice(&rec)).into_response()
}

// ===== التحقق (عام — بلا تسجيل دخول) =====

fn verify_form() -> Response {
    let body = r#"<div class="card"><h1>التحقق من فاتورة</h1>
<form method="get" action="/verify">
<label>رقم الفاتورة</label><input name="invoice" placeholder="INV-2026-000001" required>
<button type="submit">تحقق</button>
</form></div>"#;
    page("تحقق", body).into_response()
}

async fn verify_page(State(state): State<AppState>, Query(q): Query<VerifyQuery>) -> Response {
    match &q.invoice {
        Some(inv) if !inv.is_empty() => verify_and_render(&state, inv, q.fp.as_deref()).await,
        _ => verify_form(),
    }
}

async fn verify_invoice(
    State(state): State<AppState>,
    Path(inv): Path<String>,
    Query(q): Query<VerifyQuery>,
) -> Response {
    verify_and_render(&state, &inv, q.fp.as_deref()).await
}

async fn verify_and_render(state: &AppState, invoice_number: &str, provided_fp: Option<&str>) -> Response {
    let row = sqlx::query(
        "SELECT i.invoice_number, i.central_ref, i.fingerprint, t.date, t.source_currency, t.target_currency, t.amount_source, t.amount_target, t.rate, t.fee, s.full_name AS sender, r.full_name AS receiver
         FROM invoices i
         JOIN transactions t ON t.id = i.transaction_id
         JOIN parties s ON s.id = t.sender_id
         JOIN parties r ON r.id = t.receiver_id
         WHERE i.invoice_number = ?",
    )
    .bind(invoice_number)
    .fetch_optional(&state.pool)
    .await
    .unwrap_or_default();

    let Some(r) = row else {
        let body = format!("<div class=\"card\"><h1>غير موجودة</h1><p>لا توجد فاتورة بالرقم <span class=\"mono\">{}</span></p></div>", esc(invoice_number));
        return page("تحقق", &body).into_response();
    };

    let stored_fp: String = r.get("fingerprint");

    let valid = match provided_fp {
        Some(provided) => verify::is_valid(&stored_fp, provided),
        None => {
            let sender: String = r.get("sender");
            let receiver: String = r.get("receiver");
            let amount_src: f64 = r.get("amount_source");
            let amount_dst: f64 = r.get("amount_target");
            let date: String = r.get("date");
            let central_ref: String = r.get("central_ref");
            let computed = invoice::invoice_fingerprint(
                invoice_number,
                &central_ref,
                &sender,
                &receiver,
                amount_src,
                amount_dst,
                &date,
                &state.secret,
            );
            verify::is_valid(&stored_fp, &computed)
        }
    };

    let rec = models::InvoiceRecord {
        invoice_number: r.get("invoice_number"),
        central_ref: r.get("central_ref"),
        fingerprint: stored_fp.clone(),
        date: r.get("date"),
        sender: r.get("sender"),
        receiver: r.get("receiver"),
        source_currency: r.get("source_currency"),
        target_currency: r.get("target_currency"),
        amount_source: r.get("amount_source"),
        amount_target: r.get("amount_target"),
        rate: r.get("rate"),
        fee: r.get("fee"),
    };

    let badge = if valid {
        "<span class=\"valid\">صحيحة ✅</span>"
    } else {
        "<span class=\"invalid\">غير صحيحة ❌</span>"
    };

    let body = format!(
        r#"<div class="card"><h1>نتيجة التحقق</h1><p>{badge}</p>{invoice}</div>"#,
        badge = badge,
        invoice = render_invoice(&rec)
    );
    page("التحقق", &body).into_response()
}

/// API تحقق برمجي (JSON) — عام: يستطيع أي نظام أو جهة مركزية التحقق من فاتورة.
async fn api_verify(
    State(state): State<AppState>,
    Path(inv): Path<String>,
    Query(q): Query<VerifyQuery>,
) -> Response {
    let row = sqlx::query(
        "SELECT i.invoice_number, i.central_ref, i.fingerprint, t.date, t.source_currency, t.target_currency, t.amount_source, t.amount_target, t.rate, t.fee, s.full_name AS sender, r.full_name AS receiver
         FROM invoices i
         JOIN transactions t ON t.id = i.transaction_id
         JOIN parties s ON s.id = t.sender_id
         JOIN parties r ON r.id = t.receiver_id
         WHERE i.invoice_number = ?",
    )
    .bind(&inv)
    .fetch_optional(&state.pool)
    .await
    .unwrap_or_default();

    let Some(r) = row else {
        return json_response(404, serde_json::json!({ "valid": false, "error": "not_found" }));
    };

    let stored_fp: String = r.get("fingerprint");
    let valid = match q.fp.as_deref() {
        Some(provided) => verify::is_valid(&stored_fp, provided),
        None => {
            let sender: String = r.get("sender");
            let receiver: String = r.get("receiver");
            let amount_src: f64 = r.get("amount_source");
            let amount_dst: f64 = r.get("amount_target");
            let date: String = r.get("date");
            let central_ref: String = r.get("central_ref");
            let computed = invoice::invoice_fingerprint(
                &inv, &central_ref, &sender, &receiver, amount_src, amount_dst, &date, &state.secret,
            );
            verify::is_valid(&stored_fp, &computed)
        }
    };

    json_response(
        200,
        serde_json::json!({
            "valid": valid,
            "invoice_number": r.get::<String,_>("invoice_number"),
            "central_ref": r.get::<String,_>("central_ref"),
            "date": r.get::<String,_>("date"),
            "sender": r.get::<String,_>("sender"),
            "receiver": r.get::<String,_>("receiver"),
            "source_currency": r.get::<String,_>("source_currency"),
            "target_currency": r.get::<String,_>("target_currency"),
            "amount_source": r.get::<f64,_>("amount_source"),
            "amount_target": r.get::<f64,_>("amount_target"),
            "rate": r.get::<f64,_>("rate"),
            "fee": r.get::<f64,_>("fee"),
            "fingerprint": stored_fp,
        }),
    )
}

// ===== الأطراف =====

async fn list_parties(State(state): State<AppState>, jar: CookieJar) -> Response {
    if current_user(&jar, &state.pool).await.is_none() {
        return Redirect::to("/login").into_response();
    }
    let parties = fetch_parties(&state.pool).await;
    let mut rows = String::new();
    for p in &parties {
        rows.push_str(&format!(
            "<tr><td>{}</td><td class=\"mono\">{}</td><td>{}</td><td>{}</td><td class=\"mono\" style=\"direction:ltr;text-align:left\">{}</td></tr>",
            esc(&p.full_name),
            esc(&p.national_id),
            esc(&p.address_line),
            esc(&p.city),
            esc(&p.phone)
        ));
    }

    let body = format!(
        r#"<div class="card"><h1>الأطراف (العناوين الشخصية)</h1>
<table><tr><th>الاسم</th><th>الرقم الوطني</th><th>العنوان</th><th>المدينة</th><th>الهاتف</th></tr>{rows}</table>
</div>
<div class="card"><h1>إضافة طرف</h1>
<form method="post" action="/parties">
<label>الاسم الكامل</label><input name="full_name" required>
<label>الرقم الوطني</label><input name="national_id">
<label>العنوان</label><input name="address_line">
<label>المدينة</label><input name="city">
<label>الهاتف</label><input name="phone">
<button type="submit">إضافة</button>
</form></div>"#
    );
    page("الأطراف", &body).into_response()
}

async fn create_party(
    State(state): State<AppState>,
    jar: CookieJar,
    Form(form): Form<NewPartyForm>,
) -> Response {
    if current_user(&jar, &state.pool).await.is_none() {
        return Redirect::to("/login").into_response();
    }
    if form.full_name.trim().is_empty() {
        return page("خطأ", "<div class=\"card\"><h1>الاسم مطلوب</h1></div>").into_response();
    }

    if let Err(e) = sqlx::query(
        "INSERT INTO parties (full_name, national_id, address_line, city, phone) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(form.full_name.trim())
    .bind(form.national_id.trim())
    .bind(form.address_line.trim())
    .bind(form.city.trim())
    .bind(form.phone.trim())
    .execute(&state.pool)
    .await
    {
        return page("خطأ", &format!("<div class=\"card\"><h1>تعذّر الحفظ</h1><p>{}</p></div>", esc(&e.to_string()))).into_response();
    }

    Redirect::to("/parties").into_response()
}

// ===== أسعار العملات (مصرف سورية المركزي + الليرة اليوم) =====

async fn rates_page(State(state): State<AppState>, jar: CookieJar) -> Response {
    if current_user(&jar, &state.pool).await.is_none() {
        return Redirect::to("/login").into_response();
    }
    render_rates_page(&state, "").await
}

async fn refresh_rates(State(state): State<AppState>, jar: CookieJar) -> Response {
    if current_user(&jar, &state.pool).await.is_none() {
        return Redirect::to("/login").into_response();
    }

    let today: String = sqlx::query_scalar("SELECT date('now')")
        .fetch_one(&state.pool)
        .await
        .unwrap_or_default();

    let mut errors: Vec<String> = Vec::new();
    let mut stored = 0usize;

    match rates::fetch_cb_syria(&state.client).await {
        Ok(rows) => stored += upsert_rates(&state.pool, &rows).await,
        Err(e) => errors.push(format!("مصرف سورية المركزي: {}", e)),
    }
    match rates::fetch_lira_today(&state.client, &today).await {
        Ok(rows) => stored += upsert_rates(&state.pool, &rows).await,
        Err(e) => errors.push(format!("الليرة اليوم: {}", e)),
    }

    let note = if errors.is_empty() {
        format!("<p class=\"valid\">تم تحديث {} سعراً بنجاح ✅</p>", stored)
    } else {
        format!(
            "<p class=\"invalid\">تم تحديث {} سعراً. أخطاء: {}</p>",
            stored,
            esc(&errors.join(" | "))
        )
    };

    render_rates_page(&state, &note).await
}

async fn upsert_rates(pool: &sqlx::SqlitePool, rows: &[rates::RateRow]) -> usize {
    let mut n = 0;
    for r in rows {
        let res = sqlx::query(
            "INSERT INTO rates (source, currency, buy, sell, rate_date, fetched_at) VALUES (?, ?, ?, ?, ?, datetime('now'))
             ON CONFLICT(source, currency) DO UPDATE SET buy=excluded.buy, sell=excluded.sell, rate_date=excluded.rate_date, fetched_at=excluded.fetched_at",
        )
        .bind(&r.source)
        .bind(&r.currency)
        .bind(r.buy)
        .bind(r.sell)
        .bind(&r.rate_date)
        .execute(pool)
        .await;
        if res.is_ok() {
            n += 1;
        }
    }
    n
}

async fn render_rates_page(state: &AppState, note: &str) -> Response {
    let rows = sqlx::query(
        "SELECT source, currency, buy, sell, rate_date, fetched_at FROM rates ORDER BY source, currency",
    )
    .fetch_all(&state.pool)
    .await
    .unwrap_or_default();

    let mut body = format!(
        r#"<div class="card"><h1>أسعار العملات</h1><p class="meta">المصادر: مصرف سورية المركزي (رسمي) + الليرة اليوم (sp-today.com).</p>{note}<form method="post" action="/rates/refresh"><button type="submit">تحديث الأسعار الآن</button></form></div>"#
    );

    let mut sources: Vec<String> = Vec::new();
    for r in &rows {
        let s: String = r.get("source");
        if !sources.contains(&s) {
            sources.push(s);
        }
    }

    if sources.is_empty() {
        body.push_str("<div class=\"card\"><p>لا توجد أسعار بعد — اضغط «تحديث الأسعار الآن».</p></div>");
    }

    for src in &sources {
        body.push_str(&format!(
            "<div class=\"card\"><h2>{}</h2><table><tr><th>العملة</th><th>شراء</th><th>مبيع</th><th>تاريخ النشرة</th><th>آخر تحديث</th></tr>",
            esc(src)
        ));
        for r in &rows {
            let s: String = r.get("source");
            if &s != src {
                continue;
            }
            let cur: String = r.get("currency");
            let buy: f64 = r.get("buy");
            let sell: f64 = r.get("sell");
            let rd: String = r.try_get("rate_date").unwrap_or_default();
            let fa: String = r.get("fetched_at");
            body.push_str(&format!(
                "<tr><td class=\"mono\">{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                esc(&cur),
                fmt_amount(buy),
                fmt_amount(sell),
                esc(&rd),
                esc(&fa)
            ));
        }
        body.push_str("</table></div>");
    }

    page("أسعار العملات", &body).into_response()
}

// ===== التقارير =====

async fn reports_page(State(state): State<AppState>, jar: CookieJar) -> Response {
    if current_user(&jar, &state.pool).await.is_none() {
        return Redirect::to("/login").into_response();
    }

    let total_invoices: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM invoices")
        .fetch_one(&state.pool)
        .await
        .unwrap_or(0);
    let total_parties: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM parties")
        .fetch_one(&state.pool)
        .await
        .unwrap_or(0);

    let by_cur = sqlx::query(
        "SELECT source_currency, COUNT(*) AS cnt, SUM(amount_source) AS sum_src, SUM(amount_target) AS sum_dst FROM transactions GROUP BY source_currency ORDER BY cnt DESC",
    )
    .fetch_all(&state.pool)
    .await
    .unwrap_or_default();

    let by_day = sqlx::query(
        "SELECT date, COUNT(*) AS cnt, SUM(amount_source) AS sum_src FROM transactions GROUP BY date ORDER BY date DESC LIMIT 10",
    )
    .fetch_all(&state.pool)
    .await
    .unwrap_or_default();

    let top_senders = sqlx::query(
        "SELECT p.full_name AS name, COUNT(*) AS cnt FROM transactions t JOIN parties p ON p.id = t.sender_id GROUP BY p.id ORDER BY cnt DESC LIMIT 5",
    )
    .fetch_all(&state.pool)
    .await
    .unwrap_or_default();

    let mut body = format!(
        "<div class=\"card\"><h1>التقارير</h1><p>عدد الفواتير: <strong>{}</strong> · عدد الأطراف: <strong>{}</strong></p></div>",
        total_invoices, total_parties
    );

    body.push_str(r#"<div class="card"><h2>تصدير سجل الصرف</h2><p class="meta">ملف تقرير للبنك المركزي (CSV/JSON) يشمل كل الفواتير مع بيانات الأطراف والبصمة:</p><a class="btn" href="/export.csv">تحميل CSV</a> <a class="btn" href="/export.json">تحميل JSON</a></div>"#);

    body.push_str("<div class=\"card\"><h2>حسب العملة</h2><table><tr><th>العملة</th><th>عدد الفواتير</th><th>إجمالي المبلغ (مصدر)</th><th>إجمالي المبلغ (هدف)</th></tr>");
    for r in &by_cur {
        let cur: String = r.get("source_currency");
        let cnt: i64 = r.get("cnt");
        let sum_src: f64 = r.try_get("sum_src").unwrap_or(0.0);
        let sum_dst: f64 = r.try_get("sum_dst").unwrap_or(0.0);
        body.push_str(&format!(
            "<tr><td class=\"mono\">{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            esc(&cur),
            cnt,
            fmt_amount(sum_src),
            fmt_amount(sum_dst)
        ));
    }
    if by_cur.is_empty() {
        body.push_str("<tr><td colspan=\"4\">لا بيانات.</td></tr>");
    }
    body.push_str("</table></div>");

    body.push_str("<div class=\"card\"><h2>آخر الأيام</h2><table><tr><th>التاريخ</th><th>عدد الفواتير</th><th>إجمالي المبلغ (مصدر)</th></tr>");
    for r in &by_day {
        let date: String = r.get("date");
        let cnt: i64 = r.get("cnt");
        let sum_src: f64 = r.try_get("sum_src").unwrap_or(0.0);
        body.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td>{}</td></tr>",
            esc(&date),
            cnt,
            fmt_amount(sum_src)
        ));
    }
    if by_day.is_empty() {
        body.push_str("<tr><td colspan=\"3\">لا بيانات.</td></tr>");
    }
    body.push_str("</table></div>");

    body.push_str("<div class=\"card\"><h2>أكثر المرسلين</h2><table><tr><th>الاسم</th><th>عدد الفواتير</th></tr>");
    for r in &top_senders {
        let name: String = r.get("name");
        let cnt: i64 = r.get("cnt");
        body.push_str(&format!(
            "<tr><td>{}</td><td>{}</td></tr>",
            esc(&name),
            cnt
        ));
    }
    if top_senders.is_empty() {
        body.push_str("<tr><td colspan=\"2\">لا بيانات.</td></tr>");
    }
    body.push_str("</table></div>");

    page("التقارير", &body).into_response()
}

// ===== تصدير سجل الصرف (CSV / JSON للبنك المركزي) =====

const EXPORT_SELECT: &str = "SELECT i.invoice_number, i.central_ref, i.fingerprint, t.date, t.source_currency, t.target_currency, t.amount_source, t.amount_target, t.rate, t.fee, s.full_name AS sender, s.national_id AS sender_nid, s.address_line AS sender_addr, r.full_name AS receiver, r.national_id AS receiver_nid, r.address_line AS receiver_addr
FROM invoices i
JOIN transactions t ON t.id = i.transaction_id
JOIN parties s ON s.id = t.sender_id
JOIN parties r ON r.id = t.receiver_id
ORDER BY i.id";

async fn export_rows(pool: &sqlx::SqlitePool) -> Vec<sqlx::sqlite::SqliteRow> {
    sqlx::query(EXPORT_SELECT)
        .fetch_all(pool)
        .await
        .unwrap_or_default()
}

async fn export_csv(State(state): State<AppState>, jar: CookieJar) -> Response {
    if current_user(&jar, &state.pool).await.is_none() {
        return Redirect::to("/login").into_response();
    }
    let rows = export_rows(&state.pool).await;
    let date: String = sqlx::query_scalar("SELECT date('now')")
        .fetch_one(&state.pool)
        .await
        .unwrap_or_default();

    let mut csv = String::new();
    csv.push('\u{FEFF}'); // BOM — ليقرأ Excel العربية بشكل صحيح
    csv.push_str("invoice_number,central_ref,date,sender,sender_national_id,sender_address,receiver,receiver_national_id,receiver_address,source_currency,target_currency,amount_source,amount_target,rate,fee,fingerprint\n");
    for r in &rows {
        let fields = vec![
            r.get::<String, _>("invoice_number"),
            r.get::<String, _>("central_ref"),
            r.get::<String, _>("date"),
            r.get::<String, _>("sender"),
            r.try_get::<String, _>("sender_nid").unwrap_or_default(),
            r.try_get::<String, _>("sender_addr").unwrap_or_default(),
            r.get::<String, _>("receiver"),
            r.try_get::<String, _>("receiver_nid").unwrap_or_default(),
            r.try_get::<String, _>("receiver_addr").unwrap_or_default(),
            r.get::<String, _>("source_currency"),
            r.get::<String, _>("target_currency"),
            format!("{:.2}", r.get::<f64, _>("amount_source")),
            format!("{:.2}", r.get::<f64, _>("amount_target")),
            format!("{:.4}", r.get::<f64, _>("rate")),
            format!("{:.2}", r.get::<f64, _>("fee")),
            r.get::<String, _>("fingerprint"),
        ];
        csv.push_str(&fields.iter().map(|f| csv_escape(f)).collect::<Vec<_>>().join(","));
        csv.push('\n');
    }

    let mut resp = Response::new(axum::body::Body::from(csv));
    resp.headers_mut().insert(
        axum::http::header::CONTENT_TYPE,
        axum::http::header::HeaderValue::from_static("text/csv; charset=utf-8"),
    );
    let dispo = format!("attachment; filename=\"sarf-{}.csv\"", date);
    if let Ok(v) = axum::http::header::HeaderValue::from_str(&dispo) {
        resp.headers_mut().insert(axum::http::header::CONTENT_DISPOSITION, v);
    }
    resp
}

async fn export_json(State(state): State<AppState>, jar: CookieJar) -> Response {
    if current_user(&jar, &state.pool).await.is_none() {
        return Redirect::to("/login").into_response();
    }
    let rows = export_rows(&state.pool).await;
    let date: String = sqlx::query_scalar("SELECT date('now')")
        .fetch_one(&state.pool)
        .await
        .unwrap_or_default();

    let mut arr: Vec<serde_json::Value> = Vec::new();
    for r in &rows {
        arr.push(serde_json::json!({
            "invoice_number": r.get::<String,_>("invoice_number"),
            "central_ref": r.get::<String,_>("central_ref"),
            "date": r.get::<String,_>("date"),
            "sender": r.get::<String,_>("sender"),
            "sender_national_id": r.try_get::<String,_>("sender_nid").unwrap_or_default(),
            "sender_address": r.try_get::<String,_>("sender_addr").unwrap_or_default(),
            "receiver": r.get::<String,_>("receiver"),
            "receiver_national_id": r.try_get::<String,_>("receiver_nid").unwrap_or_default(),
            "receiver_address": r.try_get::<String,_>("receiver_addr").unwrap_or_default(),
            "source_currency": r.get::<String,_>("source_currency"),
            "target_currency": r.get::<String,_>("target_currency"),
            "amount_source": r.get::<f64,_>("amount_source"),
            "amount_target": r.get::<f64,_>("amount_target"),
            "rate": r.get::<f64,_>("rate"),
            "fee": r.get::<f64,_>("fee"),
            "fingerprint": r.get::<String,_>("fingerprint"),
        }));
    }

    let body = serde_json::to_string_pretty(&arr).unwrap_or_else(|_| "[]".to_string());
    let mut resp = Response::new(axum::body::Body::from(body));
    resp.headers_mut().insert(
        axum::http::header::CONTENT_TYPE,
        axum::http::header::HeaderValue::from_static("application/json; charset=utf-8"),
    );
    let dispo = format!("attachment; filename=\"sarf-{}.json\"", date);
    if let Ok(v) = axum::http::header::HeaderValue::from_str(&dispo) {
        resp.headers_mut().insert(axum::http::header::CONTENT_DISPOSITION, v);
    }
    resp
}

// ===== الجهة المركزية (سحب السجل عبر API) =====

#[derive(Deserialize)]
struct RegisterQuery {
    key: Option<String>,
}

/// يبني مصفوفة JSON لكل فواتير السجل (نفس بيانات التصدير).
async fn register_array(pool: &sqlx::SqlitePool) -> Vec<serde_json::Value> {
    let rows = export_rows(pool).await;
    let mut arr: Vec<serde_json::Value> = Vec::new();
    for r in &rows {
        arr.push(serde_json::json!({
            "invoice_number": r.get::<String,_>("invoice_number"),
            "central_ref": r.get::<String,_>("central_ref"),
            "date": r.get::<String,_>("date"),
            "sender": r.get::<String,_>("sender"),
            "sender_national_id": r.try_get::<String,_>("sender_nid").unwrap_or_default(),
            "sender_address": r.try_get::<String,_>("sender_addr").unwrap_or_default(),
            "receiver": r.get::<String,_>("receiver"),
            "receiver_national_id": r.try_get::<String,_>("receiver_nid").unwrap_or_default(),
            "receiver_address": r.try_get::<String,_>("receiver_addr").unwrap_or_default(),
            "source_currency": r.get::<String,_>("source_currency"),
            "target_currency": r.get::<String,_>("target_currency"),
            "amount_source": r.get::<f64,_>("amount_source"),
            "amount_target": r.get::<f64,_>("amount_target"),
            "rate": r.get::<f64,_>("rate"),
            "fee": r.get::<f64,_>("fee"),
            "fingerprint": r.get::<String,_>("fingerprint"),
        }));
    }
    arr
}

/// سحب السجل (برمجي) — يتطلب مفتاحاً صحيحاً في ?key=.
async fn api_register(State(state): State<AppState>, Query(q): Query<RegisterQuery>) -> Response {
    let expected = db::get_setting(&state.pool, "register_api_key")
        .await
        .unwrap_or_default();
    let provided = q.key.unwrap_or_default();
    if expected.is_empty() || provided != expected {
        return json_response(401, serde_json::json!({ "error": "unauthorized" }));
    }
    let arr = register_array(&state.pool).await;
    json_response(200, serde_json::json!({ "count": arr.len(), "invoices": arr }))
}

/// صفحة إدارة مفتاح الجهة المركزية (محمية).
async fn register_page(State(state): State<AppState>, jar: CookieJar) -> Response {
    if current_user(&jar, &state.pool).await.is_none() {
        return Redirect::to("/login").into_response();
    }
    let key = db::get_or_create_register_key(&state.pool).await;
    let url = format!("{}/api/register?key={}", base_url(), key);
    let body = format!(
        r#"<div class="card"><h1>الجهة المركزية (سحب السجل)</h1>
<p class="meta">رابط تسحبه الجهة المركزية (مثل البنك المركزي) دورياً للحصول على كل الفواتير (JSON):</p>
<p class="mono" style="word-break:break-all;background:#f5f5f5;padding:8px">{url}</p>
<p class="meta">المفتاح (سري — شاركه مع الجهة المركزية فقط): <span class="mono">{key}</span></p>
<form method="post" action="/register"><button type="submit">تجديد المفتاح</button></form>
</div>"#,
        url = esc(&url),
        key = esc(&key)
    );
    page("الجهة المركزية", &body).into_response()
}

/// يُجدّد مفتاح الجهة المركزية (يفقد الرابط القديم صلاحيته).
async fn regenerate_register_key(State(state): State<AppState>, jar: CookieJar) -> Response {
    if current_user(&jar, &state.pool).await.is_none() {
        return Redirect::to("/login").into_response();
    }
    let new_key = db::random_hex(24);
    db::set_setting(&state.pool, "register_api_key", &new_key).await;
    Redirect::to("/register").into_response()
}

// ===== النسخ الاحتياطي =====

/// ينشئ نسخة احتياطية متسقة عبر VACUUM INTO (آمن مع WAL).
async fn make_backup(pool: &sqlx::SqlitePool) -> Result<String, String> {
    let dir = "data/backups";
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let ts: String = sqlx::query_scalar("SELECT strftime('%Y%m%d-%H%M%S','now')")
        .fetch_one(pool)
        .await
        .map_err(|e| e.to_string())?;
    let path = format!("{}/invoice-{}.db", dir, ts);
    let sql = format!("VACUUM INTO '{}'", path.replace('\'', "''"));
    sqlx::query(&sql)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(path)
}

async fn backup_page(State(state): State<AppState>, jar: CookieJar) -> Response {
    if current_user(&jar, &state.pool).await.is_none() {
        return Redirect::to("/login").into_response();
    }
    render_backup_page(&state, "").await
}

async fn create_backup(State(state): State<AppState>, jar: CookieJar) -> Response {
    if current_user(&jar, &state.pool).await.is_none() {
        return Redirect::to("/login").into_response();
    }
    let note = match make_backup(&state.pool).await {
        Ok(path) => format!(
            "<p class=\"valid\">تم إنشاء نسخة احتياطية: <span class=\"mono\">{}</span> ✅</p>",
            esc(&path)
        ),
        Err(e) => format!("<p class=\"invalid\">تعذّر النسخ الاحتياطي: {}</p>", esc(&e)),
    };
    render_backup_page(&state, &note).await
}

async fn render_backup_page(_state: &AppState, note: &str) -> Response {
    let mut files: Vec<(String, u64)> = Vec::new();
    if let Ok(rd) = std::fs::read_dir("data/backups") {
        for entry in rd.flatten() {
            if let Ok(meta) = entry.metadata() {
                if meta.is_file() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    files.push((name, meta.len()));
                }
            }
        }
    }
    files.sort_by(|a, b| b.0.cmp(&a.0));

    let mut body = format!(
        r#"<div class="card"><h1>النسخ الاحتياطي</h1><p class="meta">نسخة يومية تلقائية + زر يدوي. مكان النسخ: <span class="mono">data/backups/</span></p>{note}<form method="post" action="/backup"><button type="submit">إنشاء نسخة احتياطية الآن</button></form></div>"#
    );

    body.push_str("<div class=\"card\"><h2>النسخ المتوفرة</h2><table><tr><th>الملف</th><th>الحجم</th></tr>");
    for (name, size) in &files {
        body.push_str(&format!(
            "<tr><td class=\"mono\">{}</td><td>{} KB</td></tr>",
            esc(name),
            size / 1024
        ));
    }
    if files.is_empty() {
        body.push_str("<tr><td colspan=\"2\">لا توجد نسخ بعد.</td></tr>");
    }
    body.push_str("</table></div>");

    page("النسخ الاحتياطي", &body).into_response()
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let db_path = std::env::var("DATABASE_PATH").unwrap_or_else(|_| "data/invoice.db".to_string());
    let pool = db::init(&db_path).await?;

    // المفتاح السري: يولَّد ويُخزَّن تلقائياً — لا حاجة لأي إعداد يدوي.
    let secret = db::get_or_create_secret(&pool).await;

    // حساب المدير: يُنشأ بكلمة مرور عشوائية عند أول تشغيل وتُطبع مرة واحدة.
    if let Some(pw) = auth::seed_admin(&pool).await {
        println!("==========================================");
        println!("تم إنشاء حساب المدير");
        println!("اسم المستخدم: admin");
        println!("كلمة المرور (احفظها — تُعرض مرة واحدة): {pw}");
        println!("غيّرها فور الدخول من صفحة «الحساب».");
        println!("==========================================");
    }

    // نسخة احتياطية يومية تلقائية (كل 24 ساعة).
    let backup_pool = pool.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(24 * 3600)).await;
            let _ = make_backup(&backup_pool).await;
        }
    });

    let client = reqwest::Client::builder()
        .user_agent("remittance-invoice/0.2")
        .timeout(std::time::Duration::from_secs(20))
        .build()?;

    let state = AppState {
        pool,
        secret: Arc::new(secret),
        client,
    };

    let app = Router::new()
        .route("/", get(home))
        .route("/login", get(login_form).post(login))
        .route("/logout", get(logout))
        .route("/account", get(account).post(change_password))
        .route("/new", get(new_invoice_form).post(create_invoice))
        .route("/invoices", get(list_invoices))
        .route("/invoice/:invoice", get(view_invoice))
        .route("/verify", get(verify_page))
        .route("/verify/:invoice", get(verify_invoice))
        .route("/api/verify/:invoice", get(api_verify))
        .route("/parties", get(list_parties).post(create_party))
        .route("/rates", get(rates_page))
        .route("/rates/refresh", post(refresh_rates))
        .route("/reports", get(reports_page))
        .route("/export.csv", get(export_csv))
        .route("/export.json", get(export_json))
        .route("/register", get(register_page).post(regenerate_register_key))
        .route("/api/register", get(api_register))
        .route("/backup", get(backup_page).post(create_backup))
        .with_state(state);

    let addr = SocketAddr::from(([127, 0, 0, 1], 8080));
    let listener = tokio::net::TcpListener::bind(addr).await?;
    println!("سجل الصرف يعمل على http://{addr}");
    axum::serve(listener, app).await?;
    Ok(())
}
