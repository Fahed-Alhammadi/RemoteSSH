//! SSH terminal shells. Placeholder until the terminal is ported (Task 10): opening one fails with a
//! clear message and the other calls do nothing, so the five terminal commands are wired already.

use crate::engine::session::SessionError;
use crate::types::Site;

#[derive(Default)]
pub struct Terminals;

impl Terminals {
    pub fn new() -> Self {
        Self
    }

    pub async fn open(
        &self,
        _site: Site,
        _cols: u32,
        _rows: u32,
        _dir: Option<String>,
    ) -> Result<u32, SessionError> {
        Err(SessionError::Permanent(
            "Terminal is not available yet".into(),
        ))
    }

    pub fn input(&self, _id: u32, _data: String) {}

    pub fn resize(&self, _id: u32, _cols: u32, _rows: u32) {}

    pub fn close(&self, _id: u32) {}

    pub fn ack(&self, _id: u32, _chars: u64) {}

    pub fn close_all(&self) {}
}
