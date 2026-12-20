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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_is_64_hex_chars() {
        let h = sha256_hex("abc");
        assert_eq!(h.len(), 64);
        assert!(h.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn fingerprint_is_deterministic() {
        let a = invoice_fingerprint("INV-1", "CB-1", "A", "B", 100.0, 14850.0, "2026-12-20", "s");
        let b = invoice_fingerprint("INV-1", "CB-1", "A", "B", 100.0, 14850.0, "2026-12-20", "s");
        assert_eq!(a, b);
    }

    #[test]
    fn fingerprint_changes_when_amount_tampered() {
        let a = invoice_fingerprint("INV-1", "CB-1", "A", "B", 100.0, 14850.0, "2026-12-20", "s");
        let b = invoice_fingerprint("INV-1", "CB-1", "A", "B", 101.0, 14850.0, "2026-12-20", "s");
        assert_ne!(a, b);
    }

    #[test]
    fn fingerprint_changes_when_secret_changes() {
        let a = invoice_fingerprint("INV-1", "CB-1", "A", "B", 100.0, 14850.0, "2026-12-20", "s1");
        let b = invoice_fingerprint("INV-1", "CB-1", "A", "B", 100.0, 14850.0, "2026-12-20", "s2");
        assert_ne!(a, b);
    }
}
