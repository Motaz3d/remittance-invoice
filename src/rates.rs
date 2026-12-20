use regex::Regex;
use serde_json::Value;

/// صف سعر عملة من مصدر محدد.
#[derive(Debug, Clone)]
pub struct RateRow {
    pub source: String,
    pub currency: String,
    pub buy: f64,
    pub sell: f64,
    pub rate_date: String,
}

fn parse_num(s: &str) -> Option<f64> {
    s.replace(',', "").trim().parse::<f64>().ok()
}

/// المصدر الرسمي: مصرف سورية المركزي (cb.gov.sy).
/// يقرأ واجهة JSON النظيفة: /api/chrome → ticker.ar.r = [["KWD","435.28"], ...]
pub async fn fetch_cb_syria(client: &reqwest::Client) -> Result<Vec<RateRow>, String> {
    let resp = client
        .get("https://cb.gov.sy/api/chrome")
        .header("accept", "application/json")
        .send()
        .await
        .map_err(|e| format!("تعذّر الاتصال: {}", e))?;

    let v: Value = resp.json().await.map_err(|e| format!("JSON غير صالح: {}", e))?;
    let ar = &v["ticker"]["ar"];
    let header = ar["h"].as_str().unwrap_or("");
    let date_re = Regex::new(r"\d{4}-\d{2}-\d{2}").unwrap();
    let date = date_re
        .find(header)
        .map(|m| m.as_str().to_string())
        .unwrap_or_default();

    let rows = ar["r"].as_array().cloned().unwrap_or_default();
    let mut out = Vec::new();
    for pair in rows {
        if let Some(arr) = pair.as_array() {
            if arr.len() >= 2 {
                let code = arr[0].as_str().unwrap_or("").trim().to_string();
                let rate = arr[1].as_str().and_then(parse_num).unwrap_or(0.0);
                if !code.is_empty() && rate > 0.0 {
                    out.push(RateRow {
                        source: "مصرف سورية المركزي".to_string(),
                        currency: code,
                        buy: rate,
                        sell: rate,
                        rate_date: date.clone(),
                    });
                }
            }
        }
    }

    if out.is_empty() {
        return Err("لا توجد أسعار في استجابة المصرف المركزي".to_string());
    }
    Ok(out)
}

/// المصدر السوقي: الليرة اليوم (sp-today.com).
/// يقرأ جدول HTML من /currencies: لكل صف رمز العملة ثم أول قيمتين (شراء، مبيع).
pub async fn fetch_lira_today(
    client: &reqwest::Client,
    today: &str,
) -> Result<Vec<RateRow>, String> {
    let html = client
        .get("https://sp-today.com/currencies")
        .send()
        .await
        .map_err(|e| format!("تعذّر الاتصال: {}", e))?
        .text()
        .await
        .map_err(|e| format!("تعذّر قراءة الصفحة: {}", e))?;

    let tr_re = Regex::new(r"(?s)<tr[^>]*>(.*?)</tr>").unwrap();
    let code_re = Regex::new(r#"font-bold block">([A-Z]{3})<"#).unwrap();
    let val_re = Regex::new(r#"font-mono font-bold text-lg">([0-9.,]+)"#).unwrap();

    let mut out = Vec::new();
    for cap in tr_re.captures_iter(&html) {
        let row = &cap[1];
        let Some(code) = code_re
            .captures(row)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str().to_string())
        else {
            continue;
        };
        let vals: Vec<f64> = val_re
            .captures_iter(row)
            .filter_map(|c| parse_num(&c[1]))
            .collect();
        if vals.len() >= 2 && vals[0] > 0.0 && vals[1] > 0.0 {
            out.push(RateRow {
                source: "الليرة اليوم".to_string(),
                currency: code,
                buy: vals[0],
                sell: vals[1],
                rate_date: today.to_string(),
            });
        }
    }

    if out.is_empty() {
        return Err("لا توجد أسعار في صفحة الليرة اليوم".to_string());
    }
    Ok(out)
}
