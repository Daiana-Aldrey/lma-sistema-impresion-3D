#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Ticket {
    pub id: i64,
}

impl Ticket {
    pub fn new(id: i64) -> Self {
        Self { id }
    }
}
