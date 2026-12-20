/// يقارن البصمة المخزّنة مع المحسوبة (أو المطبوعة على الفاتورة).
pub fn is_valid(stored: &str, provided: &str) -> bool {
    !stored.is_empty() && stored == provided
}
