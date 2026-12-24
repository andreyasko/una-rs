//! Amounts of money as people read them. The API sends integers of a
//! currency's minor unit and clients format them; what the server words
//! itself (a mail) is formatted here and nowhere else.

/// `amount` minor units of `currency` (ISO 4217) as `locale` writes
/// numbers, with the currency's code after a no-break space: `1,234.50 EUR`
/// in English, `1 234,50 EUR` in Russian. The code, never a sign: `$` is a
/// dozen currencies.
pub fn format_money(amount: i64, currency: &str, locale: &str) -> String {
    let (group, point) = separators(locale);
    let places = decimals(currency);
    // No floating point, so nothing is rounded.
    let digits = format!("{:0>width$}", amount.unsigned_abs(), width = places + 1);
    let (whole, fraction) = digits.split_at(digits.len() - places);
    let mut out = String::new();
    if amount < 0 {
        out.push('-');
    }
    for (i, digit) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            out.push(group);
        }
        out.push(digit);
    }
    if places > 0 {
        out.push(point);
        out.push_str(fraction);
    }
    out.push('\u{a0}');
    out.push_str(currency);
    out
}

/// The decimals of `currency`'s minor unit, as orders count it. The ariary
/// has none here, as at Stripe and in CLDR: its fifth is out of use.
pub fn decimals(currency: &str) -> usize {
    match currency {
        "BIF" | "CLP" | "DJF" | "GNF" | "ISK" | "JPY" | "KMF" | "KRW" | "MGA" | "PYG" | "RWF"
        | "UGX" | "UYI" | "VND" | "VUV" | "XAF" | "XOF" | "XPF" => 0,
        "BHD" | "IQD" | "JOD" | "KWD" | "LYD" | "OMR" | "TND" => 3,
        _ => 2,
    }
}

/// What stands between thousands and before the decimals in `locale`'s
/// language, as CLDR has them (without its exceptions for four digits); a
/// language not listed reads as English.
fn separators(locale: &str) -> (char, char) {
    let language = locale.split(['-', '_']).next().unwrap_or(locale);
    match language {
        "be" | "bg" | "cs" | "et" | "fi" | "fr" | "hu" | "hy" | "ka" | "kk" | "ky" | "lt"
        | "lv" | "nb" | "nn" | "no" | "pl" | "ru" | "sk" | "sq" | "sv" | "uk" => ('\u{a0}', ','),
        "az" | "bs" | "ca" | "da" | "de" | "el" | "es" | "eu" | "gl" | "hr" | "id" | "is"
        | "it" | "mk" | "nl" | "pt" | "ro" | "sl" | "sr" | "tr" | "vi" => ('.', ','),
        _ => (',', '.'),
    }
}

#[cfg(test)]
mod tests {
    use super::format_money;

    /// In `locale`, with ordinary spaces for the no-break ones.
    fn money(amount: i64, currency: &str, locale: &str) -> String {
        format_money(amount, currency, locale).replace('\u{a0}', " ")
    }

    #[test]
    fn an_amount_has_its_currencys_decimals() {
        assert_eq!(money(999, "EUR", "en"), "9.99 EUR");
        assert_eq!(money(5, "EUR", "en"), "0.05 EUR");
        assert_eq!(money(0, "EUR", "en"), "0.00 EUR");
        assert_eq!(money(100, "USD", "en"), "1.00 USD");
        // None: 500 yen are 500, not 5.
        assert_eq!(money(500, "JPY", "en"), "500 JPY");
        assert_eq!(money(0, "JPY", "en"), "0 JPY");
        assert_eq!(money(15_000, "KRW", "en"), "15,000 KRW");
        // Stripe counts these in hundredths; orders don't.
        assert_eq!(money(5, "ISK", "en"), "5 ISK");
        assert_eq!(money(5_000, "UGX", "en"), "5,000 UGX");
        // Three.
        assert_eq!(money(1_500, "KWD", "en"), "1.500 KWD");
        assert_eq!(money(50, "BHD", "en"), "0.050 BHD");
        assert_eq!(money(1_234_567, "TND", "en"), "1,234.567 TND");
    }

    #[test]
    fn an_amount_is_written_as_its_language_does() {
        assert_eq!(money(123_456_789, "EUR", "en-GB"), "1,234,567.89 EUR");
        assert_eq!(money(123_456_789, "EUR", "de"), "1.234.567,89 EUR");
        assert_eq!(money(123_456_789, "EUR", "ru-RU"), "1 234 567,89 EUR");
        assert_eq!(money(100_000, "JPY", "ru"), "100 000 JPY");
        assert_eq!(money(1_500, "KWD", "ru"), "1,500 KWD");
        assert_eq!(money(99_999, "EUR", "ru"), "999,99 EUR");
        assert_eq!(money(123_456, "EUR", "xx"), "1,234.56 EUR");
    }

    #[test]
    fn any_amount_is_written_whole() {
        assert_eq!(
            money(i64::MAX, "EUR", "en"),
            "92,233,720,368,547,758.07 EUR"
        );
        assert_eq!(money(-1_050, "EUR", "en"), "-10.50 EUR");
    }
}
