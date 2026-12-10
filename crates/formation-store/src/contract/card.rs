//! The filed part of a seat card.

/// One filed card value, with its order among the seat's other lines.
pub struct CardLine {
    /// Order of first filing.
    pub position: i64,
    /// Card label.
    pub label: String,
    /// Current value.
    pub text: String,
}

/// A seat's filed lines and the last edit's provenance.
pub struct FiledCard {
    /// Time of the last edit, in Unix seconds.
    pub filed_at: i64,
    /// The caller who made the last edit.
    pub filed_by: String,
    /// Current filed lines, in filing order.
    pub lines: Vec<CardLine>,
}
