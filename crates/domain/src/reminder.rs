//! Reminder entities + durasi parsing.

use crate::error::{DomainError, DomainResult};

/// Satuan waktu reminder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeUnit {
    Seconds,
    Minutes,
    Hours,
    Days,
}

impl TimeUnit {
    pub fn label_id(&self) -> &'static str {
        match self {
            TimeUnit::Seconds => "detik",
            TimeUnit::Minutes => "menit",
            TimeUnit::Hours => "jam",
            TimeUnit::Days => "hari",
        }
    }

    fn millis(&self) -> u64 {
        match self {
            TimeUnit::Seconds => 1_000,
            TimeUnit::Minutes => 60_000,
            TimeUnit::Hours => 3_600_000,
            TimeUnit::Days => 86_400_000,
        }
    }
}

/// Durasi reminder yang sudah tervalidasi (≤ 7 hari).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReminderDuration {
    pub value: u64,
    pub unit: TimeUnit,
}

pub const MAX_REMINDER_DAYS: u64 = 7;

impl ReminderDuration {
    /// Parse format `<angka><satuan>`, mis. `30s`, `10m`, `2h`, `1d`.
    ///
    /// Menggantikan regex `^(\d+)(s|m|h|d)$` versi Node tanpa perlu crate regex
    /// (domain harus tetap bebas dependency berat).
    pub fn parse(input: &str) -> DomainResult<Self> {
        let input = input.trim();
        let mut chars = input.chars().peekable();
        let mut digits = String::new();
        while chars.peek().is_some_and(|c| c.is_ascii_digit()) {
            digits.push(chars.next().expect("peeked"));
        }

        if digits.is_empty() {
            return Err(DomainError::InvalidReminderDuration(input.to_string()));
        }

        let rest: String = chars.collect();
        let unit = match rest.as_str() {
            "s" => TimeUnit::Seconds,
            "m" => TimeUnit::Minutes,
            "h" => TimeUnit::Hours,
            "d" => TimeUnit::Days,
            _ => return Err(DomainError::InvalidReminderDuration(input.to_string())),
        };

        let value: u64 = digits
            .parse()
            .map_err(|_| DomainError::InvalidReminderDuration(input.to_string()))?;

        Ok(Self { value, unit })
    }

    /// Durasi dalam milliseconds.
    pub fn as_millis(&self) -> u64 {
        self.value * self.unit.millis()
    }

    /// Validasi batas maksimum 7 hari.
    pub fn validate_max(&self) -> DomainResult<()> {
        if self.as_millis() > MAX_REMINDER_DAYS * 86_400_000 {
            return Err(DomainError::ReminderTooLong {
                max_days: MAX_REMINDER_DAYS,
            });
        }
        Ok(())
    }

    /// Kalimat konfirmasi berbahasa Indonesia, mis. "dalam 2 jam".
    pub fn humanized(&self) -> String {
        format!("{} {}", self.value, self.unit.label_id())
    }
}

/// Reminder yang dijadwalkan (in-memory, hilang saat restart — sama seperti Node).
#[derive(Debug, Clone)]
pub struct Reminder {
    pub chat: crate::chat::ChatId,
    pub participant: crate::chat::ParticipantId,
    pub message: String,
    pub delay_millis: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_units() {
        assert_eq!(ReminderDuration::parse("30s").unwrap().as_millis(), 30_000);
        assert_eq!(ReminderDuration::parse("10m").unwrap().as_millis(), 600_000);
        assert_eq!(ReminderDuration::parse("2h").unwrap().as_millis(), 7_200_000);
        assert_eq!(ReminderDuration::parse("1d").unwrap().as_millis(), 86_400_000);
    }

    #[test]
    fn rejects_bad_format() {
        assert!(ReminderDuration::parse("30").is_err());
        assert!(ReminderDuration::parse("m30").is_err());
        assert!(ReminderDuration::parse("10x").is_err());
        assert!(ReminderDuration::parse("").is_err());
    }

    #[test]
    fn rejects_over_seven_days() {
        assert!(ReminderDuration::parse("8d").unwrap().validate_max().is_err());
        assert!(ReminderDuration::parse("7d").unwrap().validate_max().is_ok());
    }
}
