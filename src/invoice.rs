use sha2::{Digest, Sha256};

/// بصمة SHA-256 (نص سداسي عشرية) لسلسلة نصية.
pub fn sha256_hex(input: &str) -> String {
    let mut h = Sha256::new();
    h.update(input.as_bytes());
    hex::encode(h.finalize())
}

/// البصمة القانونية للفاتورة: حقول قانونية مفصولة بـ `|` + سرّ الخادم.
/// (للمفتاح السري أضف HMAC لاحقاً — SHA-256 + سرّ يكفي للتحقق الأساسي).
pub fn invoice_fingerprint(
    invoice_number: &str,
    central_ref: &str,
    sender: &str,
    receiver: &str,
    amount_source: f64,
    amount_target: f64,
    date: &str,
    secret: &str,
) -> String {
    let canonical = format!(
        "{}|{}|{}|{}|{:.4}|{:.4}|{}|{}",
        invoice_number, central_ref, sender, receiver, amount_source, amount_target, date, secret
    );
    sha256_hex(&canonical)
}
