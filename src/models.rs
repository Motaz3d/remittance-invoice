/// طرف (مرسل أو مستلم) — العناوين الشخصية في قاعدة بيانات واضحة.
#[derive(Debug, Clone, Default)]
pub struct Party {
    pub id: i64,
    pub full_name: String,
    pub national_id: String,
    pub address_line: String,
    pub city: String,
    pub phone: String,
}

/// سجل فاتورة كامل للعرض والتحقق.
#[derive(Debug, Clone)]
pub struct InvoiceRecord {
    pub invoice_number: String,
    pub central_ref: String,
    pub fingerprint: String,
    pub date: String,
    pub sender: String,
    pub receiver: String,
    pub source_currency: String,
    pub target_currency: String,
    pub amount_source: f64,
    pub amount_target: f64,
    pub rate: f64,
    pub fee: f64,
}
