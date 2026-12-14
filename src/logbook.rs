#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Info,
    Success,
    Warn,
    Error,
}

#[derive(Clone, Debug)]
pub struct LogEntry {
    pub time: String,
    pub level: Level,
    pub message: String,
}

/// In-memory activity log shown in the console panel.
#[derive(Default)]
pub struct LogBook {
    pub entries: Vec<LogEntry>,
}

impl LogBook {
    const MAX_ENTRIES: usize = 5000;

    pub fn push(&mut self, level: Level, message: impl Into<String>) {
        if self.entries.len() >= Self::MAX_ENTRIES {
            self.entries.drain(..Self::MAX_ENTRIES / 5);
        }
        self.entries.push(LogEntry {
            time: chrono::Local::now().format("%H:%M:%S").to_string(),
            level,
            message: message.into(),
        });
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}
