use argon2::{
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use rand::rngs::OsRng;
use sqlx::{Row, SqlitePool};

use crate::db::random_hex;

/// تشفير كلمة المرور (Argon2 — المعيار الحديث لتخزين كلمات المرور).
pub fn hash_password(pw: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(pw.as_bytes(), &salt)
        .map(|h| h.to_string())
        .unwrap_or_default()
}

/// التحقق من كلمة المرور.
pub fn verify_password(pw: &str, hash: &str) -> bool {
    match PasswordHash::new(hash) {
        Ok(parsed) => Argon2::default()
            .verify_password(pw.as_bytes(), &parsed)
            .is_ok(),
        Err(_) => false,
    }
}

/// ينشئ حساب المدير (admin) بكلمة مرور عشوائية عند أول تشغيل، ويعيدها لطباعتها مرة واحدة.
pub async fn seed_admin(pool: &SqlitePool) -> Option<String> {
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
        .fetch_one(pool)
        .await
        .unwrap_or(0);
    if count > 0 {
        return None;
    }

    let pw = random_hex(12); // 24 خانة سداسية عشرية
    let hash = hash_password(&pw);
    sqlx::query("INSERT INTO users (username, password_hash, role) VALUES ('admin', ?, 'admin')")
        .bind(&hash)
        .execute(pool)
        .await
        .ok()?;
    Some(pw)
}

/// يبحث عن مستخدم بالاسم ويعيد (id, كلمة المرور المشفّرة).
pub async fn find_user(pool: &SqlitePool, username: &str) -> Option<(i64, String)> {
    let row = sqlx::query("SELECT id, password_hash FROM users WHERE username = ?")
        .bind(username)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()?;
    Some((row.get("id"), row.get("password_hash")))
}

/// ينشئ جلسة (رمز عشوائي) ويعيد الرمز.
pub async fn create_session(pool: &SqlitePool, user_id: i64) -> String {
    let token = random_hex(32);
    let _ = sqlx::query("INSERT INTO sessions (token, user_id) VALUES (?, ?)")
        .bind(&token)
        .bind(user_id)
        .execute(pool)
        .await;
    token
}

/// يعيد (id, username) للمستخدم صاحب الجلسة، أو None.
pub async fn session_user(pool: &SqlitePool, token: &str) -> Option<(i64, String)> {
    let row = sqlx::query(
        "SELECT u.id, u.username FROM sessions s JOIN users u ON u.id = s.user_id WHERE s.token = ?",
    )
    .bind(token)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()?;
    Some((row.get("id"), row.get("username")))
}

/// يحذف الجلسة (تسجيل الخروج).
pub async fn delete_session(pool: &SqlitePool, token: &str) {
    let _ = sqlx::query("DELETE FROM sessions WHERE token = ?")
        .bind(token)
        .execute(pool)
        .await;
}

/// يحدّث كلمة مرور مستخدم.
pub async fn update_password(pool: &SqlitePool, user_id: i64, new_hash: &str) {
    let _ = sqlx::query("UPDATE users SET password_hash = ? WHERE id = ?")
        .bind(new_hash)
        .bind(user_id)
        .execute(pool)
        .await;
}
