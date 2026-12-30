use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LogLevel {
    Off = 0,
    Error = 1,
    Warn = 2,
    Info = 3,
    Debug = 4,
    Trace = 5,
}

impl LogLevel {
    fn from_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "off" | "s" | "silent" => Some(Self::Off),
            "e" | "err" | "error" => Some(Self::Error),
            "w" | "warn" | "warning" => Some(Self::Warn),
            "i" | "info" => Some(Self::Info),
            "d" | "dbg" | "debug" => Some(Self::Debug),
            "t" | "v" | "trace" | "verbose" => Some(Self::Trace),
            _ => None,
        }
    }

    pub(super) fn short_code(self) -> char {
        match self {
            Self::Off => '-',
            Self::Error => 'E',
            Self::Warn => 'W',
            Self::Info => 'I',
            Self::Debug => 'D',
            Self::Trace => 'V',
        }
    }
}

#[derive(Debug, Clone)]
pub struct LogFilter {
    default_level: LogLevel,
    tags: HashMap<String, LogLevel>,
}

impl LogFilter {
    pub fn parse(spec: &str, default_level: LogLevel) -> Self {
        let mut filter = Self {
            default_level,
            tags: HashMap::new(),
        };
        for part in spec
            .split([',', ' '])
            .map(str::trim)
            .filter(|p| !p.is_empty())
        {
            if let Some((tag, lvl_str)) = part.split_once(':') {
                if let Some(lvl) = LogLevel::from_str(lvl_str) {
                    let key = tag.trim().to_ascii_lowercase();
                    if key == "*" {
                        filter.default_level = lvl;
                    } else {
                        filter.tags.insert(key, lvl);
                    }
                }
            } else if let Some(lvl) = LogLevel::from_str(part) {
                filter.default_level = lvl;
            } else {
                filter
                    .tags
                    .insert(part.to_ascii_lowercase(), LogLevel::Debug);
            }
        }
        filter
    }

    pub fn allows(&self, tag: &str, level: LogLevel) -> bool {
        if level == LogLevel::Off {
            return false;
        }
        let max_level = self
            .tags
            .get(&tag.to_ascii_lowercase())
            .copied()
            .unwrap_or(self.default_level);
        level <= max_level
    }
}

pub(super) static LOG_FILTER: LazyLock<Mutex<LogFilter>> = LazyLock::new(|| {
    Mutex::new(LogFilter {
        default_level: LogLevel::Warn,
        tags: HashMap::new(),
    })
});
