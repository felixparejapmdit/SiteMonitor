//! Financial money engine (D-75): the one integer-centavo implementation, used by the server
//! and (through WASM) the browser. Nothing here touches a float except `Cents::from_legacy_number`,
//! which turns a legacy JSON number into text at once and then follows the decimal rule below.
//!
//! - `Cents`: Philippine peso centavos. Checked arithmetic; overflow is an error, never a wrap.
//! - `Qty`: a quantity in ten-thousandths. More than 4 decimals is refused natively.
//! - Rounding is half away from zero, applied only at input (more than 2 decimals of money),
//!   at quantity × unit price and at division. Sums and balances are exact integers.
//! - Negative amounts are refused where the data model refuses them (`Cents::parse`, `mul_qty`, `div_qty`).
//!   Balances (cash, variance) are signed `Cents`.
//!
//! Source of the rules: BMP V3.3 (`02 BMP/src/js/app.js` `Money`, `getEffectivePrice`,
//! `getPurchasePaymentBreakdown`; `rust/bmp_core/src/{money,sanity,models}.rs`).

use std::fmt;

use chrono::NaiveDate;

use serde::{Deserialize, Serialize};

/// Longest expression the input box accepts.
pub const MAX_EXPRESSION_LEN: usize = 200;
const MAX_DEPTH: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoneyError {
    Empty,
    Invalid,
    TooManyDecimals,
    Negative,
    Overflow,
    DivisionByZero,
    TooLong,
}

impl fmt::Display for MoneyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            MoneyError::Empty => "Enter an amount.",
            MoneyError::Invalid => "That isn't a valid amount. Use digits, a decimal point and + - * / ( ).",
            MoneyError::TooManyDecimals => "Use at most 4 decimals for a quantity.",
            MoneyError::Negative => "A negative amount isn't allowed here.",
            MoneyError::Overflow => "That number is too large.",
            MoneyError::DivisionByZero => "You can't divide by zero.",
            MoneyError::TooLong => "That expression is too long.",
        })
    }
}

impl std::error::Error for MoneyError {}

type R<T> = Result<T, MoneyError>;

/// Philippine peso centavos. Signed, because balances can be negative; amounts that must not be
/// negative are checked where they are parsed and written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Cents(pub i64);

/// A quantity in ten-thousandths (4 decimals): `Qty(25_000)` is 2.5.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Qty(pub i64);

/// Integer division of `n` by `d > 0`, rounding half away from zero.
fn round_div(n: i128, d: i128) -> i128 {
    let (q, r) = (n / d, n % d);
    if r.abs() * 2 >= d {
        q + n.signum()
    } else {
        q
    }
}

/// Splits `12.345` into ("12", "345"). At least one digit is required.
fn split_decimal(s: &str) -> R<(&str, &str)> {
    let (w, f) = s.split_once('.').unwrap_or((s, ""));
    let digits = |t: &str| t.bytes().all(|b| b.is_ascii_digit());
    if (w.is_empty() && f.is_empty()) || !digits(w) || !digits(f) {
        return Err(MoneyError::Invalid);
    }
    Ok((w, f))
}

/// The decimal text as an integer of `10^-scale` units, rounded half away from zero at `scale`
/// (the first dropped digit decides, which is exact for decimal text). Also says whether anything was dropped.
fn scale_decimal(s: &str, scale: usize) -> R<(i64, bool)> {
    let (w, f) = split_decimal(s)?;
    let kept: String = f.chars().chain(std::iter::repeat('0')).take(scale).collect();
    let rest = f.get(scale..).unwrap_or("");
    let digits = format!("{w}{kept}");
    let digits = digits.trim_start_matches('0');
    let mut v: i64 = if digits.is_empty() { 0 } else { digits.parse().map_err(|_| MoneyError::Overflow)? };
    if rest.as_bytes().first().is_some_and(|b| *b >= b'5') {
        v = v.checked_add(1).ok_or(MoneyError::Overflow)?;
    }
    Ok((v, rest.bytes().any(|b| b != b'0')))
}

/// Text typed into an amount box: the peso sign, thousands commas and spaces are ignored.
fn clean(text: &str) -> R<(bool, String)> {
    let s: String = text.chars().filter(|c| !matches!(c, '\u{20b1}' | ',') && !c.is_whitespace()).collect();
    if s.is_empty() {
        return Err(MoneyError::Empty);
    }
    Ok(match s.strip_prefix('-') {
        Some(rest) => (true, rest.to_string()),
        None => (false, s),
    })
}

impl Cents {
    pub const ZERO: Cents = Cents(0);

    /// A plain amount such as `1,234.5` or `₱1,234.567` (rounded half away from zero to centavos).
    /// A negative sign is refused.
    pub fn parse(text: &str) -> R<Cents> {
        Cents::parse_rounded(text).map(|(c, _)| c)
    }

    /// `parse`, and whether anything past the centavos was rounded away (an import reports it).
    pub fn parse_rounded(text: &str) -> R<(Cents, bool)> {
        let (neg, s) = clean(text)?;
        let (v, rounded) = scale_decimal(&s, 2)?;
        if neg {
            return Err(MoneyError::Negative);
        }
        Ok((Cents(v), rounded))
    }

    /// What a person types into an amount box: a plain amount or an expression (`15354 - 155`).
    /// The result is rounded half away from zero and must not be negative.
    pub fn parse_input(text: &str) -> R<Cents> {
        eval_amount(&text.replace('\u{20b1}', "").replace(',', ""))
    }

    /// A number read from a legacy JSON file. It is turned into its shortest decimal text at once
    /// (the text the file held) and then follows `parse`; no float arithmetic is done.
    pub fn from_legacy_number(v: f64) -> R<Cents> {
        Cents::from_legacy_number_rounded(v).map(|(c, _)| c)
    }

    pub fn from_legacy_number_rounded(v: f64) -> R<(Cents, bool)> {
        if !v.is_finite() {
            return Err(MoneyError::Invalid);
        }
        Cents::parse_rounded(&format!("{v}"))
    }

    pub fn checked_add(self, o: Cents) -> R<Cents> {
        self.0.checked_add(o.0).map(Cents).ok_or(MoneyError::Overflow)
    }

    pub fn checked_sub(self, o: Cents) -> R<Cents> {
        self.0.checked_sub(o.0).map(Cents).ok_or(MoneyError::Overflow)
    }

    pub fn sum(items: impl IntoIterator<Item = Cents>) -> R<Cents> {
        items.into_iter().try_fold(Cents::ZERO, Cents::checked_add)
    }

    /// `max(0, self)`.
    pub fn at_least_zero(self) -> Cents {
        Cents(self.0.max(0))
    }

    pub fn is_negative(self) -> bool {
        self.0 < 0
    }

    /// Unit price × quantity, rounded half away from zero to centavos. Neither may be negative.
    pub fn mul_qty(self, q: Qty) -> R<Cents> {
        if self.0 < 0 || q.0 < 0 {
            return Err(MoneyError::Negative);
        }
        let v = round_div(self.0 as i128 * q.0 as i128, 10_000);
        i64::try_from(v).map(Cents).map_err(|_| MoneyError::Overflow)
    }

    /// An amount divided by a quantity, rounded half away from zero to centavos.
    pub fn div_qty(self, q: Qty) -> R<Cents> {
        if self.0 < 0 || q.0 < 0 {
            return Err(MoneyError::Negative);
        }
        if q.0 == 0 {
            return Err(MoneyError::DivisionByZero);
        }
        let v = round_div(self.0 as i128 * 10_000, q.0 as i128);
        i64::try_from(v).map(Cents).map_err(|_| MoneyError::Overflow)
    }

    /// `₱1,234.56`, or `-₱1,234.56`: the one place money is turned into text.
    pub fn format(self) -> String {
        let abs = self.0.unsigned_abs();
        let whole = (abs / 100).to_string();
        let mut grouped = String::new();
        for (i, ch) in whole.chars().enumerate() {
            if i > 0 && (whole.len() - i) % 3 == 0 {
                grouped.push(',');
            }
            grouped.push(ch);
        }
        format!("{}\u{20b1}{grouped}.{:02}", if self.0 < 0 { "-" } else { "" }, abs % 100)
    }
}

impl fmt::Display for Cents {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.format())
    }
}

impl Qty {
    pub fn is_positive(self) -> bool {
        self.0 > 0
    }

    /// A quantity typed natively: more than 4 decimals is refused (trailing zeros are fine).
    pub fn parse(text: &str) -> R<Qty> {
        match Qty::parse_rounded(text)? {
            (q, false) => Ok(q),
            (_, true) => Err(MoneyError::TooManyDecimals),
        }
    }

    /// A quantity from a file: rounded half away from zero at 4 decimals; says whether it was rounded.
    pub fn parse_rounded(text: &str) -> R<(Qty, bool)> {
        let (neg, s) = clean(text)?;
        let (v, rounded) = scale_decimal(&s, 4)?;
        if neg {
            return Err(MoneyError::Negative);
        }
        Ok((Qty(v), rounded))
    }

    /// What a person types into a quantity box: a plain quantity or an expression (`100+50`), commas ignored.
    /// Unlike `parse`, extra decimals are rounded (`eval_qty`), so a typed `1.23456` becomes `1.2346`.
    pub fn parse_input(text: &str) -> R<Qty> {
        eval_qty(&text.replace(',', ""))
    }

    pub fn from_legacy_number(v: f64) -> R<(Qty, bool)> {
        if !v.is_finite() {
            return Err(MoneyError::Invalid);
        }
        Qty::parse_rounded(&format!("{v}"))
    }

    /// `2.5`, `45`, `0.0001`.
    pub fn format(self) -> String {
        let (w, f) = (self.0 / 10_000, self.0 % 10_000);
        if f == 0 {
            w.to_string()
        } else {
            format!("{w}.{f:04}").trim_end_matches('0').to_string()
        }
    }
}

impl fmt::Display for Qty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.format())
    }
}

// ---- expression input: + - * / ( ), decimals and spaces; no eval ----

/// An exact fraction, so `1/3*3` is 1 and rounding happens once, at the end.
#[derive(Clone, Copy)]
struct Ratio {
    n: i128,
    d: i128,
}

fn gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

impl Ratio {
    fn new(n: i128, d: i128) -> R<Ratio> {
        if d == 0 {
            return Err(MoneyError::DivisionByZero);
        }
        let g = gcd(n.unsigned_abs(), d.unsigned_abs()).max(1) as i128;
        let sign = if d < 0 { -1 } else { 1 };
        Ok(Ratio { n: sign * (n / g), d: sign * (d / g) })
    }

    fn op(self, o: Ratio, f: fn(Ratio, Ratio) -> Option<(i128, i128)>) -> R<Ratio> {
        let (n, d) = f(self, o).ok_or(MoneyError::Overflow)?;
        Ratio::new(n, d)
    }

    fn add(self, o: Ratio) -> R<Ratio> {
        self.op(o, |a, b| Some((a.n.checked_mul(b.d)?.checked_add(b.n.checked_mul(a.d)?)?, a.d.checked_mul(b.d)?)))
    }

    fn sub(self, o: Ratio) -> R<Ratio> {
        self.op(o, |a, b| Some((a.n.checked_mul(b.d)?.checked_sub(b.n.checked_mul(a.d)?)?, a.d.checked_mul(b.d)?)))
    }

    fn mul(self, o: Ratio) -> R<Ratio> {
        self.op(o, |a, b| Some((a.n.checked_mul(b.n)?, a.d.checked_mul(b.d)?)))
    }

    fn div(self, o: Ratio) -> R<Ratio> {
        if o.n == 0 {
            return Err(MoneyError::DivisionByZero);
        }
        self.op(o, |a, b| Some((a.n.checked_mul(b.d)?, a.d.checked_mul(b.n)?)))
    }

    fn neg(self) -> R<Ratio> {
        Ok(Ratio { n: self.n.checked_neg().ok_or(MoneyError::Overflow)?, d: self.d })
    }

    /// `self × 10^scale`, rounded half away from zero.
    fn scaled(self, scale: u32) -> R<i64> {
        let k = 10i128.checked_pow(scale).ok_or(MoneyError::Overflow)?;
        let v = round_div(self.n.checked_mul(k).ok_or(MoneyError::Overflow)?, self.d);
        i64::try_from(v).map_err(|_| MoneyError::Overflow)
    }
}

struct Parser<'a> {
    s: &'a [u8],
    pos: usize,
    depth: usize,
}

impl Parser<'_> {
    fn peek(&mut self) -> Option<u8> {
        while self.s.get(self.pos).is_some_and(|b| b.is_ascii_whitespace()) {
            self.pos += 1;
        }
        self.s.get(self.pos).copied()
    }

    fn expr(&mut self) -> R<Ratio> {
        let mut v = self.term()?;
        while let Some(op @ (b'+' | b'-')) = self.peek() {
            self.pos += 1;
            let r = self.term()?;
            v = if op == b'+' { v.add(r)? } else { v.sub(r)? };
        }
        Ok(v)
    }

    fn term(&mut self) -> R<Ratio> {
        let mut v = self.unary()?;
        while let Some(op @ (b'*' | b'/')) = self.peek() {
            self.pos += 1;
            let r = self.unary()?;
            v = if op == b'*' { v.mul(r)? } else { v.div(r)? };
        }
        Ok(v)
    }

    fn unary(&mut self) -> R<Ratio> {
        let mut negative = false;
        while let Some(b @ (b'+' | b'-')) = self.peek() {
            self.pos += 1;
            negative ^= b == b'-';
        }
        let v = self.primary()?;
        if negative {
            v.neg()
        } else {
            Ok(v)
        }
    }

    fn primary(&mut self) -> R<Ratio> {
        if self.peek() == Some(b'(') {
            self.pos += 1;
            self.depth += 1;
            if self.depth > MAX_DEPTH {
                return Err(MoneyError::Invalid);
            }
            let v = self.expr()?;
            if self.peek() != Some(b')') {
                return Err(MoneyError::Invalid);
            }
            self.pos += 1;
            self.depth -= 1;
            return Ok(v);
        }
        let start = self.pos;
        while self.s.get(self.pos).is_some_and(|b| b.is_ascii_digit() || *b == b'.') {
            self.pos += 1;
        }
        // Only ASCII digits and '.' were taken, so this is valid UTF-8.
        let (w, f) = split_decimal(std::str::from_utf8(&self.s[start..self.pos]).map_err(|_| MoneyError::Invalid)?)?;
        if w.len() + f.len() > 36 {
            return Err(MoneyError::Overflow);
        }
        let n: i128 = format!("{w}{f}").parse().map_err(|_| MoneyError::Overflow)?;
        Ratio::new(n, 10i128.pow(f.len() as u32))
    }
}

fn eval_ratio(expr: &str) -> R<Ratio> {
    if expr.trim().is_empty() {
        return Err(MoneyError::Empty);
    }
    if expr.len() > MAX_EXPRESSION_LEN {
        return Err(MoneyError::TooLong);
    }
    if !expr.is_ascii() {
        return Err(MoneyError::Invalid);
    }
    let mut p = Parser { s: expr.as_bytes(), pos: 0, depth: 0 };
    let v = p.expr()?;
    if p.peek().is_some() {
        return Err(MoneyError::Invalid);
    }
    Ok(v)
}

/// An expression as centavos (rounded half away from zero); may be negative.
pub fn eval_cents(expr: &str) -> R<Cents> {
    eval_ratio(expr)?.scaled(2).map(Cents)
}

/// An expression for a field that must not be negative: a negative result is refused.
pub fn eval_amount(expr: &str) -> R<Cents> {
    match eval_cents(expr)? {
        c if c.is_negative() => Err(MoneyError::Negative),
        c => Ok(c),
    }
}

/// An expression as a quantity (rounded half away from zero at 4 decimals); a negative result is refused.
pub fn eval_qty(expr: &str) -> R<Qty> {
    match eval_ratio(expr)?.scaled(4)? {
        q if q < 0 => Err(MoneyError::Negative),
        q => Ok(Qty(q)),
    }
}

// ---- purchases, totals, sanity checks ----

/// V3.3's four stages. A stage never implies a payment, and delivered is not paid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    Quote,
    Deposit,
    Delivered,
    Paid,
}

impl Stage {
    pub const ALL: [Stage; 4] = [Stage::Quote, Stage::Deposit, Stage::Delivered, Stage::Paid];

    pub fn as_str(self) -> &'static str {
        match self {
            Stage::Quote => "quote",
            Stage::Deposit => "deposit",
            Stage::Delivered => "delivered",
            Stage::Paid => "paid",
        }
    }

    pub fn parse(s: &str) -> Option<Stage> {
        Stage::ALL.into_iter().find(|t| t.as_str() == s)
    }

    /// 0 (quote) to 3 (paid): the order a purchase moves forward in.
    pub fn rank(self) -> u8 {
        self as u8
    }
}

/// V3.3's `stageGate`: why a purchase can't move to `stage` yet (`None` when it can).
/// It looks at the recorded payments only; the stage itself pays nothing.
pub fn stage_gate(stage: Stage, effective_price: Cents, down: Cents, full: Cents) -> Option<&'static str> {
    let total = Cents(down.0.saturating_add(full.0));
    if stage == Stage::Deposit && down.0 <= 0 && full.0 <= 0 {
        return Some("Record a down payment before setting Deposit");
    }
    if stage == Stage::Paid && effective_price.0 > 0 {
        if total.0 <= 0 {
            return Some("Record a payment before setting Paid");
        }
        if total < effective_price && full.0 <= 0 {
            return Some("Record remaining payment before setting Paid");
        }
    }
    None
}

/// The stage a save lands on (D-81), never an earlier one: every batch received (and at least one)
/// moves Quote or Deposit to Delivered, and a down payment moves Quote to Deposit.
pub fn auto_stage(stage: Stage, down: Cents, batches_received: &[bool]) -> Stage {
    let all_in = !batches_received.is_empty() && batches_received.iter().all(|r| *r);
    match stage {
        Stage::Quote | Stage::Deposit if all_in => Stage::Delivered,
        Stage::Quote if down.0 > 0 => Stage::Deposit,
        s => s,
    }
}

/// What the duplicate warning compares (D-82): `net` is price minus discount.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DupKey {
    pub item: String,
    pub supplier: String,
    pub delivery_date: Option<NaiveDate>,
    pub net: Cents,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DupRule {
    /// The same delivery date, supplier and net price.
    SameDay,
    /// The same supplier, item and net price, delivered at most three days apart.
    Near,
}

/// Whether `new` looks like `old` (BMP `checkDuplicatePurchase`, with exact centavos). A missing date matches neither rule.
pub fn duplicate_rule(new: &DupKey, old: &DupKey) -> Option<DupRule> {
    let same = |a: &str, b: &str| a.trim().to_lowercase() == b.trim().to_lowercase();
    if new.net != old.net || !same(&new.supplier, &old.supplier) {
        return None;
    }
    match (new.delivery_date?, old.delivery_date?) {
        (a, b) if a == b => Some(DupRule::SameDay),
        (a, b) if (a - b).num_days().abs() <= 3 && same(&new.item, &old.item) => Some(DupRule::Near),
        _ => None,
    }
}

/// What the income duplicate warning compares (D-84).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncomeKey {
    pub date: Option<NaiveDate>,
    pub amount: Cents,
    pub source: String,
}

/// Whether `new` looks like `old`: the same centavos, the same date and the same source (trimmed, any case;
/// two blank sources match). A missing date never matches (BMP `checkDuplicateIncome`, exact centavos).
pub fn income_duplicate(new: &IncomeKey, old: &IncomeKey) -> bool {
    let same = |a: &str, b: &str| a.trim().to_lowercase() == b.trim().to_lowercase();
    new.date.is_some() && new.date == old.date && new.amount == old.amount && same(&new.source, &old.source)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Charge {
    pub amount: Cents,
    /// V3.3: only `paid === false` is unpaid, so an unknown flag counts as paid (as in the legacy formula).
    pub paid: Option<bool>,
}

impl Charge {
    pub fn is_paid(&self) -> bool {
        self.paid != Some(false)
    }
}

/// One purchase's money. A missing amount (`None`) counts as zero, as in V3.3 (`|| 0`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Purchase {
    pub actual: Option<Cents>,
    pub discount: Option<Cents>,
    pub down: Option<Cents>,
    pub full: Option<Cents>,
    /// O-02: whether the full payment already contains the paid charges. `None` = unknown (imports only).
    pub full_includes_charges: Option<bool>,
    pub charges: Vec<Charge>,
}

/// What was paid, split the way V3.3's breakdown splits it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Payment {
    pub down: Cents,
    /// The full payment without the charges it contained.
    pub full_excl_charges: Cents,
    pub paid_charges: Cents,
    pub total: Cents,
    /// The full payment contained the paid charges (stated, or inferred for an unknown flag).
    pub charges_in_full: bool,
    /// The flag was unknown, so V3.3's own formula decided.
    pub inferred: bool,
}

impl Purchase {
    pub fn charges_total(&self) -> R<Cents> {
        Cents::sum(self.charges.iter().map(|c| c.amount))
    }

    pub fn paid_charges(&self) -> R<Cents> {
        Cents::sum(self.charges.iter().filter(|c| c.is_paid()).map(|c| c.amount))
    }

    /// `max(0, max(0, price - discount) + charges)`. Quotes count: committed includes them (V3.3).
    pub fn effective_price(&self) -> R<Cents> {
        let net = self.actual.unwrap_or_default().checked_sub(self.discount.unwrap_or_default())?.at_least_zero();
        Ok(net.checked_add(self.charges_total()?)?.at_least_zero())
    }

    /// Paid = down + full + paid charges, with no double count; the stage plays no part.
    /// When the flag is stated, it decides. When it is unknown, V3.3's own formula decides:
    /// the full payment is taken to contain the paid charges when down + full already reach the
    /// effective price, there are paid charges, and the full payment is at least their size.
    pub fn payment(&self) -> R<Payment> {
        let (down, full) = (self.down.unwrap_or_default(), self.full.unwrap_or_default());
        let charges = self.paid_charges()?;
        let (inside, inferred) = match self.full_includes_charges {
            Some(b) => (b, false),
            None => (down.checked_add(full)? >= self.effective_price()? && charges.0 > 0 && full >= charges, true),
        };
        let paid = down.checked_add(full)?;
        let (full_excl, total) = if inside { (full.checked_sub(charges)?.at_least_zero(), paid) } else { (full, paid.checked_add(charges)?) };
        Ok(Payment { down, full_excl_charges: full_excl, paid_charges: charges, total, charges_in_full: inside, inferred })
    }

    pub fn paid(&self) -> R<Cents> {
        Ok(self.payment()?.total)
    }

    /// An unknown flag with paid charges and a full payment: the two readings give different totals.
    pub fn full_payment_is_ambiguous(&self) -> bool {
        self.full_includes_charges.is_none() && self.full.is_some_and(|f| f.0 > 0) && self.paid_charges().is_ok_and(|c| c.0 > 0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoqLine {
    pub id: String,
    pub name: String,
    pub quantity: Option<Qty>,
    pub est_unit: Option<Cents>,
    /// Stored, though derived: an import may disagree with the rounded product.
    pub est_total: Option<Cents>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PurchaseLine {
    pub id: String,
    pub name: String,
    pub money: Purchase,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProjectStatus {
    Active,
    Audited,
    Completed,
}

impl ProjectStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            ProjectStatus::Active => "active",
            ProjectStatus::Audited => "audited",
            ProjectStatus::Completed => "completed",
        }
    }

    pub fn parse(s: &str) -> Option<ProjectStatus> {
        [ProjectStatus::Active, ProjectStatus::Audited, ProjectStatus::Completed].into_iter().find(|t| t.as_str() == s)
    }
}

/// A project's totals, all in centavos. Definitions are V3.3's (dashboard and ledger):
/// open owner questions O-01 (do quotes count as committed) and O-03 (pending) stay open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Totals {
    /// Sum of the stored BOQ totals.
    pub budget: Cents,
    /// Sum of effective prices, quotes included.
    pub committed: Cents,
    pub paid: Cents,
    /// V3.3: `max(0, committed - paid)` over the project.
    pub pending: Cents,
    /// Corrected view: the sum of each purchase's own `max(0, effective - paid)`, so an overpaid
    /// purchase never hides what another still owes.
    pub pending_by_purchase: Cents,
    /// The sum of each purchase's `max(0, paid - effective)`.
    pub overpaid: Cents,
    /// `income - committed`, signed: V3.3's dashboard "Committed" balance (`committedBalance`).
    pub committed_balance: Cents,
    pub income: Cents,
    /// `income - paid`, signed.
    pub cash: Cents,
    /// `budget - committed`, signed.
    pub variance: Cents,
    /// Committed as a share of the budget, in tenths of a percent (924 = 92.4%); `None` without a budget.
    pub used_permille: Option<i64>,
}

pub fn totals(boq: &[BoqLine], purchases: &[PurchaseLine], incomes: &[Cents]) -> R<Totals> {
    let budget = Cents::sum(boq.iter().map(|b| b.est_total.unwrap_or_default()))?;
    let (mut committed, mut paid, mut by_purchase, mut over) = (Cents::ZERO, Cents::ZERO, Cents::ZERO, Cents::ZERO);
    for p in purchases {
        let (eff, pd) = (p.money.effective_price()?, p.money.paid()?);
        committed = committed.checked_add(eff)?;
        paid = paid.checked_add(pd)?;
        by_purchase = by_purchase.checked_add(eff.checked_sub(pd)?.at_least_zero())?;
        over = over.checked_add(pd.checked_sub(eff)?.at_least_zero())?;
    }
    let income = Cents::sum(incomes.iter().copied())?;
    Ok(Totals {
        budget,
        committed,
        paid,
        pending: committed.checked_sub(paid)?.at_least_zero(),
        pending_by_purchase: by_purchase,
        overpaid: over,
        committed_balance: income.checked_sub(committed)?,
        income,
        cash: income.checked_sub(paid)?,
        variance: budget.checked_sub(committed)?,
        used_permille: (budget.0 > 0).then(|| round_div(committed.0 as i128 * 1000, budget.0 as i128) as i64),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Warning,
    Error,
}

/// V3.3's five invariants, by the names `sanity.rs` gives them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiscrepancyKind {
    #[serde(rename = "PO_OVERPAID")]
    PoOverpaid,
    #[serde(rename = "LEDGER_CHILD_MISMATCH")]
    LedgerChildMismatch,
    #[serde(rename = "BOQ_CALC_MISMATCH")]
    BoqCalcMismatch,
    #[serde(rename = "CLOSEOUT_UNBALANCED")]
    CloseoutUnbalanced,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Discrepancy {
    pub kind: DiscrepancyKind,
    pub severity: Severity,
    pub message: String,
    /// The purchase, BOQ item or project the finding is about.
    pub record_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sanity {
    pub ok: bool,
    pub has_warnings: bool,
    pub discrepancies: Vec<Discrepancy>,
}

/// Runs V3.3's five checks (`sanity.rs`) as one pure function:
/// 1. cash conservation (income - paid; reported in `Totals::cash`, it cannot disagree with itself),
/// 2. PO_OVERPAID (warning): paid more than the effective price,
/// 3. LEDGER_CHILD_MISMATCH (error): down + full + paid charges differ from the paid total,
/// 4. BOQ_CALC_MISMATCH (error): the stored total differs from quantity × unit price,
/// 5. CLOSEOUT_UNBALANCED (warning): a completed or audited project whose paid + returned don't make up the income.
pub fn verify(project_id: &str, status: Option<ProjectStatus>, returned: Option<Cents>, boq: &[BoqLine], purchases: &[PurchaseLine], incomes: &[Cents]) -> R<Sanity> {
    let mut found = vec![];
    let mut paid_total = Cents::ZERO;
    for p in purchases {
        let (eff, pay) = (p.money.effective_price()?, p.money.payment()?);
        paid_total = paid_total.checked_add(pay.total)?;
        if pay.total > eff {
            found.push(Discrepancy {
                kind: DiscrepancyKind::PoOverpaid,
                severity: Severity::Warning,
                message: format!("PO \"{}\": payments ({}) exceed the effective price ({}) by {}", p.name, pay.total, eff, pay.total.checked_sub(eff)?),
                record_id: p.id.clone(),
            });
        }
        let children = pay.down.checked_add(pay.full_excl_charges)?.checked_add(pay.paid_charges)?;
        if children != pay.total {
            found.push(Discrepancy {
                kind: DiscrepancyKind::LedgerChildMismatch,
                severity: Severity::Error,
                message: format!("PO \"{}\": the parts paid ({}) differ from the paid total ({})", p.name, children, pay.total),
                record_id: p.id.clone(),
            });
        }
    }
    for b in boq {
        // Unknown stays unknown: with no quantity or unit price there is nothing to compare.
        if let (Some(q), Some(u), Some(stored)) = (b.quantity, b.est_unit, b.est_total) {
            let expected = u.mul_qty(q)?;
            if stored != expected {
                found.push(Discrepancy {
                    kind: DiscrepancyKind::BoqCalcMismatch,
                    severity: Severity::Error,
                    message: format!("BOQ \"{}\": stored total ({}) differs from quantity \u{d7} unit price ({})", b.name, stored, expected),
                    record_id: b.id.clone(),
                });
            }
        }
    }
    if matches!(status, Some(ProjectStatus::Completed | ProjectStatus::Audited)) {
        let income = Cents::sum(incomes.iter().copied())?;
        let cash = income.checked_sub(paid_total)?;
        let returned = returned.unwrap_or(cash);
        let accounted = paid_total.checked_add(returned)?;
        if cash.0 > 0 && accounted != income {
            found.push(Discrepancy {
                kind: DiscrepancyKind::CloseoutUnbalanced,
                severity: Severity::Warning,
                message: format!("Closeout: accounted ({accounted}) does not balance to the total income ({income})"),
                record_id: project_id.to_string(),
            });
        }
    }
    Ok(Sanity {
        ok: !found.iter().any(|d| d.severity == Severity::Error),
        has_warnings: found.iter().any(|d| d.severity == Severity::Warning),
        discrepancies: found,
    })
}

// ---- the Financial dashboard (BMP 920-963, 1115-1169): pure, so the page and the server agree ----

/// A BOQ item's state from the purchases linked to it (BMP 1130-1169). `linked` holds each linked
/// purchase's stage, `None` when the import could not read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BoqStatus {
    Pending,
    InProgress,
    Purchased,
}

pub fn boq_status(linked: &[Option<Stage>]) -> BoqStatus {
    if linked.iter().any(|s| matches!(s, Some(Stage::Delivered | Stage::Paid))) {
        BoqStatus::Purchased
    } else if linked.is_empty() {
        BoqStatus::Pending
    } else {
        BoqStatus::InProgress
    }
}

/// Purchases per stage; `unknown` counts the imported purchases whose stage was never readable.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageCounts {
    pub quote: i64,
    pub deposit: i64,
    pub delivered: i64,
    pub paid: i64,
    pub unknown: i64,
}

pub fn stage_counts(stages: impl IntoIterator<Item = Option<Stage>>) -> StageCounts {
    let mut c = StageCounts::default();
    for s in stages {
        match s {
            Some(Stage::Quote) => c.quote += 1,
            Some(Stage::Deposit) => c.deposit += 1,
            Some(Stage::Delivered) => c.delivered += 1,
            Some(Stage::Paid) => c.paid += 1,
            None => c.unknown += 1,
        }
    }
    c
}

/// Purchased items, and all items (the progress bar).
pub fn completion(statuses: &[BoqStatus]) -> (i64, i64) {
    (statuses.iter().filter(|s| **s == BoqStatus::Purchased).count() as i64, statuses.len() as i64)
}

/// Indexes of the first `n` items that are not Purchased, in the order given (BMP 920-928).
pub fn top_remaining(statuses: &[BoqStatus], n: usize) -> Vec<usize> {
    statuses.iter().enumerate().filter(|(_, s)| **s != BoqStatus::Purchased).map(|(i, _)| i).take(n).collect()
}

/// The reconciliation badge (BMP-201-10): "Reconciled" when the checks find nothing, else the
/// warnings and the discrepancies (errors) counted.
pub fn badge(s: &Sanity) -> String {
    let warnings = s.discrepancies.iter().filter(|d| d.severity == Severity::Warning).count();
    let errors = s.discrepancies.len() - warnings;
    let mut parts = vec![];
    if warnings > 0 {
        parts.push(format!("{warnings} {}", if warnings == 1 { "warning" } else { "warnings" }));
    }
    if errors > 0 {
        parts.push(format!("{errors} {}", if errors == 1 { "discrepancy" } else { "discrepancies" }));
    }
    if parts.is_empty() {
        "Reconciled".into()
    } else {
        parts.join(", ")
    }
}

#[cfg(test)]
mod board_tests {
    use super::*;

    fn disc(sev: Severity) -> Discrepancy {
        Discrepancy { kind: DiscrepancyKind::PoOverpaid, severity: sev, message: String::new(), record_id: String::new() }
    }

    #[test]
    fn a_boq_item_is_purchased_only_when_a_linked_purchase_is_delivered_or_paid() {
        assert_eq!(boq_status(&[]), BoqStatus::Pending);
        assert_eq!(boq_status(&[Some(Stage::Quote), None]), BoqStatus::InProgress, "an unreadable stage is still a link");
        assert_eq!(boq_status(&[Some(Stage::Deposit), Some(Stage::Delivered)]), BoqStatus::Purchased);
        assert_eq!(boq_status(&[Some(Stage::Paid)]), BoqStatus::Purchased);
    }

    #[test]
    fn stage_counts_and_completion_follow_the_items() {
        let c = stage_counts([Some(Stage::Quote), Some(Stage::Paid), None, Some(Stage::Paid)]);
        assert_eq!((c.quote, c.deposit, c.delivered, c.paid, c.unknown), (1, 0, 0, 2, 1));
        let s = [BoqStatus::Purchased, BoqStatus::Pending, BoqStatus::InProgress, BoqStatus::Purchased];
        assert_eq!(completion(&s), (2, 4));
        assert_eq!(completion(&[]), (0, 0));
    }

    #[test]
    fn the_top_remaining_keeps_the_boq_order_and_skips_the_purchased() {
        let s = [BoqStatus::Purchased, BoqStatus::Pending, BoqStatus::Purchased, BoqStatus::InProgress, BoqStatus::Pending, BoqStatus::Pending, BoqStatus::Pending];
        assert_eq!(top_remaining(&s, 5), vec![1, 3, 4, 5, 6]);
        assert_eq!(top_remaining(&s, 2), vec![1, 3]);
    }

    #[test]
    fn the_badge_words() {
        let mut s = Sanity { ok: true, has_warnings: false, discrepancies: vec![] };
        assert_eq!(badge(&s), "Reconciled");
        s.discrepancies = vec![disc(Severity::Warning), disc(Severity::Warning)];
        assert_eq!(badge(&s), "2 warnings");
        s.discrepancies.push(disc(Severity::Error));
        assert_eq!(badge(&s), "2 warnings, 1 discrepancy");
    }

    #[test]
    fn a_quantity_typed_with_commas_or_an_expression() {
        assert_eq!(Qty::parse_input("1,500").unwrap(), Qty(15_000_000));
        assert_eq!(Qty::parse_input("5/2").unwrap(), Qty(25_000));
        assert_eq!(Qty::parse_input("100+50").unwrap(), Qty(1_500_000));
        assert!(Qty::parse_input("-1").is_err());
        assert!(Qty::parse_input("").is_err());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(s: &str) -> Cents {
        Cents::parse(s).unwrap()
    }

    fn pur(actual: &str, discount: &str, down: &str, full: &str, includes: Option<bool>, charges: &[(&str, Option<bool>)]) -> Purchase {
        Purchase {
            actual: Some(c(actual)),
            discount: Some(c(discount)),
            down: Some(c(down)),
            full: Some(c(full)),
            full_includes_charges: includes,
            charges: charges.iter().map(|(a, p)| Charge { amount: c(a), paid: *p }).collect(),
        }
    }

    // ---- rounding evidence (D-75) ----

    /// JS `Math.round`: ties toward +infinity. For a value >= 0 this is round-half-up.
    fn js_round(x: f64) -> f64 {
        let f = x.floor();
        if x - f >= 0.5 {
            f + 1.0
        } else {
            f
        }
    }

    /// BMP JS `Money.toCents` for a number: `Math.round((num + (num >= 0 ? EPSILON : -EPSILON)) * 100)`.
    fn js_to_cents(v: f64) -> i64 {
        js_round((v + if v >= 0.0 { f64::EPSILON } else { -f64::EPSILON }) * 100.0) as i64
    }

    /// BMP Rust `Money::to_cents`: `((val + epsilon) * 100.0).round() as i64`.
    fn rust_to_cents(v: f64) -> i64 {
        ((v + if v >= 0.0 { f64::EPSILON } else { -f64::EPSILON }) * 100.0).round() as i64
    }

    #[test]
    fn every_half_from_0_005_to_0_995_rounds_up_in_the_decimal_rule() {
        for k in 0..=99i64 {
            let text = format!("0.{k:02}5");
            assert_eq!(Cents::parse(&text).unwrap(), Cents(k + 1), "{text}");
            assert_eq!(Cents::parse(&format!("1234.{k:02}5")).unwrap(), Cents(123_400 + k + 1), "1234.{k:02}5");
        }
        assert_eq!(c("1.004999"), Cents(100));
        assert_eq!(c("1.005"), Cents(101));
        assert_eq!(c("0.001"), Cents(0));
    }

    #[test]
    fn bmp_js_and_rust_to_cents_agree_on_every_non_negative_half() {
        let (mut total, mut apart_from_decimal) = (0, 0);
        for peso in 0..=3_000i64 {
            for k in 0..=99i64 {
                let v: f64 = format!("{peso}.{k:02}5").parse().unwrap();
                assert_eq!(js_to_cents(v), rust_to_cents(v), "JS and Rust toCents differ at {v}");
                total += 1;
                if rust_to_cents(v) != peso * 100 + k + 1 {
                    apart_from_decimal += 1;
                }
            }
        }
        // Evidence for the report: the float rule (with its epsilon) is not the exact decimal rule at larger values.
        eprintln!("halves checked: {total}; float toCents differs from the exact decimal rule at {apart_from_decimal}");
        assert_eq!(total, 300_100);
    }

    #[test]
    fn js_and_rust_round_differ_only_for_negative_halves_which_are_refused() {
        // JS Math.round(-2.5) is -2 and Rust f64::round(-2.5) is -3.
        assert_eq!((js_round(-2.5), (-2.5f64).round()), (-2.0, -3.0));
        // So the two BMP engines disagree for negatives; here a negative never reaches mul or div.
        assert_eq!(Cents(-100).mul_qty(Qty(10_000)), Err(MoneyError::Negative));
        assert_eq!(Cents(100).mul_qty(Qty(-1)), Err(MoneyError::Negative));
        assert_eq!(Cents(-100).div_qty(Qty(20_000)), Err(MoneyError::Negative));
        assert_eq!(Cents(100).div_qty(Qty(-1)), Err(MoneyError::Negative));
        assert_eq!(Cents::parse("-5"), Err(MoneyError::Negative));
        assert_eq!(Cents::parse("-\u{20b1}1,000.00"), Err(MoneyError::Negative));
        assert_eq!(Cents::parse_input("5 - 10"), Err(MoneyError::Negative));
    }

    #[test]
    fn legacy_json_numbers_go_through_their_text() {
        assert_eq!(Cents::from_legacy_number(100.55).unwrap(), Cents(10_055));
        assert_eq!(Cents::from_legacy_number(0.1 + 0.2).unwrap(), Cents(30)); // 0.30000000000000004
        assert_eq!(Cents::from_legacy_number(45250.75).unwrap(), Cents(4_525_075));
        assert_eq!(Cents::from_legacy_number(1e21).unwrap_err(), MoneyError::Overflow);
        assert_eq!(Cents::from_legacy_number(f64::NAN), Err(MoneyError::Invalid));
        assert_eq!(Cents::from_legacy_number(-1.0), Err(MoneyError::Negative));
        assert_eq!(Qty::from_legacy_number(2.5).unwrap(), (Qty(25_000), false));
        assert_eq!(Qty::from_legacy_number(0.12345).unwrap(), (Qty(1_235), true));
    }

    // ---- parse, format, arithmetic ----

    #[test]
    fn parse_and_format() {
        assert_eq!(c("12,345.67"), Cents(1_234_567));
        // core.test.js "Money engine handles exact cents arithmetic and floating point anomalies": 'parses currency string with symbols and commas'
        assert_eq!(c("\u{20b1} 12,345.67"), Cents(1_234_567));
        assert_eq!(c(".5"), Cents(50));
        assert_eq!(c("7"), Cents(700));
        assert_eq!(c("0"), Cents(0));
        assert_eq!(Cents::parse(""), Err(MoneyError::Empty));
        assert_eq!(Cents::parse("   "), Err(MoneyError::Empty));
        assert_eq!(Cents::parse("abc"), Err(MoneyError::Invalid));
        assert_eq!(Cents::parse("1.2.3"), Err(MoneyError::Invalid));
        assert_eq!(Cents::parse("."), Err(MoneyError::Invalid));
        assert_eq!(Cents::parse("99999999999999999999"), Err(MoneyError::Overflow));
        assert_eq!(Cents::parse("92233720368547758.07").unwrap(), Cents(i64::MAX));
        assert_eq!(Cents::parse("92233720368547758.08"), Err(MoneyError::Overflow));
        // bmp_core money.rs test_money_format
        assert_eq!(Cents(42_500_000).format(), "\u{20b1}425,000.00");
        assert_eq!(Cents(35_734_800).format(), "\u{20b1}357,348.00");
        assert_eq!(Cents(6_765_200).format(), "\u{20b1}67,652.00");
        assert_eq!(Cents(-187_800).format(), "-\u{20b1}1,878.00");
        assert_eq!(Cents(5).format(), "\u{20b1}0.05");
        assert_eq!(Cents(-5).to_string(), "-\u{20b1}0.05");
        assert_eq!(Cents(100_000_000).format(), "\u{20b1}1,000,000.00");
        assert_eq!(Cents(i64::MIN).format(), "-\u{20b1}92,233,720,368,547,758.08");
    }

    #[test]
    fn checked_arithmetic_never_wraps() {
        assert_eq!(Cents(i64::MAX).checked_add(Cents(1)), Err(MoneyError::Overflow));
        assert_eq!(Cents(i64::MIN).checked_sub(Cents(1)), Err(MoneyError::Overflow));
        assert_eq!(Cents::sum([Cents(i64::MAX), Cents(1)]), Err(MoneyError::Overflow));
        assert_eq!(Cents(i64::MAX).mul_qty(Qty(20_000)), Err(MoneyError::Overflow));
        assert_eq!(Cents(i64::MAX).div_qty(Qty(1)), Err(MoneyError::Overflow));
        assert_eq!(Cents(0).div_qty(Qty(0)), Err(MoneyError::DivisionByZero));
        // core.test.js "Money engine ...": '0.1 + 0.2 equals exactly 0.3' and 'sum of [0.1, 0.2, 0.3] is exactly 0.6'
        assert_eq!(c("0.1").checked_add(c("0.2")).unwrap(), c("0.3"));
        assert_eq!(Cents::sum([c("0.1"), c("0.2"), c("0.3")]).unwrap(), c("0.6"));
        // bmp_core money.rs test_money_arithmetic
        assert_eq!(c("10.20").checked_add(c("20.30")).unwrap(), c("30.50"));
        assert_eq!(c("50.00").checked_sub(c("15.35")).unwrap(), c("34.65"));
    }

    #[test]
    fn quantity_times_price_and_division() {
        let q = |s: &str| Qty::parse(s).unwrap();
        // core.test.js "Money engine ...": '19.99 * 3 equals 59.97 without drift'
        assert_eq!(c("19.99").mul_qty(q("3")).unwrap(), c("59.97"));
        // core.test.js "saveBOQItem() computes estTotalPrice correctly": 5 * 120 = 600 and 2.5 * 80 = 200
        assert_eq!(c("120").mul_qty(q("5")).unwrap(), c("600"));
        assert_eq!(c("80").mul_qty(q("2.5")).unwrap(), c("200"));
        // bmp_core money.rs test_money_arithmetic: mul(100.00, 1.12) == 112.00 and div(100.00, 3.0) == 33.33
        assert_eq!(c("100").mul_qty(q("1.12")).unwrap(), c("112"));
        assert_eq!(c("100").div_qty(q("3")).unwrap(), c("33.33")); // core.test.js: '100 / 3 equals 33.33'
        assert_eq!(c("100").div_qty(q("0.5")).unwrap(), c("200"));
        // half away from zero: 0.05 * 0.5 = 0.025 -> 0.03; 1.00 / 8 = 0.125 -> 0.13
        assert_eq!(c("0.05").mul_qty(q("0.5")).unwrap(), c("0.03"));
        assert_eq!(c("1").div_qty(q("8")).unwrap(), c("0.13"));
        assert_eq!(c("1").mul_qty(q("0.0001")).unwrap(), Cents(0));
        assert_eq!(c("3200").mul_qty(q("45")).unwrap(), c("144000"));
    }

    #[test]
    fn quantity_precision() {
        assert_eq!(Qty::parse("2.5").unwrap(), Qty(25_000));
        assert_eq!(Qty::parse("0.0001").unwrap(), Qty(1));
        assert_eq!(Qty::parse("1.50000").unwrap(), Qty(15_000), "trailing zeros keep it exact");
        assert_eq!(Qty::parse("1.00001"), Err(MoneyError::TooManyDecimals));
        assert_eq!(Qty::parse("-1"), Err(MoneyError::Negative));
        assert_eq!(Qty::parse(""), Err(MoneyError::Empty));
        assert_eq!(Qty::parse_rounded("1.00005").unwrap(), (Qty(10_001), true));
        assert_eq!(Qty::parse_rounded("1.00004").unwrap(), (Qty(10_000), true));
        assert_eq!(Qty::parse_rounded("1.0000").unwrap(), (Qty(10_000), false));
        assert_eq!((Qty(25_000).format(), Qty(450_000).format(), Qty(1).format(), Qty(0).format()), ("2.5".into(), "45".into(), "0.0001".into(), "0".into()));
        assert!(Qty(1).is_positive() && !Qty(0).is_positive());
    }

    // ---- expressions ----

    #[test]
    fn expressions() {
        // core.test.js "evalMath() parses arithmetic without eval"
        assert_eq!(eval_cents("10 + 5 * 2").unwrap(), c("20"), "operator precedence respected");
        assert_eq!(eval_cents("(10 + 5) * 2").unwrap(), c("30"), "parens group");
        assert_eq!(eval_cents("100 / 4 - 3").unwrap(), c("22"), "division and minus");
        assert_eq!(eval_cents("-5 + 3").unwrap(), Cents(-200), "unary minus");
        assert_eq!(eval_cents("1.5 * 2").unwrap(), c("3"), "decimals");
        assert!(eval_cents("1 +").is_err(), "throws on trailing operator");
        assert!(eval_cents("(1 + 2").is_err(), "throws on unclosed paren");
        assert!(eval_cents("abc").is_err(), "throws on non-numeric");
        // bmp_core money.rs test_math_eval, and core.test.js "Rust WebAssembly Core ...": evalMath
        assert_eq!(eval_cents("100 + 50 * 2").unwrap(), c("200"));
        assert_eq!(eval_cents("(100 + 50) * 2").unwrap(), c("300"));
        assert_eq!(eval_cents("15354 - 155").unwrap(), c("15199"));
        // refusals
        assert_eq!(eval_cents("1/0"), Err(MoneyError::DivisionByZero));
        assert_eq!(eval_cents("1/(2-2)"), Err(MoneyError::DivisionByZero));
        assert_eq!(eval_cents(""), Err(MoneyError::Empty));
        assert_eq!(eval_cents("   "), Err(MoneyError::Empty));
        assert_eq!(eval_cents("2 *"), Err(MoneyError::Invalid));
        assert_eq!(eval_cents("2 3"), Err(MoneyError::Invalid), "no digits joined across a space");
        assert_eq!(eval_cents("2)"), Err(MoneyError::Invalid));
        assert_eq!(eval_cents("2 ** 3"), Err(MoneyError::Invalid));
        assert_eq!(eval_cents("\u{20b1}5"), Err(MoneyError::Invalid));
        assert_eq!(eval_cents("1e3"), Err(MoneyError::Invalid));
        assert_eq!(eval_cents(&"1+".repeat(150)), Err(MoneyError::TooLong));
        assert_eq!(eval_cents(&format!("{}1{}", "(".repeat(40), ")".repeat(40))), Err(MoneyError::Invalid), "nesting is limited");
        assert_eq!(eval_cents("99999999999999999999 * 99999999999999999999"), Err(MoneyError::Overflow));
        // exact until the end: 1/3*3 is 1, and rounding happens once
        assert_eq!(eval_cents("1/3*3").unwrap(), c("1"));
        assert_eq!(eval_cents("1/3").unwrap(), Cents(33));
        assert_eq!(eval_cents("2/3").unwrap(), Cents(67));
        assert_eq!(eval_cents("1.005").unwrap(), Cents(101));
        // bmp_core's evalMath reads a leading point; V3.3's JS needed a digit first.
        assert_eq!(eval_cents(".5 + 1").unwrap(), Cents(150));
        // non-negative fields
        assert_eq!(eval_amount("5 - 10"), Err(MoneyError::Negative));
        assert_eq!(eval_amount("10 - 10").unwrap(), Cents(0));
        assert_eq!(Cents::parse_input("\u{20b1}1,000 + 250.5").unwrap(), c("1250.50"));
        assert_eq!(eval_qty("5/2").unwrap(), Qty(25_000));
        assert_eq!(eval_qty("1/3").unwrap(), Qty(3_333));
        assert_eq!(eval_qty("1-2"), Err(MoneyError::Negative));
    }

    // ---- purchases ----

    #[test]
    fn effective_price_and_clamps() {
        // core.test.js "Other charges are never double-counted ...": effective prices 1100, 550, 560
        assert_eq!(pur("1000", "50", "200", "900", Some(true), &[("150", Some(true))]).effective_price().unwrap(), c("1100"));
        assert_eq!(pur("500", "0", "100", "400", Some(false), &[("50", Some(true))]).effective_price().unwrap(), c("550"));
        assert_eq!(pur("500", "0", "500", "0", Some(false), &[("60", Some(false))]).effective_price().unwrap(), c("560"));
        // a discount above the price never goes below zero before the charges are added
        assert_eq!(pur("100", "300", "0", "0", Some(false), &[("40", Some(true))]).effective_price().unwrap(), c("40"));
        assert_eq!(pur("100", "300", "0", "0", Some(false), &[]).effective_price().unwrap(), Cents(0));
        // a missing amount counts as zero
        assert_eq!(Purchase::default().effective_price().unwrap(), Cents(0));
        assert_eq!(Purchase { actual: Some(Cents(i64::MAX)), charges: vec![Charge { amount: Cents(1), paid: Some(true) }], ..Default::default() }.effective_price(), Err(MoneyError::Overflow));
    }

    #[test]
    fn charges_are_never_double_counted_in_what_was_paid() {
        // core.test.js "Other charges are never double-counted ..."
        // Scenario 1: the full payment rolled the charge in (down 200 + full 900 = 1100).
        let s1 = pur("1000", "50", "200", "900", Some(true), &[("150", Some(true))]);
        assert_eq!(s1.paid().unwrap(), c("1100"), "charges not added twice");
        // Scenario 2: the charge was not in the full payment.
        let s2 = pur("500", "0", "100", "400", Some(false), &[("50", Some(true))]);
        assert_eq!(s2.paid().unwrap(), c("550"), "charges counted once");
        // Scenario 3: an unpaid charge is excluded.
        let s3 = pur("500", "0", "500", "0", Some(false), &[("60", Some(false))]);
        assert_eq!(s3.paid().unwrap(), c("500"), "unpaid charge excluded from the paid total");
        // The same three with the flag unknown: V3.3's own formula gives the same answers.
        for (p, want) in [(pur("1000", "50", "200", "900", None, &[("150", Some(true))]), "1100"), (pur("500", "0", "100", "400", None, &[("50", Some(true))]), "550"), (pur("500", "0", "500", "0", None, &[("60", Some(false))]), "500")] {
            assert_eq!(p.paid().unwrap(), c(want));
            assert!(p.payment().unwrap().inferred);
        }
        // "Dashboard totalExpense equals exact cash paid ...": down 200 + full 900, a 100 freight charge, price 1000
        let dash = pur("1000", "0", "200", "900", Some(true), &[("100", Some(true))]);
        let t = totals(&[], &[PurchaseLine { id: "p".into(), name: "Lumber".into(), money: dash }], &[c("10000")]).unwrap();
        assert_eq!((t.paid, t.cash), (c("1100"), c("8900")), "expense is exactly 1100 (not 1200); balance 8900");
        // "Closeout modal totalExpense ...": 15,199 material + 155 delivery paid as one 15,354 payment
        let closeout = pur("15199", "0", "0", "15354", None, &[("155", Some(true))]);
        let t = totals(&[], &[PurchaseLine { id: "p".into(), name: "Sail Shade".into(), money: closeout }], &[c("50000")]).unwrap();
        assert_eq!((t.paid, t.cash), (c("15354"), c("34646")), "15,354, not 15,509; surplus 34,646");
    }

    #[test]
    fn the_breakdown_splits_a_full_payment_that_held_the_charges() {
        // core.test.js "getPurchasePaymentBreakdown and renderProcurement do not double-count charges in Full Pay" (Station 1)
        let pay = pur("21000", "1000", "0", "20202", Some(true), &[("202", Some(true))]).payment().unwrap();
        assert_eq!((pay.down, pay.full_excl_charges, pay.paid_charges, pay.total), (Cents(0), c("20000"), c("202"), c("20202")));
        assert_eq!(pay.full_excl_charges.checked_add(pay.paid_charges).unwrap(), pay.total, "full + charges is exactly the total");
        // The same with an unknown flag: V3.3's formula infers it, and says so.
        let legacy = pur("21000", "1000", "0", "20202", None, &[("202", Some(true))]).payment().unwrap();
        assert_eq!((legacy.total, legacy.full_excl_charges, legacy.charges_in_full, legacy.inferred), (c("20202"), c("20000"), true, true));
    }

    #[test]
    fn an_unknown_flag_is_ambiguous_only_when_the_two_readings_differ() {
        let unknown = pur("21000", "1000", "0", "20202", None, &[("202", Some(true))]);
        assert!(unknown.full_payment_is_ambiguous());
        assert!(!pur("21000", "1000", "0", "20202", Some(true), &[("202", Some(true))]).full_payment_is_ambiguous(), "stated");
        assert!(!pur("500", "0", "500", "0", None, &[("60", Some(true))]).full_payment_is_ambiguous(), "no full payment to contain it");
        assert!(!pur("500", "0", "100", "400", None, &[("60", Some(false))]).full_payment_is_ambiguous(), "no paid charge");
        // The two readings really differ: 20202 or 20404.
        let mut inside = unknown.clone();
        inside.full_includes_charges = Some(false);
        assert_eq!(inside.paid().unwrap(), c("20404"));
        // An unknown paid flag on a charge counts as paid (V3.3: only `paid === false` is unpaid).
        assert!(Charge { amount: Cents(1), paid: None }.is_paid());
        assert!(!Charge { amount: Cents(1), paid: Some(false) }.is_paid());
    }

    #[test]
    fn a_stage_pays_nothing() {
        // Delivered is not paid: the stage is not an input to the money at all.
        let delivered = pur("1000", "0", "0", "0", Some(false), &[]);
        assert_eq!(delivered.paid().unwrap(), Cents(0));
        assert_eq!(Stage::parse("delivered"), Some(Stage::Delivered));
        assert_eq!(Stage::parse("approved"), None);
        assert_eq!(Stage::ALL.map(Stage::as_str), ["quote", "deposit", "delivered", "paid"]);
    }

    #[test]
    fn stage_gate_follows_the_recorded_payments() {
        // core.test.js "stageGate allows 100% upfront down payment to advance to Paid"
        let eff = c("5000");
        assert_eq!(stage_gate(Stage::Deposit, eff, c("5000"), Cents(0)), None, "passes deposit gate");
        assert_eq!(stage_gate(Stage::Paid, eff, c("5000"), Cents(0)), None, "passes paid gate because total paid >= effective price");
        assert!(stage_gate(Stage::Paid, eff, c("2000"), Cents(0)).is_some(), "blocks paid gate when remaining payment unpaid");
        assert_eq!(stage_gate(Stage::Paid, eff, c("2000"), c("3000")), None, "passes when the full payment completes the liability");
        assert!(stage_gate(Stage::Deposit, eff, Cents(0), Cents(0)).is_some());
        assert!(stage_gate(Stage::Paid, eff, Cents(0), Cents(0)).is_some());
        assert_eq!(stage_gate(Stage::Paid, Cents(0), Cents(0), Cents(0)), None, "a free purchase needs no payment");
        assert_eq!(stage_gate(Stage::Quote, eff, Cents(0), Cents(0)), None);
        assert_eq!(stage_gate(Stage::Delivered, eff, Cents(0), Cents(0)), None, "delivered needs no payment either");
    }

    // ---- totals ----

    fn boq(id: &str, qty: &str, unit: &str, total: Option<&str>) -> BoqLine {
        BoqLine { id: id.into(), name: id.into(), quantity: Some(Qty::parse(qty).unwrap()), est_unit: Some(c(unit)), est_total: total.map(c) }
    }

    fn line(id: &str, money: Purchase) -> PurchaseLine {
        PurchaseLine { id: id.into(), name: id.into(), money }
    }

    #[test]
    fn the_bmp_demo_project_totals() {
        // BMP-1193-03 / 07:6, rebuilt from the code-built seed in app.js (loadSampleProject).
        let boq = [boq("1", "45", "3200", Some("144000")), boq("2", "1", "85000", Some("85000")), boq("3", "60", "450", Some("27000")), boq("4", "32", "350", Some("11200"))];
        let purchases = [
            line("1", pur("140000", "0", "70000", "0", None, &[])),
            line("2", pur("26000", "1000", "0", "26000", None, &[])),
            line("3", pur("82000", "0", "0", "0", None, &[])),
        ];
        let t = totals(&boq, &purchases, &[c("300000")]).unwrap();
        assert_eq!(
            (t.budget, t.committed, t.paid, t.income, t.pending, t.cash),
            (c("267200"), c("247000"), c("96000"), c("300000"), c("151000"), c("204000"))
        );
        // V3.3's dashboard: under budget 20,200, 92.4% used, committed balance (income − committed) 53,000.
        assert_eq!((t.variance, t.used_permille, t.committed_balance), (c("20200"), Some(924), c("53000")));
        assert_eq!(totals(&[], &purchases, &[]).unwrap().used_permille, None, "no budget: no share");
        // Corrected view: the second purchase is overpaid by 1,000, which V3.3's pending nets against the others.
        assert_eq!((t.pending_by_purchase, t.overpaid), (c("152000"), c("1000")));
        let sanity = verify("p", Some(ProjectStatus::Active), None, &boq, &purchases, &[c("300000")]).unwrap();
        assert!(sanity.ok && sanity.has_warnings);
        assert_eq!(sanity.discrepancies.len(), 1);
        assert_eq!((sanity.discrepancies[0].kind, sanity.discrepancies[0].record_id.as_str()), (DiscrepancyKind::PoOverpaid, "2"));
    }

    #[test]
    fn a_running_balance_is_income_minus_what_was_paid() {
        // core.test.js "dashboard shows running balance = income - expenses": 100000 - (30000 + 15000) = 55000
        let t = totals(&[], &[line("a", pur("30000", "0", "0", "30000", None, &[])), line("b", pur("15000", "0", "0", "15000", None, &[]))], &[c("100000")]).unwrap();
        assert_eq!((t.income, t.paid, t.cash), (c("100000"), c("45000"), c("55000")));
    }

    #[test]
    fn totals_stay_exact_over_many_additions() {
        // core.test.js "100-step float drift stress test ...": 0.10 + 0.20 + 0.70 a hundred times is exactly 100.00
        let mut sum = Cents::ZERO;
        for _ in 0..100 {
            for s in ["0.10", "0.20", "0.70"] {
                sum = sum.checked_add(c(s)).unwrap();
            }
        }
        assert_eq!(sum, c("100.00"));
        assert_eq!(sum.0, 10_000);
    }

    #[test]
    fn money_comparisons_clamps_and_signs() {
        // core.test.js "Money extended methods (clamp, equals, min, max, comparisons) ..."
        assert_eq!(c("10.50"), c("10.5"));
        assert_ne!(c("10.50"), c("10.51"));
        assert_eq!(Cents(150_00).0.clamp(0, 100_00), 100_00);
        assert_eq!(Cents(-50_00).at_least_zero(), Cents(0));
        assert_eq!(c("45.55").at_least_zero(), c("45.55"));
        assert_eq!(c("10.25").min(c("20.75")), c("10.25"));
        assert_eq!(c("10.25").max(c("20.75")), c("20.75"));
        assert!(c("50.01") > c("50.00") && c("50.00") >= c("50.00") && c("49.99") < c("50.00") && c("50.00") <= c("50.00"));
        assert_eq!(Cents(-4_275).0.abs(), 4_275);
    }

    // ---- sanity checks ----

    #[test]
    fn station_one_reconciles() {
        // bmp_core sanity.rs test_station1_reconciliation_in_rust
        let purchases = [line("pur_1", pur("21000", "1000", "0", "20202", None, &[("202", Some(true))])), line("pur_2", pur("3495", "0", "0", "3495", None, &[]))];
        let income = [c("425000")];
        let sanity = verify("proj_station1", Some(ProjectStatus::Audited), Some(c("401303")), &[], &purchases, &income).unwrap();
        assert!(sanity.ok && sanity.discrepancies.is_empty(), "no discrepancies found");
        let t = totals(&[], &purchases, &income).unwrap();
        assert_eq!((t.income, t.paid, t.cash), (c("425000"), c("23697"), c("401303")));
    }

    #[test]
    fn the_five_invariants() {
        // core.test.js "FinancialSanityEngine verifies 5 mathematical invariants on project"
        let boq_ok = [boq("boq_cement_inv", "10", "250", Some("2500"))];
        let sound = [line("pur_cement_inv", pur("2500", "100", "1000", "1400", None, &[]))];
        let income = [c("10000")];
        let ok = verify("p", Some(ProjectStatus::Active), None, &boq_ok, &sound, &income).unwrap();
        assert!(ok.ok, "project passes all invariants when numbers are sound");
        assert!(ok.discrepancies.is_empty());
        let t = totals(&boq_ok, &sound, &income).unwrap();
        assert_eq!((t.income, t.paid, t.cash), (c("10000"), c("2400"), c("7600")), "cash conservation: 10000 - 2400 = 7600");
        // 2. a tampered BOQ total
        let tampered = [boq("boq_cement_inv", "10", "250", Some("9999"))];
        let bad = verify("p", Some(ProjectStatus::Active), None, &tampered, &sound, &income).unwrap();
        assert!(!bad.ok && bad.discrepancies.iter().any(|d| d.kind == DiscrepancyKind::BoqCalcMismatch));
        assert_eq!(bad.discrepancies[0].severity, Severity::Error);
        // V3.3's JS names the item in the message (`itemName`); the record id stays in `record_id`.
        let named = [BoqLine { name: "Portland cement".into(), ..tampered[0].clone() }];
        let d = &verify("p", Some(ProjectStatus::Active), None, &named, &sound, &income).unwrap().discrepancies[0];
        assert!(d.message.starts_with("BOQ \"Portland cement\"") && d.record_id == "boq_cement_inv", "{}", d.message);
        // 3. an overpayment: effective price 2400, paid 6000
        let over = [line("pur_cement_inv", pur("2500", "100", "1000", "5000", None, &[]))];
        let warned = verify("p", Some(ProjectStatus::Active), None, &boq_ok, &over, &income).unwrap();
        assert!(warned.ok && warned.has_warnings && warned.discrepancies.iter().any(|d| d.kind == DiscrepancyKind::PoOverpaid));
        // "Rust WebAssembly Core module parity ..." sanity case: 10000 income, one 6000 purchase paid in full
        let wasm = verify("p_test", Some(ProjectStatus::Active), None, &[], &[line("pu1", pur("6000", "0", "0", "6000", None, &[]))], &[c("10000")]).unwrap();
        assert!(wasm.ok && wasm.discrepancies.is_empty());
        // "Closeout modal ...": sound parity, no ledger mismatch
        let closeout = verify("p", Some(ProjectStatus::Completed), None, &[], &[line("p", pur("15199", "0", "0", "15354", None, &[("155", Some(true))]))], &[c("50000")]).unwrap();
        assert!(closeout.ok && !closeout.discrepancies.iter().any(|d| d.kind == DiscrepancyKind::LedgerChildMismatch));
    }

    #[test]
    fn a_closeout_that_does_not_balance_is_a_warning() {
        let purchases = [line("p", pur("1000", "0", "0", "1000", Some(false), &[]))];
        let income = [c("5000")];
        // returned 3000 + paid 1000 = 4000, not 5000
        let off = verify("proj", Some(ProjectStatus::Completed), Some(c("3000")), &[], &purchases, &income).unwrap();
        assert_eq!(off.discrepancies.len(), 1);
        assert_eq!((off.discrepancies[0].kind, off.discrepancies[0].severity, off.discrepancies[0].record_id.as_str()), (DiscrepancyKind::CloseoutUnbalanced, Severity::Warning, "proj"));
        assert!(verify("proj", Some(ProjectStatus::Audited), Some(c("4000")), &[], &purchases, &income).unwrap().discrepancies.is_empty());
        // no returned amount recorded: the leftover cash is taken as returned, so it balances
        assert!(verify("proj", Some(ProjectStatus::Completed), None, &[], &purchases, &income).unwrap().discrepancies.is_empty());
        // an active project is not checked
        assert!(verify("proj", Some(ProjectStatus::Active), Some(c("3000")), &[], &purchases, &income).unwrap().discrepancies.is_empty());
        assert_eq!(ProjectStatus::parse("audited"), Some(ProjectStatus::Audited));
        assert_eq!(ProjectStatus::parse("closed"), None);
    }

    #[test]
    fn a_full_payment_smaller_than_the_charges_it_claims_to_hold_is_a_ledger_mismatch() {
        let p = [line("p", pur("1000", "0", "0", "100", Some(true), &[("150", Some(true))]))];
        let s = verify("proj", None, None, &[], &p, &[]).unwrap();
        assert!(!s.ok);
        assert_eq!(s.discrepancies.iter().filter(|d| d.kind == DiscrepancyKind::LedgerChildMismatch).count(), 1);
    }

    #[test]
    fn unknown_boq_values_are_not_compared() {
        let mut b = boq("b", "10", "250", Some("9999"));
        b.quantity = None;
        assert!(verify("p", None, None, &[b], &[], &[]).unwrap().discrepancies.is_empty());
    }

    #[test]
    fn results_serialize_as_plain_integers() {
        let t = totals(&[], &[], &[Cents(5)]).unwrap();
        let v = serde_json::to_value(t).unwrap();
        assert_eq!(v["income"], 5);
        assert_eq!(serde_json::to_value(DiscrepancyKind::PoOverpaid).unwrap(), "PO_OVERPAID");
        assert_eq!(serde_json::to_value(Stage::Deposit).unwrap(), "deposit");
    }

    #[test]
    fn a_save_advances_the_stage_but_never_back() {
        let c = Cents;
        assert_eq!(auto_stage(Stage::Quote, c(100), &[]), Stage::Deposit, "a down payment on a quote");
        assert_eq!(auto_stage(Stage::Quote, c(0), &[]), Stage::Quote);
        assert_eq!(auto_stage(Stage::Quote, c(0), &[true, true]), Stage::Delivered, "every batch received");
        assert_eq!(auto_stage(Stage::Deposit, c(100), &[true]), Stage::Delivered);
        assert_eq!(auto_stage(Stage::Quote, c(100), &[true, false]), Stage::Deposit, "one batch still out");
        assert_eq!(auto_stage(Stage::Paid, c(0), &[true]), Stage::Paid, "never backwards");
        assert_eq!(auto_stage(Stage::Delivered, c(0), &[false]), Stage::Delivered);
        assert!(Stage::Quote.rank() < Stage::Deposit.rank() && Stage::Delivered.rank() < Stage::Paid.rank());
    }

    #[test]
    fn duplicates_are_the_two_bmp_rules_with_exact_centavos() {
        let d = |day: u32| NaiveDate::from_ymd_opt(2026, 3, day);
        let key = |item: &str, supplier: &str, day: Option<u32>, net: i64| DupKey { item: item.into(), supplier: supplier.into(), delivery_date: day.and_then(d), net: Cents(net) };
        let old = key("Cement", "Acme", Some(10), 1000);
        assert_eq!(duplicate_rule(&key("Sand", " ACME ", Some(10), 1000), &old), Some(DupRule::SameDay), "same day wins and ignores the item, case and spaces");
        assert_eq!(duplicate_rule(&key(" cement", "acme", Some(10), 1000), &old), Some(DupRule::SameDay), "same day wins when both match");
        assert_eq!(duplicate_rule(&key("cement ", "Acme", Some(13), 1000), &old), Some(DupRule::Near), "3 days apart");
        assert_eq!(duplicate_rule(&key("Cement", "Acme", Some(7), 1000), &old), Some(DupRule::Near));
        assert_eq!(duplicate_rule(&key("Cement", "Acme", Some(14), 1000), &old), None, "4 days apart");
        assert_eq!(duplicate_rule(&key("Sand", "Acme", Some(12), 1000), &old), None, "near needs the same item");
        assert_eq!(duplicate_rule(&key("Cement", "Acme", Some(10), 1001), &old), None, "one centavo apart");
        assert_eq!(duplicate_rule(&key("Cement", "Other", Some(10), 1000), &old), None);
        assert_eq!(duplicate_rule(&key("Cement", "Acme", None, 1000), &old), None, "a missing date matches neither");
    }

    #[test]
    fn an_income_duplicate_needs_the_same_centavos_date_and_source() {
        let key = |d: Option<u32>, c: i64, s: &str| IncomeKey { date: d.and_then(|d| NaiveDate::from_ymd_opt(2026, 3, d)), amount: Cents(c), source: s.into() };
        let base = key(Some(1), 150_000, "Acme");
        assert!(income_duplicate(&base, &key(Some(1), 150_000, "  ACME ")), "case and spaces");
        assert!(income_duplicate(&key(Some(1), 5, ""), &key(Some(1), 5, "  ")), "two blank sources match");
        assert!(!income_duplicate(&base, &key(Some(1), 150_001, "Acme")), "one centavo apart");
        assert!(!income_duplicate(&base, &key(Some(2), 150_000, "Acme")), "another day");
        assert!(!income_duplicate(&base, &key(Some(1), 150_000, "Other")));
        assert!(!income_duplicate(&key(None, 150_000, "Acme"), &key(None, 150_000, "Acme")), "a missing date never matches");
        assert!(!income_duplicate(&base, &key(None, 150_000, "Acme")));
    }
}
