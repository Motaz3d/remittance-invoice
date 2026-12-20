use rand::rngs::OsRng;
use rand::RngCore;
use sqlx::sqlite::{SqlitePool, SqlitePoolOptions};
use std::path::Path;

// الجداول تُنشأ عند أول تشغيل. للإنتاج لاحقاً انتقل إلى «الهجرات المُرقّمة».
const SCHEMA: &[&str] = &[
    "CREATE TABLE IF NOT EXISTS parties (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        full_name TEXT NOT NULL,
        national_id TEXT UNIQUE,
        address_line TEXT,
        city TEXT,
        phone TEXT,
        created_at TEXT NOT NULL DEFAULT (datetime('now'))
    )",
    "CREATE TABLE IF NOT EXISTS currencies (
        code TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        rate_to_base REAL NOT NULL DEFAULT 1.0
    )",
    "CREATE TABLE IF NOT EXISTS transactions (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        ref_number TEXT NOT NULL UNIQUE,
        date TEXT NOT NULL,
        source_currency TEXT NOT NULL,
        target_currency TEXT NOT NULL,
        amount_source REAL NOT NULL,
        amount_target REAL NOT NULL,
        rate REAL NOT NULL,
        sender_id INTEGER REFERENCES parties(id),
        receiver_id INTEGER REFERENCES parties(id),
        fee REAL NOT NULL DEFAULT 0,
        status TEXT NOT NULL DEFAULT 'issued'
    )",
    "CREATE TABLE IF NOT EXISTS invoices (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        invoice_number TEXT NOT NULL UNIQUE,
        transaction_id INTEGER NOT NULL REFERENCES transactions(id),
        central_ref TEXT NOT NULL,
        fingerprint TEXT NOT NULL,
        issued_at TEXT NOT NULL DEFAULT (datetime('now'))
    )",
    "CREATE TABLE IF NOT EXISTS users (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        username TEXT NOT NULL UNIQUE,
        password_hash TEXT NOT NULL,
        role TEXT NOT NULL DEFAULT 'operator'
    )",
    "CREATE TABLE IF NOT EXISTS sessions (
        token TEXT PRIMARY KEY,
        user_id INTEGER NOT NULL REFERENCES users(id),
        created_at TEXT NOT NULL DEFAULT (datetime('now'))
    )",
    "CREATE TABLE IF NOT EXISTS settings (
        key TEXT PRIMARY KEY,
        value TEXT NOT NULL
    )",
    "CREATE TABLE IF NOT EXISTS rates (
        source TEXT NOT NULL,
        currency TEXT NOT NULL,
        buy REAL NOT NULL,
        sell REAL NOT NULL,
        rate_date TEXT,
        fetched_at TEXT NOT NULL DEFAULT (datetime('now')),
        PRIMARY KEY (source, currency)
    )",
];

/// سلسلة عشوائية سداسية عشرية (أمان عالٍ عبر OsRng).
pub fn random_hex(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    OsRng.fill_bytes(&mut buf);
    buf.iter().map(|b| format!("{:02x}", b)).collect()
}

/// يفتح (أو ينشئ) قاعدة البيانات ويهيّئ الجداول.
pub async fn init(db_path: &str) -> Result<SqlitePool, sqlx::Error> {
    if let Some(parent) = Path::new(db_path).parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }

    let url = format!("sqlite://{}?mode=rwc", db_path);
    let pool = SqlitePoolOptions::new().max_connections(5).connect(&url).await?;

    sqlx::query("PRAGMA journal_mode=WAL").execute(&pool).await?;
    sqlx::query("PRAGMA foreign_keys=ON").execute(&pool).await?;

    for stmt in SCHEMA {
        sqlx::query(stmt).execute(&pool).await?;
    }

    Ok(pool)
}

/// يُعيد المفتاح السري (أو يولّده ويخزّنه تلقائياً عند أول تشغيل).
/// لا حاجة لأي متغير بيئة — النظام يتكفل به، وهذا أبسط وأأمن للمستخدم.
pub async fn get_or_create_secret(pool: &SqlitePool) -> String {
    let existing: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'invoice_secret'")
        .fetch_optional(pool)
        .await
        .ok()
        .flatten();

    if let Some(s) = existing {
        return s;
    }

    let secret = random_hex(32);
    let _ = sqlx::query("INSERT INTO settings (key, value) VALUES ('invoice_secret', ?)")
        .bind(&secret)
        .execute(pool)
        .await;
    secret
}

/// يقرأ قيمة إعداد.
pub async fn get_setting(pool: &SqlitePool, key: &str) -> Option<String> {
    sqlx::query_scalar("SELECT value FROM settings WHERE key = ?")
        .bind(key)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
}

/// يكتب (أو يحدّث) قيمة إعداد.
pub async fn set_setting(pool: &SqlitePool, key: &str, value: &str) {
    let _ = sqlx::query(
        "INSERT INTO settings (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
    )
    .bind(key)
    .bind(value)
    .execute(pool)
    .await;
}

/// مفتاح وصول الجهة المركزية (سحب السجل عبر /api/register) — يُولَّد تلقائياً عند أول طلب.
pub async fn get_or_create_register_key(pool: &SqlitePool) -> String {
    if let Some(k) = get_setting(pool, "register_api_key").await {
        if !k.is_empty() {
            return k;
        }
    }
    let k = random_hex(24);
    set_setting(pool, "register_api_key", &k).await;
    k
}
