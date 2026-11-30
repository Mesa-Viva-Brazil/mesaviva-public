//! Type D 4.3: Simples Nacional DAS and channel-fee ESTIMATES for the owner's planning
//! (worker/src/impostos.rs renders them). Not tax advice: every screen says "confirme com seu
//! contador". Pure integer maths in cents and basis points (1 bp = 0,01%), so the worker
//! (wasm) and these native tests give the same numbers.
//!
//! Simples Nacional, Anexo I (comércio), LC 123/2006 as amended by LC 155/2016, in force since
//! 2018-01-01 and unchanged for 2026. Official text (Anexo I table):
//!   https://www.planalto.gov.br/ccivil_03/leis/lcp/lcp155.htm
//! Effective-rate formula and the start-of-activity rule: LC 123/2006 art. 18 §1, §1-A, §2
//!   https://www.planalto.gov.br/ccivil_03/leis/lcp/lcp123.htm
//! The same table is seeded in migrations/0012_taxes.sql (`tax_rules`, versioned by date), which
//! the worker reads first; `ANEXO_I_LC155` is the fallback and the reference for the tests.

/// One bracket ("faixa") of a Simples annex: RBT12 up to `upto_cents` (inclusive).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bracket {
    pub faixa: u8,
    pub upto_cents: i64,
    /// Nominal rate in basis points: 10,70% = 1070.
    pub nominal_bp: i64,
    /// "Parcela a deduzir", in cents.
    pub deduction_cents: i64,
}

/// Simples Nacional ceiling (EPP): above it the company leaves the Simples.
pub const SIMPLES_LIMIT_CENTS: i64 = 480_000_000;
/// ICMS/ISS sublimit (LC 123 art. 13-A): above it ICMS is paid outside the DAS.
pub const ICMS_SUBLIMIT_CENTS: i64 = 360_000_000;

/// Anexo I (Comércio), LC 155/2016, 2018 onwards.
pub const ANEXO_I_LC155: [Bracket; 6] = [
    Bracket { faixa: 1, upto_cents: 18_000_000, nominal_bp: 400, deduction_cents: 0 },
    Bracket { faixa: 2, upto_cents: 36_000_000, nominal_bp: 730, deduction_cents: 594_000 },
    Bracket { faixa: 3, upto_cents: 72_000_000, nominal_bp: 950, deduction_cents: 1_386_000 },
    Bracket { faixa: 4, upto_cents: 180_000_000, nominal_bp: 1070, deduction_cents: 2_250_000 },
    Bracket { faixa: 5, upto_cents: 360_000_000, nominal_bp: 1430, deduction_cents: 8_730_000 },
    Bracket { faixa: 6, upto_cents: 480_000_000, nominal_bp: 1900, deduction_cents: 37_800_000 },
];

/// The bracket of an RBT12 (> 0). None above the last bracket (outside the Simples).
pub fn bracket_for(table: &[Bracket], rbt12_cents: i64) -> Option<Bracket> {
    table.iter().copied().find(|b| rbt12_cents <= b.upto_cents)
}

/// Effective rate as a fraction: (RBT12 × nominal − deduction) ÷ RBT12 (art. 18 §1-A).
pub fn effective_rate(b: &Bracket, rbt12_cents: i64) -> f64 {
    if rbt12_cents <= 0 {
        return b.nominal_bp as f64 / 10_000.0;
    }
    (rbt12_cents as f64 * b.nominal_bp as f64 / 10_000.0 - b.deduction_cents as f64) / rbt12_cents as f64
}

/// The month's DAS in cents: gross × effective rate, rounded half away from zero, computed exactly
/// in integers (gross × (RBT12 × nominal − deduction × 10 000) ÷ (RBT12 × 10 000)).
pub fn das_cents(b: &Bracket, rbt12_cents: i64, gross_cents: i64) -> i64 {
    if rbt12_cents <= 0 || gross_cents <= 0 {
        return 0;
    }
    let num = gross_cents as i128 * (rbt12_cents as i128 * b.nominal_bp as i128 - b.deduction_cents as i128 * 10_000);
    let den = rbt12_cents as i128 * 10_000;
    div_round(num, den) as i64
}

/// round(a × bp ÷ 10 000), half away from zero.
pub fn pct_of(cents: i64, bp: i64) -> i64 {
    div_round(cents as i128 * bp as i128, 10_000) as i64
}

fn div_round(n: i128, d: i128) -> i128 {
    if d == 0 {
        return 0;
    }
    let (n, d) = if d < 0 { (-n, -d) } else { (n, d) };
    if n >= 0 { (2 * n + d) / (2 * d) } else { -((-2 * n + d) / (2 * d)) }
}

/// How the RBT12 was obtained (shown to the owner in plain words).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rbt12Basis {
    /// Typed by the owner (from the accountant or the PGDAS-D).
    Override,
    /// Sum of the 12 months before the month, from the ledger.
    Full,
    /// Fewer than 12 months: the average of the `n` previous months × 12 (art. 18 §2).
    Proportional { months: usize },
    /// First month with sales: this month's revenue × 12.
    FirstMonth,
    /// Nothing to compute from.
    None,
}

/// RBT12 from the previous months' gross revenue, oldest first, counted from the first month with
/// sales (so `prior.len()` is the number of months of activity before this one, capped at 12).
/// Fewer than 12 months: the start-of-activity rule (LC 123 art. 18 §2, proportional): average of
/// the previous months × 12, or, in the first month, this month's revenue × 12.
pub fn rbt12(prior: &[i64], this_month_cents: i64, over: Option<i64>) -> (i64, Rbt12Basis) {
    if let Some(v) = over.filter(|v| *v > 0) {
        return (v, Rbt12Basis::Override);
    }
    let p = &prior[prior.len().saturating_sub(12)..];
    if p.len() >= 12 {
        return (p.iter().sum(), Rbt12Basis::Full);
    }
    if !p.is_empty() {
        let sum: i64 = p.iter().sum();
        return (div_round(sum as i128 * 12, p.len() as i128) as i64, Rbt12Basis::Proportional { months: p.len() });
    }
    if this_month_cents > 0 {
        return (this_month_cents * 12, Rbt12Basis::FirstMonth);
    }
    (0, Rbt12Basis::None)
}

/// Fee and pass-through settings (all rates in basis points).
#[derive(Clone, Debug, Default)]
pub struct Fees {
    /// Taxa de serviço charged on dine-in (salão) bills: 1000 = 10%.
    pub service_bp: i64,
    /// Share of the service charge the house keeps to cover payroll charges (Lei 13.419/2017).
    pub service_retain_bp: i64,
    pub credit_bp: i64,
    pub debit_bp: i64,
    pub pix_bp: i64,
    /// Payment mix of what goes through the till (salão + balcão + service charge); cash = rest.
    pub mix_credit_bp: i64,
    pub mix_debit_bp: i64,
    pub mix_pix_bp: i64,
    pub ifood_commission_bp: i64,
    pub ifood_payment_bp: i64,
    pub ifood_monthly_cents: i64,
    pub other_monthly_cents: i64,
}

/// A month's gross revenue by channel (the ledger's r_day), in cents.
#[derive(Clone, Copy, Debug, Default)]
pub struct Channels {
    pub salao: i64,
    pub balcao: i64,
    pub ifood: i64,
}

impl Channels {
    pub fn gross(&self) -> i64 {
        self.salao + self.balcao + self.ifood
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FeeBreakdown {
    /// Service charge collected on salão bills (pass-through: not revenue, not in the DAS base).
    pub service_collected: i64,
    pub service_staff: i64,
    pub service_retained: i64,
    /// What the card machine sees: salão + balcão + service charge.
    pub till_base: i64,
    pub credit: i64,
    pub debit: i64,
    pub pix: i64,
    pub ifood_commission: i64,
    pub ifood_payment: i64,
    pub ifood_monthly: i64,
    pub other_monthly: i64,
}

impl FeeBreakdown {
    pub fn cards(&self) -> i64 {
        self.credit + self.debit + self.pix
    }
    pub fn ifood(&self) -> i64 {
        self.ifood_commission + self.ifood_payment + self.ifood_monthly
    }
    pub fn total(&self) -> i64 {
        self.cards() + self.ifood() + self.other_monthly
    }
}

/// Fees of a month. Each component is rounded to the cent on its own (that is what the page shows).
pub fn fees(c: &Channels, f: &Fees) -> FeeBreakdown {
    let service_collected = pct_of(c.salao, f.service_bp);
    let service_retained = pct_of(service_collected, f.service_retain_bp);
    let till_base = c.salao + c.balcao + service_collected;
    let ifood_monthly = if c.ifood > 0 { f.ifood_monthly_cents } else { 0 };
    FeeBreakdown {
        service_collected,
        service_staff: service_collected - service_retained,
        service_retained,
        till_base,
        credit: pct_of(pct_of(till_base, f.mix_credit_bp), f.credit_bp),
        debit: pct_of(pct_of(till_base, f.mix_debit_bp), f.debit_bp),
        pix: pct_of(pct_of(till_base, f.mix_pix_bp), f.pix_bp),
        ifood_commission: pct_of(c.ifood, f.ifood_commission_bp),
        ifood_payment: pct_of(c.ifood, f.ifood_payment_bp),
        ifood_monthly,
        other_monthly: f.other_monthly_cents,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const T: &[Bracket] = &ANEXO_I_LC155;
    const MIL: i64 = 100_000; // R$ 1.000 in cents

    fn b(r: i64) -> Bracket {
        bracket_for(T, r).unwrap()
    }

    #[test]
    fn brackets_at_each_boundary() {
        // "Até 180.000,00" is inclusive; one cent more is the next faixa.
        for (upto, faixa) in [(180, 1), (360, 2), (720, 3), (1_800, 4), (3_600, 5), (4_800, 6)] {
            assert_eq!(b(upto * MIL).faixa, faixa, "R$ {upto} mil");
            if faixa < 6 {
                assert_eq!(b(upto * MIL + 1).faixa, faixa + 1, "R$ {upto} mil + 1 centavo");
            }
        }
        assert_eq!(b(1).faixa, 1);
        assert!(bracket_for(T, 4_800 * MIL + 1).is_none(), "above R$ 4,8 mi: outside the Simples");
    }

    #[test]
    fn effective_rate_hand_computed() {
        // (RBT12 × nominal − deduction) ÷ RBT12, worked by hand:
        let cases: [(i64, f64); 12] = [
            (100 * MIL, 0.04),                                  // 1ª: 4%, no deduction
            (180 * MIL, 0.04),                                  // 7 200 / 180 000
            (180 * MIL + 1, (18_000_001.0 * 0.073 - 594_000.0) / 18_000_001.0), // 2ª bottom (cents): 4%
            (360 * MIL, (26_280.0 - 5_940.0) / 360_000.0),     // 2ª top: 5,65%
            (360 * MIL + 1, (36_000_001.0 * 0.095 - 1_386_000.0) / 36_000_001.0), // 3ª bottom: 5,65%
            (720 * MIL, (68_400.0 - 13_860.0) / 720_000.0),    // 3ª top: 7,575%
            (720 * MIL + 1, (72_000_001.0 * 0.107 - 2_250_000.0) / 72_000_001.0), // 4ª bottom: 7,575%
            (1_200 * MIL, (128_400.0 - 22_500.0) / 1_200_000.0), // design example: 8,825%
            (1_800 * MIL, (192_600.0 - 22_500.0) / 1_800_000.0), // 4ª top: 9,45%
            (3_600 * MIL, (514_800.0 - 87_300.0) / 3_600_000.0), // 5ª top: 11,875%
            (3_600 * MIL + 1, (360_000_001.0 * 0.19 - 37_800_000.0) / 360_000_001.0), // 6ª bottom: 8,5% (ICMS leaves the DAS)
            (4_800 * MIL, (912_000.0 - 378_000.0) / 4_800_000.0), // 6ª top: 11,125%
        ];
        for (r, want) in cases {
            let got = effective_rate(&b(r), r);
            assert!((got - want).abs() < 1e-9, "RBT12 {r}: {got} vs {want}");
        }
        assert!((effective_rate(&b(180 * MIL), 180 * MIL) - 0.04).abs() < 1e-12);
        assert!((effective_rate(&b(360 * MIL), 360 * MIL) - 0.0565).abs() < 1e-12);
        assert!((effective_rate(&b(720 * MIL), 720 * MIL) - 0.07575).abs() < 1e-12);
        assert!((effective_rate(&b(1_800 * MIL), 1_800 * MIL) - 0.0945).abs() < 1e-12);
        assert!((effective_rate(&b(3_600 * MIL), 3_600 * MIL) - 0.11875).abs() < 1e-12);
        assert!((effective_rate(&b(4_800 * MIL), 4_800 * MIL) - 0.11125).abs() < 1e-12);
        // the rate is continuous at the first four boundaries (the deductions are built for that)
        for upto in [180, 360, 720, 1_800] {
            let (lo, hi) = (upto * MIL, upto * MIL + 1);
            assert!((effective_rate(&b(lo), lo) - effective_rate(&b(hi), hi)).abs() < 1e-8, "R$ {upto} mil");
        }
    }

    #[test]
    fn das_hand_computed() {
        // RBT12 R$ 1,2 mi, month R$ 98.400: 98 400 × 8,825% = R$ 8.683,80
        assert_eq!(das_cents(&b(1_200 * MIL), 1_200 * MIL, 9_840_000), 868_380);
        // RBT12 R$ 180 mil, month R$ 15.000: 4% = R$ 600,00
        assert_eq!(das_cents(&b(180 * MIL), 180 * MIL, 1_500_000), 60_000);
        // RBT12 R$ 360 mil, month R$ 30.000: 5,65% = R$ 1.695,00
        assert_eq!(das_cents(&b(360 * MIL), 360 * MIL, 3_000_000), 169_500);
        // RBT12 R$ 720 mil, month R$ 60.000: 7,575% = R$ 4.545,00
        assert_eq!(das_cents(&b(720 * MIL), 720 * MIL, 6_000_000), 454_500);
        // RBT12 R$ 1,8 mi, month R$ 150.000: 9,45% = R$ 14.175,00
        assert_eq!(das_cents(&b(1_800 * MIL), 1_800 * MIL, 15_000_000), 1_417_500);
        // RBT12 R$ 3,6 mi, month R$ 300.000: 11,875% = R$ 35.625,00
        assert_eq!(das_cents(&b(3_600 * MIL), 3_600 * MIL, 30_000_000), 3_562_500);
        // RBT12 R$ 4,8 mi, month R$ 400.000: 11,125% = R$ 44.500,00
        assert_eq!(das_cents(&b(4_800 * MIL), 4_800 * MIL, 40_000_000), 4_450_000);
        // rounding: RBT12 R$ 500 mil (3ª, (47 500 − 13 860) ÷ 500 000 = 6,728%), month R$ 12.345,67 → R$ 830,62
        assert_eq!(das_cents(&b(500 * MIL), 500 * MIL, 1_234_567), 83_062);
        assert_eq!(das_cents(&b(500 * MIL), 0, 1_234_567), 0);
    }

    #[test]
    fn rbt12_rules() {
        let m = |v: i64| v * MIL;
        assert_eq!(rbt12(&[m(100); 12], m(100), None), (m(1_200), Rbt12Basis::Full));
        // more than 12 months: only the last 12
        let mut long = vec![m(999)];
        long.extend([m(50); 12]);
        assert_eq!(rbt12(&long, 0, None), (m(600), Rbt12Basis::Full));
        // 3 months of activity: average × 12
        assert_eq!(rbt12(&[m(80), m(90), m(100)], m(110), None), (m(1_080), Rbt12Basis::Proportional { months: 3 }));
        // first month: this month × 12
        assert_eq!(rbt12(&[], m(70), None), (m(840), Rbt12Basis::FirstMonth));
        assert_eq!(rbt12(&[], 0, None), (0, Rbt12Basis::None));
        // the owner's figure wins
        assert_eq!(rbt12(&[m(80)], m(90), Some(m(1_234))), (m(1_234), Rbt12Basis::Override));
        assert_eq!(rbt12(&[m(80)], m(90), Some(0)).1, Rbt12Basis::Proportional { months: 1 });
    }

    #[test]
    fn fees_hand_computed() {
        let c = Channels { salao: 8_000_000, balcao: 500_000, ifood: 1_500_000 }; // R$ 80k + 5k + 15k
        let f = Fees {
            service_bp: 1000, service_retain_bp: 2000,
            credit_bp: 349, debit_bp: 139, pix_bp: 49,
            mix_credit_bp: 4500, mix_debit_bp: 3000, mix_pix_bp: 2000,
            ifood_commission_bp: 1200, ifood_payment_bp: 320, ifood_monthly_cents: 13_000, other_monthly_cents: 9_000,
        };
        let r = fees(&c, &f);
        assert_eq!(r.service_collected, 800_000); // 10% of R$ 80k
        assert_eq!((r.service_retained, r.service_staff), (160_000, 640_000)); // 20% kept for payroll charges
        assert_eq!(r.till_base, 9_300_000); // 80k + 5k + 8k
        assert_eq!(r.credit, 146_057); // 93 000 × 45% = 41 850 × 3,49% = 1 460,565 → 1 460,57
        assert_eq!(r.debit, 38_781); // 27 900 × 1,39% = 387,81
        assert_eq!(r.pix, 9_114); // 18 600 × 0,49% = 91,14
        assert_eq!(r.ifood_commission, 180_000); // 12% of 15k
        assert_eq!(r.ifood_payment, 48_000); // 3,2%
        assert_eq!(r.ifood(), 180_000 + 48_000 + 13_000);
        assert_eq!(r.total(), 146_057 + 38_781 + 9_114 + 241_000 + 9_000);
        // no iFood sales: no monthly plan fee either
        assert_eq!(fees(&Channels { ifood: 0, ..c }, &f).ifood(), 0);
        assert_eq!(pct_of(-150, 5000), -75);
    }
}
