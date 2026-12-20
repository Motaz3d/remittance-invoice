/// يقارن البصمة المخزّنة مع المحسوبة (أو المطبوعة على الفاتورة).
pub fn is_valid(stored: &str, provided: &str) -> bool {
    !stored.is_empty() && stored == provided
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_when_equal() {
        assert!(is_valid("abc", "abc"));
    }

    #[test]
    fn invalid_when_different() {
        assert!(!is_valid("abc", "abd"));
    }

    #[test]
    fn invalid_when_stored_empty() {
        assert!(!is_valid("", ""));
    }
}
