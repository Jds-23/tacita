use anyhow::{Context, Result, ensure};

pub fn parse(text: &str, decimals: u32) -> Result<u64> {
    let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
    let digits = |part: &str| part.bytes().all(|byte| byte.is_ascii_digit());
    ensure!(
        !whole.is_empty() && digits(whole) && digits(fraction),
        "amount is not a number"
    );
    ensure!(
        fraction.len() <= decimals as usize,
        "amount has more than {decimals} decimals"
    );
    let padding = decimals - u32::try_from(fraction.len())?;
    let scaled: u128 = format!("{whole}{fraction}").parse().context("amount is too large")?;
    let units = 10u128
        .checked_pow(padding)
        .and_then(|factor| scaled.checked_mul(factor))
        .context("amount is too large")?;
    u64::try_from(units).context("amount is too large")
}

pub fn format(units: u128, decimals: u32) -> String {
    let width = decimals as usize + 1;
    let digits = format!("{units:0width$}");
    let (whole, fraction) = digits.split_at(digits.len() - decimals as usize);
    let fraction = fraction.trim_end_matches('0');
    if fraction.is_empty() {
        whole.to_owned()
    } else {
        format!("{whole}.{fraction}")
    }
}
