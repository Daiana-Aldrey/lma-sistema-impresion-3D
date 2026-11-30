use std::time::Instant;

use super::initial_header::InitialHeader;

pub(crate) const FILE_SEGMENT_BYTES: usize = 64 * 1024; // 64 KB

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Direction {
    Upload,
    Download,
}

pub(super) struct TransferSession {
    pub(super) direction: Direction,
    pub(super) db_file_id: i64,
    pub(super) session_token: String,
    pub(super) total_size: u32,
    pub(super) total_segments: u16,
    pub(super) next_sqn: u16,
    pub(super) last_seen: Instant,
}

impl TransferSession {
    pub(super) fn new(direction: Direction, db_file_id: i64, header: &InitialHeader) -> Self {
        let total_segments =
            u64::from(header.total_size).div_ceil(FILE_SEGMENT_BYTES as u64) as u16;
        Self {
            direction,
            db_file_id,
            session_token: header.session_token.clone(),
            total_size: header.total_size,
            total_segments,
            next_sqn: 0,
            last_seen: Instant::now(),
        }
    }

    pub(super) fn range_for(&self, sqn: u16) -> (u64, usize) {
        let offset = (sqn as u64) * (FILE_SEGMENT_BYTES as u64);
        let len = (self.total_size as u64)
            .saturating_sub(offset)
            .min(FILE_SEGMENT_BYTES as u64) as usize;
        (offset, len)
    }
}
