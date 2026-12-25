// The production stages, written as Rust (milestone 0).
//
// In Power Query this would be a long "if ... then 1 else if ..." column that numbers
// the stages. In Rust the stages are a type of their own (an enum),
// so the compiler refuses any stage name that does not exist.

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Stage {
    NotStarted,
    Cut,
    Built,
    GlassIn,
    Wrapped,
    Checked,
    Stored,
    Picked,
    OnSite,
    Fitted,
}

impl Stage {
    /// All stages in production order.
    pub const ALL: [Stage; 10] = [
        Stage::NotStarted,
        Stage::Cut,
        Stage::Built,
        Stage::GlassIn,
        Stage::Wrapped,
        Stage::Checked,
        Stage::Stored,
        Stage::Picked,
        Stage::OnSite,
        Stage::Fitted,
    ];

    /// The stage's place in the order (Not Started = 0).
    pub fn order(self) -> u8 {
        self as u8
    }

    /// The label shown on the report.
    pub fn label(self) -> &'static str {
        match self {
            Stage::NotStarted => "Not Started",
            Stage::Cut => "Cut",
            Stage::Built => "Built",
            Stage::GlassIn => "Glass in",
            Stage::Wrapped => "Wrapped",
            Stage::Checked => "Checked",
            Stage::Stored => "Stored",
            Stage::Picked => "Picked",
            Stage::OnSite => "On site",
            Stage::Fitted => "Fitted",
        }
    }

    /// The stage with a given order number, if there is one.
    pub fn from_order(n: u8) -> Option<Stage> {
        Stage::ALL.get(n as usize).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fitted_is_the_last_stage() {
        assert_eq!(Stage::ALL.iter().max(), Some(&Stage::Fitted));
        assert!(Stage::Cut < Stage::OnSite);
    }

    #[test]
    fn order_and_from_order_match() {
        for s in Stage::ALL {
            assert_eq!(Stage::from_order(s.order()), Some(s));
        }
        assert_eq!(Stage::from_order(10), None);
    }
}
